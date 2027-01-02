//! The parts of one archive, unpacked within its [`Limits`].

use super::xml::{self, Reader};
use super::{Limits, Refusal, MEGABYTE};
use std::io::{self, BufRead, Cursor, Read};
use std::time::Instant;
use zip::{CompressionMethod, ZipArchive};

/// Bytes unpacked between two looks at the clock.
const CHUNK: usize = 64 * 1024;
/// A part this small is read however tightly it is packed.
const RATIO_FROM: u64 = MEGABYTE;

/// One attached file, opened.
pub(super) struct Archive<'a> {
    zip: ZipArchive<Cursor<&'a [u8]>>,
    budget: Budget,
}

/// A file the archive names.
pub(super) struct Named {
    /// Its place in the archive.
    pub index: usize,
    pub name: String,
    /// The bytes it says it holds.
    pub size: u64,
}

impl<'a> Archive<'a> {
    pub fn open(data: &'a [u8], limits: Limits) -> Result<Self, Refusal> {
        let mut zip = ZipArchive::new(Cursor::new(data)).map_err(|_| Refusal::NotReadable)?;
        if zip.len() > limits.files {
            return Err(Refusal::TooManyFiles(limits.files));
        }
        // The same packed bytes under many names unpack to any size there is.
        if !matches!(zip.has_overlapping_entries(), Ok(false)) {
            return Err(Refusal::Damaged);
        }
        Ok(Self {
            zip,
            budget: Budget {
                limits,
                unpacked: 0,
                started: Instant::now(),
            },
        })
    }

    pub fn limits(&self) -> &Limits {
        &self.budget.limits
    }

    pub fn has(&self, name: &str) -> bool {
        self.zip.index_for_name(name).is_some()
    }

    /// Every file in it, folders left out, in the archive's order.
    pub fn named(&self) -> Vec<Named> {
        (0..self.zip.len())
            .filter_map(|index| {
                let entry = self.zip.by_index_data(index).ok()?;
                let name = match entry.name() {
                    Ok(name) => name.into_owned(),
                    Err(_) => String::from_utf8_lossy(entry.name_raw()).into_owned(),
                };
                (!entry.is_dir()).then_some(Named {
                    index,
                    name,
                    size: entry.size(),
                })
            })
            .collect()
    }

    /// Read the part `name` through `reader`, to its end or until the reader
    /// has enough.
    pub fn parse(&mut self, name: &str, reader: &mut dyn Reader) -> Result<(), Refusal> {
        let index = self.zip.index_for_name(name).ok_or(Refusal::PartMissing)?;
        let depth = self.budget.limits.depth;
        xml::parse(self.part(index)?, depth, reader)
    }

    /// A small file's bytes; none when it holds more than `most` bytes, is
    /// locked or cannot be read.
    pub fn peek(&mut self, index: usize, most: u64) -> Result<Option<Vec<u8>>, Refusal> {
        let small = self
            .zip
            .by_index_data(index)
            .is_ok_and(|entry| entry.size() <= most);
        if !small {
            return Ok(None);
        }
        match self.part(index).and_then(|part| part.whole(most)) {
            Err(refusal) if refusal.is_a_limit() => Err(refusal),
            Err(_) => Ok(None),
            Ok(bytes) => Ok(bytes),
        }
    }

    /// One part, once what it says of itself has passed.
    fn part(&mut self, index: usize) -> Result<Part<'_>, Refusal> {
        let entry = self
            .zip
            .by_index_data(index)
            .map_err(|_| Refusal::Damaged)?;
        if entry.encrypted() {
            return Err(Refusal::PasswordProtected);
        }
        if !matches!(
            entry.compression(),
            CompressionMethod::Stored | CompressionMethod::Deflated
        ) {
            return Err(Refusal::Compression);
        }
        self.budget.admit(entry.size(), entry.compressed_size())?;
        let packed = self.zip.by_index(index).map_err(|_| Refusal::Damaged)?;
        Ok(Part {
            unpacking: Box::new(packed),
            budget: &self.budget,
            chunk: vec![0; CHUNK],
            at: 0,
            filled: 0,
        })
    }
}

/// What the file has cost so far.
struct Budget {
    limits: Limits,
    /// Bytes the parts opened so far say they hold.
    unpacked: u64,
    started: Instant,
}

impl Budget {
    /// Let a part be unpacked that says it holds `size` bytes in `packed`.
    /// Its word is enough: past the size it says, its bytes are an error.
    fn admit(&mut self, size: u64, packed: u64) -> Result<(), Refusal> {
        let limits = &self.limits;
        if size > limits.part_bytes {
            return Err(Refusal::PartTooLarge(limits.part_bytes / MEGABYTE));
        }
        if size > RATIO_FROM && size > packed.saturating_mul(limits.ratio) {
            return Err(Refusal::TooTight);
        }
        self.unpacked = self.unpacked.saturating_add(size);
        if self.unpacked > limits.unpacked_bytes {
            return Err(Refusal::TooLarge(limits.unpacked_bytes / MEGABYTE));
        }
        Ok(())
    }

    fn in_time(&self) -> Result<(), Refusal> {
        if self.started.elapsed() >= self.limits.time {
            return Err(Refusal::TooSlow);
        }
        Ok(())
    }
}

/// One part's unpacked bytes, as they come.
pub(super) struct Part<'p> {
    unpacking: Box<dyn Read + 'p>,
    budget: &'p Budget,
    chunk: Vec<u8>,
    /// What of the chunk was handed on, and where it ends.
    at: usize,
    filled: usize,
}

impl Part<'_> {
    fn next_chunk(&mut self) -> Result<(), Refusal> {
        self.budget.in_time()?;
        let count = self
            .unpacking
            .read(&mut self.chunk)
            .map_err(|_| Refusal::Damaged)?;
        (self.at, self.filled) = (0, count);
        Ok(())
    }

    /// All of it, or none when it is longer than `most` bytes.
    fn whole(self, most: u64) -> Result<Option<Vec<u8>>, Refusal> {
        let mut bytes = Vec::new();
        self.take(most + 1)
            .read_to_end(&mut bytes)
            .map_err(|e| refusal_in(&e))?;
        Ok((bytes.len() as u64 <= most).then_some(bytes))
    }
}

impl Read for Part<'_> {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        let ready = self.fill_buf()?;
        let count = ready.len().min(out.len());
        out[..count].copy_from_slice(&ready[..count]);
        self.consume(count);
        Ok(count)
    }
}

impl BufRead for Part<'_> {
    fn fill_buf(&mut self) -> io::Result<&[u8]> {
        if self.at == self.filled {
            self.next_chunk().map_err(io::Error::other)?;
        }
        Ok(&self.chunk[self.at..self.filled])
    }

    fn consume(&mut self, count: usize) {
        self.at = (self.at + count).min(self.filled);
    }
}

/// The refusal a [`Part`] gave its reader, out of the error it travelled in.
pub(super) fn refusal_in(error: &io::Error) -> Refusal {
    error
        .get_ref()
        .and_then(|cause| cause.downcast_ref::<Refusal>())
        .copied()
        .unwrap_or(Refusal::Damaged)
}
