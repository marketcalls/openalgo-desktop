//! The web's cases (`test/test_agent_documents.py`), then what a file made
//! to do harm is answered with.

use super::*;
use std::io::{Cursor, Write};
use std::time::Instant;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

const W: &str = r#"xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main""#;
const PROLOG: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#;

fn writer(parts: &[(&str, &[u8])]) -> ZipWriter<Cursor<Vec<u8>>> {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let packed = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    for (name, body) in parts {
        zip.start_file(*name, packed).unwrap();
        zip.write_all(body).unwrap();
    }
    zip
}

pub(in crate::agent) fn archive(parts: &[(&str, &[u8])]) -> Vec<u8> {
    writer(parts).finish().unwrap().into_inner()
}

/// Change every file's two headers: `change` gets each with where its flags
/// start, its compression two bytes on and its size sixteen after that.
fn with_headers(mut data: Vec<u8>, change: impl Fn(&mut [u8])) -> Vec<u8> {
    let number = |data: &[u8], at: usize, bytes: usize| {
        data[at..at + bytes]
            .iter()
            .rev()
            .fold(0usize, |n, b| n * 256 + usize::from(*b))
    };
    let end = data
        .windows(4)
        .rposition(|w| w == b"PK\x05\x06")
        .expect("a directory");
    let mut at = number(&data, end + 16, 4);
    while data[at..].starts_with(b"PK\x01\x02") {
        let own = number(&data, at + 42, 4);
        let lengths: usize = [28, 30, 32].iter().map(|o| number(&data, at + o, 2)).sum();
        change(&mut data[at + 8..]);
        change(&mut data[own + 6..]);
        at += 46 + lengths;
    }
    data
}

pub(in crate::agent) fn docx(body: &str) -> Vec<u8> {
    let document = format!("{PROLOG}<w:document {W}><w:body>{body}</w:body></w:document>");
    archive(&[
        ("[Content_Types].xml", b"<Types/>"),
        ("word/document.xml", document.as_bytes()),
    ])
}

pub(in crate::agent) fn para(text: &str) -> String {
    format!("<w:p><w:r><w:t>{text}</w:t></w:r></w:p>")
}

struct Book<'b> {
    sheets: &'b [(&'b str, &'b str)],
    strings: &'b [&'b str],
    from_1904: bool,
    /// Where the relations say the first sheet is.
    first_target: &'b str,
    format: &'b str,
}

impl Default for Book<'_> {
    fn default() -> Self {
        Self {
            sheets: &[],
            strings: &[],
            from_1904: false,
            first_target: "worksheets/sheet1.xml",
            format: "dd/mm/yyyy hh:mm",
        }
    }
}

