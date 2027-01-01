//! Zip archives: one read from memory, and one written as its files are made.
//!
//! [`entries`] lists an archive through its central directory, so one written
//! with trailing data descriptors reads correctly, and unpacks nothing. Each
//! [`Entry`] is then read on its own, never past the size it declares, which a
//! caller checks first. Stored and deflated entries only; ZIP64 is refused (an
//! archive read here is a few megabytes).

use std::io::{self, Read, Write};

const END_OF_DIRECTORY: u32 = 0x0605_4b50;
const DIRECTORY_ENTRY: u32 = 0x0201_4b50;
const LOCAL_HEADER: u32 = 0x0403_4b50;
/// The end record without its comment, which may be as long as a `u16` says.
const END_BYTES: usize = 22;
/// Room made for an entry before its text is there.
const ROOM: u64 = 1 << 20;

/// An archive, or one of its entries, that cannot be read: not a zip, cut
/// short, encrypted, packed in another way, or not what it says it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("the zip archive cannot be read")]
pub struct Damaged;

/// One file or folder an archive lists.
#[derive(Debug)]
pub struct Entry<'a> {
    pub name: String,
    /// The bytes it unpacks to, by the archive's own word.
    pub size: u64,
    /// The file mode it had where it was packed, as Unix writes one.
    mode: u32,
    encrypted: bool,
    method: u16,
    checksum: u32,
    packed: &'a [u8],
}

fn u16_at(data: &[u8], at: usize) -> Result<u16, Damaged> {
    let bytes = data.get(at..at + 2).ok_or(Damaged)?;
    Ok(u16::from_le_bytes(bytes.try_into().map_err(|_| Damaged)?))
}

fn u32_at(data: &[u8], at: usize) -> Result<u32, Damaged> {
    let bytes = data.get(at..at + 4).ok_or(Damaged)?;
    Ok(u32::from_le_bytes(bytes.try_into().map_err(|_| Damaged)?))
}

/// Every file and folder of the archive, in the order it lists them.
pub fn entries(data: &[u8]) -> Result<Vec<Entry<'_>>, Damaged> {
    let first = data.len().saturating_sub(END_BYTES + usize::from(u16::MAX));
    let end = (first..data.len().saturating_sub(END_BYTES - 1))
        .rev()
        .find(|&at| u32_at(data, at) == Ok(END_OF_DIRECTORY))
        .ok_or(Damaged)?;
    let count = u16_at(data, end + 10)?;
    let mut at = u32_at(data, end + 16)? as usize;
    let mut found = Vec::new();
    for _ in 0..count {
        let (entry, next) = listed(data, at)?;
        found.push(entry);
        at = next;
    }
    Ok(found)
}

/// The entry the directory lists at `at`, and where its next one starts.
fn listed(data: &[u8], at: usize) -> Result<(Entry<'_>, usize), Damaged> {
    if u32_at(data, at)? != DIRECTORY_ENTRY {
        return Err(Damaged);
    }
    let (packed_size, size) = (u32_at(data, at + 20)?, u32_at(data, at + 24)?);
    if packed_size == u32::MAX || size == u32::MAX {
        return Err(Damaged);
    }
    let length = |field: usize| u16_at(data, at + field).map(usize::from);
    let (name, extra, comment) = (length(28)?, length(30)?, length(32)?);
    let named = at + 46;
    let local = u32_at(data, at + 42)? as usize;
    if u32_at(data, local)? != LOCAL_HEADER {
        return Err(Damaged);
    }
    // The local header may hold another extra field than the directory does.
    let skipped = usize::from(u16_at(data, local + 26)?) + usize::from(u16_at(data, local + 28)?);
    let body = local + 30 + skipped;
    let entry = Entry {
        name: String::from_utf8_lossy(data.get(named..named + name).ok_or(Damaged)?).into_owned(),
        size: size.into(),
        mode: u32_at(data, at + 38)? >> 16,
        encrypted: u16_at(data, at + 8)? & 1 != 0,
        method: u16_at(data, at + 10)?,
        checksum: u32_at(data, at + 16)?,
        packed: data.get(body..body + packed_size as usize).ok_or(Damaged)?,
    };
    Ok((entry, named + name + extra + comment))
}

impl Entry<'_> {
    /// The bytes it takes in the archive.
    pub fn packed_size(&self) -> u64 {
        self.packed.len() as u64
    }

    pub fn is_folder(&self) -> bool {
        self.name.ends_with('/')
    }

    /// Whether it stands for another file instead of holding one.
    pub fn is_link(&self) -> bool {
        self.mode & 0o170_000 == 0o120_000
    }

    /// What the entry holds: [`Entry::size`] bytes with the checksum it
    /// declares, or nothing. At most one byte more is ever unpacked.
    pub fn read(&self) -> Result<Vec<u8>, Damaged> {
        let mut content = Vec::with_capacity(self.size.min(ROOM) as usize);
        let most = self.size + 1;
        let read = match (self.encrypted, self.method) {
            (false, 0) => self.packed.take(most).read_to_end(&mut content),
            (false, 8) => flate2::read::DeflateDecoder::new(self.packed)
                .take(most)
                .read_to_end(&mut content),
            _ => return Err(Damaged),
        };
        read.map_err(|_| Damaged)?;
        let mut checksum = flate2::Crc::new();
        checksum.update(&content);
        if content.len() as u64 != self.size || checksum.sum() != self.checksum {
            return Err(Damaged);
        }
        Ok(content)
    }
}

