//! Word, Excel and zip files read into a turn as text (the web's
//! `services/agent/documents.py`).
//!
//! A trader attaches a contract note, a broker statement or a trade log, and
//! the model gets its text, read here in memory. Nothing is written to disk,
//! and a name inside the file is only ever compared or shown: no path is
//! opened.
//!
//! Every one of these files is a zip archive, and an attached file is
//! untrusted however small it is, so [`Limits`] bounds it, before anything is
//! unpacked: how many files it names, that no two of them share bytes, and
//! for each part read its size, all of them together and how far it is
//! packed. A part that holds more than it says is damaged. The clock is
//! looked at for every 64 KB. An archive inside an archive is named and never
//! opened. Every table a part builds is bounded too (shared strings, styles,
//! the cells of a row), and reading stops once the text fills the turn's
//! limit.
//!
//! - [`archive`]: parts unpacked within the limits;
//! - [`xml`]: one part's XML as a stream, with no DOCTYPE and no entity;
//! - [`word`], [`excel`], [`listing`]: what each file reads to.

mod archive;
mod excel;
mod listing;
#[cfg(test)]
pub(super) mod tests;
mod word;
mod xml;

use archive::Archive;
use std::time::Duration;

pub const MIME_DOCX: &str =
    "application/vnd.openxmlformats-officedocument.wordprocessingml.document";
pub const MIME_XLSX: &str = "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet";
pub const MIME_ZIP: &str = "application/zip";
/// How a zip file starts.
pub const ZIP_SIGNATURE: &[u8] = b"PK\x03\x04";

const MEGABYTE: u64 = 1_000_000;

/// What one file may ask of the app.
#[derive(Debug, Clone, Copy)]
struct Limits {
    /// Files the archive may name.
    files: usize,
    /// Bytes one part may unpack to.
    part_bytes: u64,
    /// Bytes every part read may unpack to, together.
    unpacked_bytes: u64,
    /// How many times its packed size a part may unpack to. Office's own
    /// parts stay well under a hundred times.
    ratio: u64,
    /// Elements one inside the other.
    depth: usize,
    /// Distinct strings of a workbook; reading stops at the first cell that
    /// needs one past them.
    shared_strings: usize,
    /// Files a plain zip's listing names.
    listed: usize,
    time: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            files: 2_000,
            part_bytes: 16 * MEGABYTE,
            unpacked_bytes: 48 * MEGABYTE,
            ratio: 200,
            depth: 256,
            shared_strings: 200_000,
            listed: 200,
            time: Duration::from_secs(10),
        }
    }
}

/// Why a file is not read, in words that follow its name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum Refusal {
    #[error("is not a readable zip, Word or Excel file.")]
    NotReadable,
    #[error("holds more than {0} files. Attach only the ones you need.")]
    TooManyFiles(usize),
    #[error("is missing a part it names. Open it and save it again, then attach it.")]
    PartMissing,
    #[error("is password-protected. Remove the password, then attach it.")]
    PasswordProtected,
    #[error("uses a compression OpenAlgo does not read. Save it again as an ordinary zip.")]
    Compression,
    #[error("is damaged. Open it and save it again, then attach it.")]
    Damaged,
    #[error(
        "holds a declaration that Word and Excel never write, so OpenAlgo does not read it. \
         Save it again from Word or Excel, then attach it."
    )]
    Declaration,
    #[error(
        "is built in a way that Word and Excel never write, so OpenAlgo does not read it. \
         Save it again from Word or Excel, then attach it."
    )]
    TooIntricate,
    #[error(
        "holds text OpenAlgo cannot decode. Save it again from Word or Excel, then attach it."
    )]
    NotUtf8,
    #[error("has a part that unpacks to more than {0} MB. Attach a smaller extract.")]
    PartTooLarge(u64),
    #[error(
        "unpacks to more than {0} MB, more than OpenAlgo reads from one file. \
         Attach a smaller extract."
    )]
    TooLarge(u64),
    #[error(
        "unpacks to far more than a file of its size should, so OpenAlgo does not read it. \
         Attach a smaller extract."
    )]
    TooTight,
    #[error("takes too long to read. Attach a smaller extract.")]
    TooSlow,
}

impl Refusal {
    /// It is about what reading the file costs, not about one part of it.
    fn is_a_limit(self) -> bool {
        matches!(self, Refusal::TooLarge(_) | Refusal::TooSlow)
    }
}

/// Why reading a part ends before the part does.
enum Halt {
    /// What is needed of it was read, or the text is full.
    Enough,
    Refused(Refusal),
}

impl From<Refusal> for Halt {
    fn from(refusal: Refusal) -> Self {
        Halt::Refused(refusal)
    }
}

/// What a file read to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Document {
    /// [`MIME_DOCX`], [`MIME_XLSX`] or [`MIME_ZIP`].
    pub mime: &'static str,
    /// Its text, at most as long as [`read`] was told.
    pub text: String,
    /// The text stops before the end of the file.
    pub truncated: bool,
}

/// A zip-based file's text, at most `most` characters of it. Up to ten
/// seconds of work: call it on the blocking pool.
pub fn read(data: &[u8], most: usize) -> Result<Document, Refusal> {
    read_within(data, most, Limits::default())
}

fn read_within(data: &[u8], most: usize, limits: Limits) -> Result<Document, Refusal> {
    let mut archive = Archive::open(data, limits)?;
    let mut text = Text::new(most);
    let mime = if archive.has(word::PART) {
        word::read(&mut archive, &mut text)?;
        MIME_DOCX
    } else if archive.has(excel::PART) {
        excel::read(&mut archive, &mut text)?;
        MIME_XLSX
    } else {
        listing::read(&mut archive, &mut text)?;
        MIME_ZIP
    };
    Ok(Document {
        mime,
        text: text.read,
        truncated: text.truncated,
    })
}

/// The text read so far, which never grows past its limit.
struct Text {
    read: String,
    /// Characters it still takes.
    left: usize,
    truncated: bool,
}

impl Text {
    fn new(most: usize) -> Self {
        Self {
            read: String::new(),
            left: most,
            truncated: false,
        }
    }

    /// Append `piece`; the limit cuts it and ends the read.
    fn add(&mut self, piece: &str) -> Result<(), Halt> {
        let length = piece.chars().count();
        if length > self.left {
            self.read.extend(piece.chars().take(self.left));
            self.left = 0;
            return Err(self.stop());
        }
        self.read.push_str(piece);
        self.left -= length;
        Ok(())
    }

    /// End the read here, with more of the file unread.
    fn stop(&mut self) -> Halt {
        self.truncated = true;
        Halt::Enough
    }
}

/// A name from inside the file, with nothing in it that moves the line.
fn printable(name: &str) -> String {
    name.chars()
        .map(|c| if c.is_control() { '?' } else { c })
        .collect()
}