fn xlsx(book: &Book<'_>) -> Vec<u8> {
    let numbered = || book.sheets.iter().enumerate().map(|(i, s)| (i + 1, s));
    let listed: String = numbered()
        .map(|(n, (name, _))| format!(r#"<sheet name="{name}" sheetId="{n}" r:id="rId{n}"/>"#))
        .collect();
    let relations: String = numbered()
        .map(|(n, _)| {
            let target = match n {
                1 => book.first_target.to_string(),
                _ => format!("worksheets/sheet{n}.xml"),
            };
            format!(r#"<Relationship Id="rId{n}" Target="{target}"/>"#)
        })
        .collect();
    let shared: String = book
        .strings
        .iter()
        .map(|text| format!("<si><t>{text}</t></si>"))
        .collect();
    let epoch = if book.from_1904 {
        r#"<workbookPr date1904="1"/>"#
    } else {
        ""
    };
    let parts = [
        (
            "xl/workbook.xml".to_string(),
            format!("{PROLOG}<workbook>{epoch}<sheets>{listed}</sheets></workbook>"),
        ),
        (
            "xl/_rels/workbook.xml.rels".to_string(),
            format!("{PROLOG}<Relationships>{relations}</Relationships>"),
        ),
        (
            "xl/sharedStrings.xml".to_string(),
            format!("{PROLOG}<sst>{shared}</sst>"),
        ),
        (
            "xl/styles.xml".to_string(),
            format!(
                r#"{PROLOG}<styleSheet><numFmts><numFmt numFmtId="164" formatCode="{}"/></numFmts><cellXfs><xf numFmtId="0"/><xf numFmtId="14"/><xf numFmtId="164"/><xf numFmtId="4"/></cellXfs></styleSheet>"#,
                book.format
            ),
        ),
    ]
    .into_iter()
    .chain(numbered().map(|(n, (_, rows))| {
        (
            format!("xl/worksheets/sheet{n}.xml"),
            format!("{PROLOG}<worksheet><sheetData>{rows}</sheetData></worksheet>"),
        )
    }))
    .collect::<Vec<_>>();
    archive(
        &parts
            .iter()
            .map(|(name, body)| (name.as_str(), body.as_bytes()))
            .collect::<Vec<_>>(),
    )
}

pub(in crate::agent) fn sheet(rows: &str) -> Vec<u8> {
    xlsx(&Book {
        sheets: &[("S", rows)],
        ..Book::default()
    })
}

fn limited(data: &[u8], most: usize, change: impl Fn(&mut Limits)) -> Result<Document, Refusal> {
    let mut limits = Limits::default();
    change(&mut limits);
    read_within(data, most, limits)
}

// ------------------------------------------------------------------- Word

#[test]
fn paragraphs_tabs_breaks_and_table_rows_read_in_order() {
    let cell = |text: &str| format!("<w:tc>{}</w:tc>", para(text));
    let body = [
        para("Contract note"),
        "<w:p><w:r><w:t>Trade date</w:t><w:tab/><w:t>05-12-2026</w:t></w:r></w:p>".into(),
        "<w:p/><w:p/>".into(),
        format!("<w:tbl><w:tr>{}{}</w:tr>", cell("Symbol"), cell("Qty")),
        format!("<w:tr>{}{}</w:tr></w:tbl>", cell("SBIN"), cell("10")),
        "<w:p><w:r><w:t>Line one</w:t><w:br/><w:t>line two</w:t></w:r></w:p>".into(),
        "<w:p><w:r><w:t>kept</w:t><w:delText>struck</w:delText></w:r></w:p>".into(),
    ]
    .concat();
    assert_eq!(
        read(&docx(&body), 10_000),
        Ok(Document {
            mime: MIME_DOCX,
            text: "Contract note\nTrade date\t05-12-2026\n\nSymbol | Qty\nSBIN | 10\n\
                   Line one\nline two\nkept\n"
                .into(),
            truncated: false,
        })
    );
}

#[test]
fn a_document_past_the_limit_is_cut_and_says_so() {
    let read = read(&docx(&para(&"x".repeat(500))), 100).unwrap();
    assert_eq!((read.text, read.truncated), ("x".repeat(100), true));
}

/// Characters are counted, not bytes: a rupee sign is one.
#[test]
fn the_limit_counts_characters() {
    let read = read(&docx(&para(&"\u{20b9}".repeat(500))), 100).unwrap();
    assert_eq!(read.text, "\u{20b9}".repeat(100));
}

#[test]
fn tab_stops_are_not_tabs_and_a_text_box_fallback_is_not_repeated() {
    let body = r#"<w:p><w:pPr><w:tabs><w:tab w:val="left"/></w:tabs></w:pPr><w:r><w:t>Order</w:t></w:r><mc:AlternateContent><mc:Choice><w:r><w:t> boxed</w:t></w:r></mc:Choice><mc:Fallback><w:r><w:t> boxed</w:t></w:r></mc:Fallback></mc:AlternateContent></w:p>"#;
    assert_eq!(read(&docx(body), 1_000).unwrap().text, "Order boxed\n");
}

#[test]
fn a_huge_table_row_stops_at_the_limit_before_it_ends() {
    let cells = format!("<w:tc>{}</w:tc>", para(&"c".repeat(50))).repeat(2_000);
    let read = read(&docx(&format!("<w:tbl><w:tr>{cells}</w:tr></w:tbl>")), 300).unwrap();
    assert_eq!((read.text.len(), read.truncated), (300, true));
    let start = format!("{} | {}", "c".repeat(50), "c".repeat(50));
    assert!(read.text.starts_with(&start));
}

#[test]
fn a_row_of_empty_cells_stops_at_the_limit_too() {
    let rows = format!("<w:tbl><w:tr>{}</w:tr></w:tbl>", "<w:tc/>".repeat(2_000));
    let cut = read(&docx(&rows), 300).unwrap();
    assert_eq!((cut.text, cut.truncated), (" | ".repeat(100), true));
    let whole = read(&docx(&rows), 10_000).unwrap();
    assert_eq!(whole.text.len(), 1_999 * 3 + 1);
    assert!(!whole.truncated);
}

#[test]
fn references_and_line_ends_read_as_what_they_stand_for() {
    let body = para("M&amp;M &#8377;5 &lt; <![CDATA[a & b]]>\r\nnext");
    assert_eq!(
        read(&docx(&body), 1_000).unwrap().text,
        "M&M \u{20b9}5 < a & b\nnext\n"
    );
}

// ------------------------------------------------------------------ Excel

#[test]
fn every_sheet_reads_as_csv_with_strings_dates_and_gaps() {
    let rows = r##"<row r="1"><c r="A1" t="s"><v>0</v></c><c r="C1" t="s"><v>1</v></c></row><row r="2"><c r="A2" s="1"><v>46361</v></c><c r="B2" s="2"><v>46361.5</v></c><c r="C2" s="3"><v>24450.5</v></c></row><row r="3"><c r="A3" t="b"><v>1</v></c><c r="B3" t="inlineStr"><is><t>a, b</t></is></c><c r="C3" t="e"><v>#DIV/0!</v></c></row><row r="4"><c r="A4" s="1"/></row>"##;
    let book = xlsx(&Book {
        sheets: &[
            ("Trades", rows),
            ("Notes", r#"<row r="1"><c r="A1" t="s"><v>2</v></c></row>"#),
        ],
        strings: &["Symbol", "Price", "Done"],
        ..Book::default()
    });
    assert_eq!(
        read(&book, 10_000),
        Ok(Document {
            mime: MIME_XLSX,
            text: "Sheet: Trades\nSymbol,,Price\n2026-12-05,2026-12-05 12:00:00,24450.5\n\
                   TRUE,\"a, b\",#DIV/0!\n\nSheet: Notes\nDone\n"
                .into(),
            truncated: false,
        })
    );
}

#[test]
fn the_1904_date_system_is_followed() {
    let book = xlsx(&Book {
        sheets: &[("S", r#"<row r="1"><c r="A1" s="1"><v>0</v></c></row>"#)],
        from_1904: true,
        ..Book::default()
    });
    assert_eq!(read(&book, 1_000).unwrap().text, "Sheet: S\n1904-01-01\n");
}

/// A date cell may hold anything: what is no date is shown as it is.
#[test]
fn a_number_that_is_no_day_is_shown_as_it_is() {
    for held in ["soon", "nan", "inf", "-inf", "1e300", "-900000000"] {
        let rows = format!(r#"<row><c s="1"><v>{held}</v></c></row>"#);
        assert_eq!(
            read(&sheet(&rows), 1_000).unwrap().text,
            format!("Sheet: S\n{held}\n")
        );
    }
}

#[test]
fn a_long_sheet_stops_at_the_limit() {
    let rows: String = (1..5_000)
        .map(|n| format!(r#"<row r="{n}"><c r="A{n}"><v>{n}</v></c></row>"#))
        .collect();
    let read = read(&sheet(&rows), 200).unwrap();
    assert_eq!((read.text.len(), read.truncated), (200, true));
    assert!(read.text.starts_with("Sheet: S\n1\n2\n3\n"));
}

#[test]
fn a_cell_past_the_last_column_is_skipped() {
    let rows = r#"<row r="1"><c r="A1"><v>1</v></c><c r="ZZZZZZZZ1"><v>2</v></c><c r="XFE1"><v>3</v></c></row>"#;
    assert_eq!(read(&sheet(rows), 100_000).unwrap().text, "Sheet: S\n1,2\n");
}

#[test]
fn a_wide_row_of_long_strings_stops_at_the_limit() {
    let cells: String = (b'A'..=b'Z')
        .map(|c| format!(r#"<c r="{}1" t="s"><v>0</v></c>"#, char::from(c)))
        .collect();
    let long = "s".repeat(5_000);
    let book = xlsx(&Book {
        sheets: &[("S", format!(r#"<row r="1">{cells}</row>"#).as_str())],
        strings: &[long.as_str()],
        ..Book::default()
    });
    let read = read(&book, 12_000).unwrap();
    assert_eq!((read.text.len(), read.truncated), (12_000, true));
}

#[test]
fn reading_stops_at_the_first_cell_whose_string_was_not_kept() {
    let rows: String = (0..4)
        .map(|n| format!(r#"<row><c r="A{}" t="s"><v>{n}</v></c></row>"#, n + 1))
        .collect();
    let book = xlsx(&Book {
        sheets: &[("S", rows.as_str())],
        strings: &["a", "b", "c", "d"],
        ..Book::default()
    });
    let read = limited(&book, 1_000, |l| l.shared_strings = 2).unwrap();
    assert_eq!(
        (read.text.as_str(), read.truncated),
        ("Sheet: S\na\nb\n", true)
    );
}

/// A relation's target is looked up in the archive and nowhere else.
#[test]
fn a_sheet_is_found_by_its_target_inside_the_archive_only() {
    let rows = r#"<row><c><v>7</v></c></row>"#;
    for (target, found) in [
        ("worksheets/sheet1.xml", true),
        ("/xl/worksheets/sheet1.xml", true),
        ("./worksheets/../worksheets/sheet1.xml", true),
        ("../../../../etc/passwd", false),
        ("/etc/passwd", false),
        ("file:///etc/passwd", false),
    ] {
        let book = xlsx(&Book {
            sheets: &[("S", rows)],
            first_target: target,
            ..Book::default()
        });
        let shown = if found { "Sheet: S\n7\n" } else { "" };
        assert_eq!(read(&book, 1_000).unwrap().text, shown, "{target}");
    }
}

/// Looking for the end of each bracket costs the square of the format's
/// length, and a part may hold sixteen megabytes of it.
#[test]
fn a_number_format_made_to_be_slow_is_cut() {
    let slow = "[_a".repeat(300_000);
    let book = xlsx(&Book {
        sheets: &[("S", r#"<row><c s="2"><v>1</v></c></row>"#)],
        format: slow.as_str(),
        ..Book::default()
    });
    let started = Instant::now();
    assert_eq!(
        limited(&book, 1_000, |l| l.ratio = u64::MAX).unwrap().text,
        "Sheet: S\n1\n"
    );
    assert!(started.elapsed().as_secs() < 5, "{:?}", started.elapsed());
}

// ------------------------------------------------------------------- zips

#[test]
fn a_zip_lists_its_files_and_shows_the_small_text_ones() {
    let big = vec![b'y'; listing::MOST_SHOWN_BYTES as usize + 1];
    let inner = archive(&[("secret.txt", b"inside the inner archive")]);
    let data = archive(&[
        ("trades/dec.csv", b"symbol,qty\nSBIN,10\n"),
        ("chart.png", b"\x89PNG\r\n\x1a\n\x00\x00"),
        ("big.txt", &big),
        ("bad\x07name.txt", b"ok"),
        ("inner.zip", &inner),
        ("../../up.txt", b"only a name"),
    ]);
    let read = read(&data, 100_000).unwrap();
    assert_eq!(read.mime, MIME_ZIP);
    assert!(read
        .text
        .starts_with("A zip archive of 6 files:\n- trades/dec.csv (19 bytes)\n"));
    assert!(read
        .text
        .contains("--- trades/dec.csv ---\nsymbol,qty\nSBIN,10\n"));
    assert!(read.text.contains("--- bad?name.txt ---\nok\n"));
    assert!(read.text.contains("--- ../../up.txt ---\nonly a name\n"));
    for unread in [
        "--- chart.png",
        "--- big.txt",
        "--- inner.zip",
        "inside the",
    ] {
        assert!(!read.text.contains(unread), "{unread}");
    }
}

#[test]
fn a_long_listing_names_how_many_more() {
    let names: Vec<String> = (0..5).map(|n| format!("f{n}.bin")).collect();
    let parts: Vec<(&str, &[u8])> = names.iter().map(|n| (n.as_str(), &b"\0"[..])).collect();
    let read = limited(&archive(&parts), 10_000, |l| l.listed = 2).unwrap();
    assert!(read.text.ends_with("- f1.bin (1 bytes)\n- and 3 more\n"));
}

#[test]
fn a_file_in_another_compression_is_listed_but_not_shown() {
    let data = with_headers(archive(&[("a.txt", b"hello")]), |h| h[2] = 12);
    assert_eq!(
        read(&data, 1_000).unwrap().text,
        "A zip archive of 1 file:\n- a.txt (5 bytes)\n"
    );
}

// --------------------------------------------------------------- refusals

fn locked(data: Vec<u8>) -> Vec<u8> {
    with_headers(data, |h| h[0] |= 1)
}

/// The size a part says it holds, in both its headers.
fn claiming(data: Vec<u8>, size: u32) -> Vec<u8> {
    with_headers(data, |h| h[16..20].copy_from_slice(&size.to_le_bytes()))
}

#[test]
fn a_part_past_its_size_is_refused_before_it_is_unpacked() {
    let data = docx(&para(&"z".repeat(200_000)));
    assert_eq!(
        limited(&data, 1_000_000, |l| l.part_bytes = 100_000),
        Err(Refusal::PartTooLarge(0))
    );
    // Nothing of it was unpacked: its word alone is refused.
    let empty = claiming(docx(""), 17_000_000);
    assert_eq!(read(&empty, 100), Err(Refusal::PartTooLarge(16)));
}

#[test]
fn everything_unpacked_together_is_bounded() {
    let rows: String = (1..4_000)
        .map(|n| format!(r#"<row r="{n}"><c r="A{n}"><v>{n}</v></c></row>"#))
        .collect();
    assert_eq!(
        limited(&sheet(&rows), 10_000_000, |l| l.unpacked_bytes = 50_000),
        Err(Refusal::TooLarge(0))
    );
}

#[test]
fn a_part_packed_far_too_tightly_is_refused() {
    let bomb = docx(&para(&"z".repeat(3_000_000)));
    assert!(bomb.len() < 10_000, "{}", bomb.len());
    assert_eq!(read(&bomb, 100), Err(Refusal::TooTight));
    // What traders attach packs well too, and is read.
    let rows: String = (1..40_000)
        .map(|n| format!(r#"<row r="{n}"><c r="A{n}" t="s"><v>0</v></c></row>"#))
        .collect();
    let log = xlsx(&Book {
        sheets: &[("Log", rows.as_str())],
        strings: &["NIFTY"],
        ..Book::default()
    });
    assert!(read(&log, 100).unwrap().truncated);
}

#[test]
fn a_part_that_holds_more_than_it_says_is_damaged() {
    let data = claiming(docx(&para(&"z".repeat(200_000))), 100);
    assert_eq!(read(&data, 1_000_000), Err(Refusal::Damaged));
}

/// The same bytes under many names: each is small, all of them are not.
#[test]
fn files_that_share_their_bytes_are_refused() {
    let mut zip = writer(&[("a0.txt", &[b'a'; 15_000])]);
    for n in 1..50 {
        zip.shallow_copy_file("a0.txt", &format!("a{n}.txt"))
            .unwrap();
    }
    let data = zip.finish().unwrap().into_inner();
    assert_eq!(read(&data, 1_000_000), Err(Refusal::Damaged));
}

#[test]
fn too_many_files_are_refused() {
    let parts: [(&str, &[u8]); 4] = [("a", b"x"), ("b", b"x"), ("c", b"x"), ("d", b"x")];
    assert_eq!(
        limited(&archive(&parts), 1_000, |l| l.files = 3),
        Err(Refusal::TooManyFiles(3))
    );
}

#[test]
fn a_file_that_takes_too_long_is_refused() {
    for data in [docx(&para("a")), sheet(""), archive(&[("a.txt", b"x")])] {
        assert_eq!(
            limited(&data, 1_000, |l| l.time = Duration::ZERO),
            Err(Refusal::TooSlow)
        );
    }
}

#[test]
fn a_password_protected_document_is_refused() {
    assert_eq!(
        read(&locked(docx("")), 1_000),
        Err(Refusal::PasswordProtected)
    );
}

#[test]
fn a_part_in_another_compression_is_refused() {
    let data = with_headers(docx(""), |h| h[2] = 12);
    assert_eq!(read(&data, 1_000), Err(Refusal::Compression));
}

#[test]
fn a_doctype_or_an_entity_is_refused() {
    let external = r#"<!DOCTYPE d [<!ENTITY a SYSTEM "file:///etc/passwd">]>"#;
    for doctype in [
        r#"<!DOCTYPE d [<!ENTITY a "aaaa">]>"#,
        external,
        "<!DOCTYPE d>",
    ] {
        let xml = format!(
            "{PROLOG}{doctype}<w:document {W}><w:body>{}</w:body></w:document>",
            para("&a;")
        );
        let data = archive(&[("word/document.xml", xml.as_bytes())]);
        assert_eq!(read(&data, 1_000), Err(Refusal::Declaration), "{doctype}");
    }
    assert_eq!(read(&docx(&para("&a;")), 1_000), Err(Refusal::Damaged));
}

/// Office writes UTF-8 only.
#[test]
fn a_part_in_another_encoding_is_refused() {
    let xml = format!(
        "<?xml version=\"1.0\" encoding=\"utf-16\"?><!DOCTYPE d>{}",
        para("x")
    );
    let wide: Vec<u8> = [0xff, 0xfe]
        .into_iter()
        .chain(xml.encode_utf16().flat_map(u16::to_le_bytes))
        .collect();
    let latin = b"<w:document><w:p><w:r><w:t>caf\xe9</w:t></w:r></w:p></w:document>";
    for body in [&wide[..], latin] {
        let data = archive(&[("word/document.xml", body)]);
        assert_eq!(read(&data, 1_000), Err(Refusal::NotUtf8));
    }
}

#[test]
fn a_part_that_is_not_whole_xml_is_damaged() {
    for body in [
        "",
        "<w:document",
        "<w:document><w:p>",
        "<w:document></w:p>",
        "<w:document/><w:document/>",
        "<w:document/>after",
        "before<w:document/>",
        "<w:document><w:p>&#1;</w:p></w:document>",
        "<w:document><w:p>\u{1}</w:p></w:document>",
        "<w:document a></w:document>",
    ] {
        let data = archive(&[("word/document.xml", body.as_bytes())]);
        assert_eq!(read(&data, 1_000), Err(Refusal::Damaged), "{body:?}");
    }
}

#[test]
fn xml_deeper_or_wider_than_office_writes_is_refused() {
    let nested = |n: usize| docx(&format!("{}{}", "<w:sdt>".repeat(n), "</w:sdt>".repeat(n)));
    assert!(read(&nested(250), 1_000).is_ok());
    assert_eq!(read(&nested(300), 1_000), Err(Refusal::TooIntricate));
    let wide = |n: usize| docx(&format!("<w:p{}/>", " a=\"\"".repeat(n)));
    assert!(read(&wide(250), 1_000).is_ok());
    assert_eq!(read(&wide(300), 1_000), Err(Refusal::TooIntricate));
}

#[test]
fn bytes_that_only_start_like_a_zip_are_refused() {
    let data = [ZIP_SIGNATURE, &[0; 64]].concat();
    assert_eq!(read(&data, 1_000), Err(Refusal::NotReadable));
}

#[test]
fn a_workbook_without_its_sheets_reads_as_nothing() {
    let data = archive(&[("xl/workbook.xml", b"<workbook/>")]);
    assert_eq!(read(&data, 1_000).unwrap().text, "");
}
