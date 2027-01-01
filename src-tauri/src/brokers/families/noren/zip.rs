//! The Noren `*_symbols.txt.zip` masters: a ZIP of one file, read by
//! [`crate::zip`].

use crate::error::{AppError, Result};
use crate::zip;

/// Refuse anything that would inflate past this (zip-bomb guard).
pub const MAX_UNCOMPRESSED: u64 = 512 * 1024 * 1024;

fn bad() -> AppError {
    AppError::Broker(
        "The broker's instrument file could not be read. Try downloading the master contract again."
            .into(),
    )
}

/// The first file of a ZIP archive, decompressed.
pub fn first_entry(data: &[u8]) -> Result<Vec<u8>> {
    let files = zip::entries(data).map_err(|_| bad())?;
    files
        .iter()
        .find(|file| !file.is_folder())
        .filter(|file| file.size <= MAX_UNCOMPRESSED)
        .and_then(|file| file.read().ok())
        .ok_or_else(bad)
}

/// Build a one-entry archive (tests and fixtures).
#[cfg(any(test, feature = "test-support"))]
pub fn build(name: &str, content: &[u8], deflate: bool) -> Vec<u8> {
    use std::io::Write;
    let payload = if deflate {
        let mut e = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::default());
        let _ = e.write_all(content);
        e.finish().unwrap_or_default()
    } else {
        content.to_vec()
    };
    let crc = crc32(content);
    let method: u16 = if deflate { 8 } else { 0 };
    let mut out = Vec::new();
    let push16 = |v: &mut Vec<u8>, x: u16| v.extend_from_slice(&x.to_le_bytes());
    let push32 = |v: &mut Vec<u8>, x: u32| v.extend_from_slice(&x.to_le_bytes());
    push32(&mut out, 0x0403_4b50);
    push16(&mut out, 20);
    push16(&mut out, 0);
    push16(&mut out, method);
    push32(&mut out, 0);
    push32(&mut out, crc);
    push32(&mut out, payload.len() as u32);
    push32(&mut out, content.len() as u32);
    push16(&mut out, name.len() as u16);
    push16(&mut out, 0);
    out.extend_from_slice(name.as_bytes());
    out.extend_from_slice(&payload);
    let cd_start = out.len();
    push32(&mut out, 0x0201_4b50);
    push16(&mut out, 20);
    push16(&mut out, 20);
    push16(&mut out, 0);
    push16(&mut out, method);
    push32(&mut out, 0);
    push32(&mut out, crc);
    push32(&mut out, payload.len() as u32);
    push32(&mut out, content.len() as u32);
    push16(&mut out, name.len() as u16);
    push16(&mut out, 0);
    push16(&mut out, 0);
    push16(&mut out, 0);
    push16(&mut out, 0);
    push32(&mut out, 0);
    push32(&mut out, 0);
    out.extend_from_slice(name.as_bytes());
    let cd_len = out.len() - cd_start;
    push32(&mut out, 0x0605_4b50);
    push16(&mut out, 0);
    push16(&mut out, 0);
    push16(&mut out, 1);
    push16(&mut out, 1);
    push32(&mut out, cd_len as u32);
    push32(&mut out, cd_start as u32);
    push16(&mut out, 0);
    out
}

#[cfg(any(test, feature = "test-support"))]
fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_stored_and_deflated() {
        let text = b"Exchange,Token,LotSize\nNSE,22,1\n".repeat(50);
        for deflate in [false, true] {
            let z = build("NSE_symbols.txt", &text, deflate);
            assert_eq!(first_entry(&z).unwrap(), text);
        }
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    }

    #[test]
    fn garbage_is_refused() {
        assert!(first_entry(b"not a zip").is_err());
        assert!(first_entry(&[]).is_err());
        let mut z = build("a.txt", b"hello", true);
        let n = z.len();
        z.truncate(n - 30);
        assert!(first_entry(&z).is_err());
    }
}