/// Every file of the archive with its name, in the order it lists them;
/// refused before anything is unpacked when they say they come to more than
/// `most` bytes.
pub fn read_all(data: &[u8], most: u64) -> Result<Vec<(String, Vec<u8>)>, Damaged> {
    let mut files = entries(data)?;
    files.retain(|entry| !entry.is_folder());
    if files.iter().map(|entry| entry.size).sum::<u64>() > most {
        return Err(Damaged);
    }
    files
        .into_iter()
        .map(|entry| entry.read().map(|content| (entry.name, content)))
        .collect()
}

/// Writes an archive file by file (deflate, no ZIP64): what Python's
/// `zipfile` produces for a handful of them.
pub struct ZipWriter<W: Write> {
    w: W,
    offset: u64,
    central: Vec<u8>,
    count: u16,
}

impl<W: Write> ZipWriter<W> {
    pub fn new(w: W) -> Self {
        Self {
            w,
            offset: 0,
            central: Vec::new(),
            count: 0,
        }
    }

    pub fn add(&mut self, name: &str, data: &[u8]) -> io::Result<()> {
        let mut crc = flate2::Crc::new();
        crc.update(data);
        let crc = crc.sum();
        let mut enc = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::new(6));
        enc.write_all(data)?;
        let packed = enc.finish()?;
        let too_big = |n: usize| {
            u32::try_from(n)
                .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "file too large"))
        };
        let (csize, usize_) = (too_big(packed.len())?, too_big(data.len())?);
        let name_b = name.as_bytes();
        // Bit 11: the name is UTF-8, and not of the old code page.
        let flags: u16 = if name.is_ascii() { 0 } else { 0x0800 };
        let name_len = u16::try_from(name_b.len())
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "name too long"))?;
        let local_offset = u32::try_from(self.offset)
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "archive too large"))?;
        // DOS date 1980-01-01, time 00:00.
        let (time, date) = (0u16, 33u16);
        let mut h = Vec::with_capacity(30 + name_b.len());
        h.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        h.extend_from_slice(&20u16.to_le_bytes());
        h.extend_from_slice(&flags.to_le_bytes());
        h.extend_from_slice(&8u16.to_le_bytes());
        h.extend_from_slice(&time.to_le_bytes());
        h.extend_from_slice(&date.to_le_bytes());
        h.extend_from_slice(&crc.to_le_bytes());
        h.extend_from_slice(&csize.to_le_bytes());
        h.extend_from_slice(&usize_.to_le_bytes());
        h.extend_from_slice(&name_len.to_le_bytes());
        h.extend_from_slice(&0u16.to_le_bytes());
        h.extend_from_slice(name_b);
        self.w.write_all(&h)?;
        self.w.write_all(&packed)?;
        self.offset += (h.len() + packed.len()) as u64;

        let c = &mut self.central;
        c.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        c.extend_from_slice(&20u16.to_le_bytes());
        c.extend_from_slice(&20u16.to_le_bytes());
        c.extend_from_slice(&flags.to_le_bytes());
        c.extend_from_slice(&8u16.to_le_bytes());
        c.extend_from_slice(&time.to_le_bytes());
        c.extend_from_slice(&date.to_le_bytes());
        c.extend_from_slice(&crc.to_le_bytes());
        c.extend_from_slice(&csize.to_le_bytes());
        c.extend_from_slice(&usize_.to_le_bytes());
        c.extend_from_slice(&name_len.to_le_bytes());
        c.extend_from_slice(&[0u8; 12]);
        c.extend_from_slice(&local_offset.to_le_bytes());
        c.extend_from_slice(name_b);
        self.count = self
            .count
            .checked_add(1)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "too many files"))?;
        Ok(())
    }

    pub fn finish(mut self) -> io::Result<W> {
        let cd_offset = u32::try_from(self.offset)
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "archive too large"))?;
        self.w.write_all(&self.central)?;
        let mut e = Vec::with_capacity(22);
        e.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
        e.extend_from_slice(&0u16.to_le_bytes());
        e.extend_from_slice(&0u16.to_le_bytes());
        e.extend_from_slice(&self.count.to_le_bytes());
        e.extend_from_slice(&self.count.to_le_bytes());
        e.extend_from_slice(&(self.central.len() as u32).to_le_bytes());
        e.extend_from_slice(&cd_offset.to_le_bytes());
        e.extend_from_slice(&0u16.to_le_bytes());
        self.w.write_all(&e)?;
        self.w.flush()?;
        Ok(self.w)
    }
}

/// An archive of `files`, for a test or a fake broker.
#[cfg(any(test, feature = "test-support"))]
pub fn build(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut archive = ZipWriter::new(Vec::new());
    for (name, content) in files {
        let _ = archive.add(name, content);
    }
    archive.finish().unwrap_or_default()
}

#[cfg(test)]
mod tests;
