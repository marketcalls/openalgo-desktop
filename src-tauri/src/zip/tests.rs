use super::*;

const LONG: &[u8] = b"exchange,token\nNSE,1\n";

/// The offset of a field of the directory's entry number `at`.
fn directory_field(archive: &[u8], at: usize, field: usize) -> usize {
    let end = archive.len() - END_BYTES;
    let mut entry = u32_at(archive, end + 16).unwrap() as usize;
    for _ in 0..at {
        let length = |field| usize::from(u16_at(archive, entry + field).unwrap());
        entry += 46 + length(28) + length(30) + length(32);
    }
    entry + field
}

fn stored(name: &str, content: &[u8]) -> Vec<u8> {
    crate::brokers::families::noren::zip::build(name, content, false)
}

#[test]
fn every_file_written_is_read_back_in_order() {
    let long = LONG.repeat(400);
    let archive = build(&[("NSE.csv", &long), ("pages/", b""), ("BSE.csv", b"BSE,2\n")]);
    assert!(archive.len() < long.len());
    let listed = entries(&archive).unwrap();
    assert_eq!(listed.len(), 3);
    assert_eq!(listed[0].size, long.len() as u64);
    assert!(listed[1].is_folder());
    let files = read_all(&archive, long.len() as u64 + 6).unwrap();
    assert_eq!(
        files,
        [
            ("NSE.csv".to_string(), long),
            ("BSE.csv".to_string(), b"BSE,2\n".to_vec())
        ]
    );
    let plain = stored("a.txt", LONG);
    assert_eq!(read_all(&plain, 1000).unwrap()[0].1, LONG);
}

#[test]
fn what_is_not_a_whole_archive_is_refused() {
    assert_eq!(entries(b"not a zip").unwrap_err(), Damaged);
    assert_eq!(entries(&[]).unwrap_err(), Damaged);
    let mut cut = build(&[("a.csv", b"hello")]);
    cut.truncate(cut.len() - 30);
    assert_eq!(entries(&cut).unwrap_err(), Damaged);
}

#[test]
fn an_archive_that_says_it_is_too_large_is_not_unpacked() {
    let archive = build(&[("a", &[b'x'; 600]), ("b", &[b'x'; 600])]);
    assert_eq!(read_all(&archive, 1199).unwrap_err(), Damaged);
    assert_eq!(read_all(&archive, 1200).unwrap().len(), 2);
}

/// A file that unpacks to more, or to less, than it declares is refused, and
/// no more than one byte past the declared size is unpacked to find out.
#[test]
fn a_file_that_lies_about_its_size_is_refused() {
    let honest = build(&[("bomb", &vec![b'0'; 5_000_000])]);
    for claimed in [10u32, 5_000_001] {
        let mut lying = honest.clone();
        let at = directory_field(&lying, 0, 24);
        lying[at..at + 4].copy_from_slice(&claimed.to_le_bytes());
        let listed = entries(&lying).unwrap();
        assert_eq!(listed[0].size, u64::from(claimed));
        assert_eq!(listed[0].read().unwrap_err(), Damaged);
    }
    let mut short = stored("a", LONG);
    let at = directory_field(&short, 0, 24);
    short[at..at + 4].copy_from_slice(&5u32.to_le_bytes());
    assert_eq!(entries(&short).unwrap()[0].read().unwrap_err(), Damaged);
}

#[test]
fn a_changed_an_encrypted_or_an_unknown_file_is_refused() {
    let plain = stored("a", LONG);
    for (field, value) in [(8, 1u16), (10, 12), (16, 7)] {
        let mut other = plain.clone();
        let at = directory_field(&other, 0, field);
        other[at..at + 2].copy_from_slice(&value.to_le_bytes());
        assert_eq!(
            entries(&other).unwrap()[0].read().unwrap_err(),
            Damaged,
            "field {}",
            field
        );
    }
    assert_eq!(entries(&plain).unwrap()[0].read().unwrap(), LONG);
}

/// Sizes that only ZIP64 can carry, and a name or a body past the end.
#[test]
fn a_directory_that_points_outside_the_archive_is_refused() {
    let plain = stored("a", LONG);
    for (field, value) in [
        (20, u32::MAX),
        (24, u32::MAX),
        (20, 1_000_000),
        (42, 1_000_000),
    ] {
        let mut other = plain.clone();
        let at = directory_field(&other, 0, field);
        other[at..at + 4].copy_from_slice(&value.to_le_bytes());
        assert_eq!(entries(&other).unwrap_err(), Damaged, "field {}", field);
    }
}

#[test]
fn a_link_is_told_from_a_file() {
    let plain = stored("a", LONG);
    assert!(!entries(&plain).unwrap()[0].is_link());
    let mut link = plain.clone();
    let at = directory_field(&link, 0, 38);
    link[at..at + 4].copy_from_slice(&(0o120_777u32 << 16).to_le_bytes());
    assert!(entries(&link).unwrap()[0].is_link());
}

/// A name outside ASCII is marked as UTF-8, or another program reads it in an
/// old code page.
#[test]
fn a_name_in_hindi_says_how_it_is_written() {
    let archive = build(&[("\u{928}\u{94b}\u{91f}.md", b"x"), ("note.md", b"x")]);
    let marked = |entry| u16_at(&archive, directory_field(&archive, entry, 8)).unwrap();
    assert_eq!((marked(0), marked(1)), (0x0800, 0));
    assert_eq!(
        entries(&archive).unwrap()[0].name,
        "\u{928}\u{94b}\u{91f}.md"
    );
}
