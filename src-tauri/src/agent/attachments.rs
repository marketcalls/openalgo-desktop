//! Files on a chat turn (the web's `services/agent/attachments.py`).
//!
//! An image goes to the provider as an image part and a PDF whole, as a file
//! part: the provider reads its pages itself, scans and charts included. A
//! text file is folded into the message inside an `<attachment>` block, as
//! every other piece of text that entered as data is, and so is the text of
//! a Word, Excel or zip file ([`documents`]), cut at the same length.
//!
//! The bytes decide what a file is (a signature, or UTF-8 with no control
//! characters); a declared type that contradicts them is refused, never
//! reinterpreted. Everything is bounded before the next byte is decoded: 4
//! files, 4 MB each, 8 MB per turn, 20,000 characters of text. Only metadata
//! (name, type, size, digest) is stored with the message; never the bytes.
//! A PDF is sent on its own turn only (`run::history`).

use crate::agent::documents;
use crate::agent::prompts::untrusted::wrap_attachment;
use base64::Engine;
use regex::Regex;
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::sync::LazyLock;

/// Files per turn.
pub const MAX_ATTACHMENTS: usize = 4;
/// Decoded bytes in one file.
pub const MAX_ATTACHMENT_BYTES: usize = 4_000_000;
/// Decoded bytes across the turn.
pub const MAX_TOTAL_BYTES: usize = 8_000_000;
/// Characters of one text file.
pub const MAX_TEXT_CHARS: usize = 20_000;
/// Characters of a filename kept.
pub const MAX_NAME_CHARS: usize = 120;
/// Base64 characters accepted before decoding.
pub const MAX_ENCODED_CHARS: usize = (MAX_ATTACHMENT_BYTES * 4) / 3 + 4096;

const IMAGE_SIGNATURES: &[(&[u8], &str)] = &[
    (b"\x89PNG\r\n\x1a\n", "image/png"),
    (b"\xff\xd8\xff", "image/jpeg"),
    (b"GIF87a", "image/gif"),
    (b"GIF89a", "image/gif"),
];

const REJECTED_SIGNATURES: &[(&[u8], &str)] = &[
    (b"\x1f\x8b", "a gzip archive"),
    (b"Rar!\x1a\x07", "a RAR archive"),
    (b"7z\xbc\xaf\x27\x1c", "a 7-Zip archive"),
    (b"\x7fELF", "an executable"),
    (b"MZ", "an executable"),
    (b"%!PS", "a PostScript file"),
];

/// The container of a .doc, a .xls and every password-protected Office file.
const OLE_SIGNATURE: &[u8] = b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1";

const MIME_PDF: &str = "application/pdf";
const PDF_SIGNATURE: &[u8] = b"%PDF-";
/// The trailer key of an encrypted PDF. Providers refuse one, so it is
/// refused here with what to do about it.
const PDF_ENCRYPTED: &[u8] = b"/Encrypt";

/// Types a client may give a text file; Windows labels a .csv
/// `application/vnd.ms-excel`.
const TEXT_DECLARATIONS: &[&str] = &[
    "text/plain",
    "text/csv",
    "application/vnd.ms-excel",
    "text/markdown",
    "text/x-markdown",
    "text/tab-separated-values",
    "text/x-python",
    "text/xml",
    "text/html",
    "application/json",
    "application/x-ndjson",
    "application/xml",
    "application/csv",
];

/// Types a client may give any zip-based file: a Word or Excel file is a zip.
const ZIP_DECLARATIONS: &[&str] = &[
    documents::MIME_ZIP,
    "application/x-zip-compressed",
    "application/x-zip",
];

/// A document or workbook with macros reads exactly like a plain one.
const MACRO_ALIASES: &[(&str, &str)] = &[
    (
        documents::MIME_DOCX,
        "application/vnd.ms-word.document.macroenabled.12",
    ),
    (
        documents::MIME_XLSX,
        "application/vnd.ms-excel.sheet.macroenabled.12",
    ),
];

const SUPPORTED: &str =
    "Attach a PNG, JPEG, GIF or WebP image, a PDF, a text file, or a Word, Excel or zip file.";

static DATA_URL: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(r"(?i)\Adata:([A-Za-z0-9!#$&^_.+-]+/[A-Za-z0-9!#$&^_.+-]+)?;base64,").ok()
});

/// A refusal, written for the trader and naming the file. Never carries
/// file content.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AttachmentError(pub String);

/// What a file is, by its bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Image,
    Pdf,
    Text,
    /// A Word, Excel or zip file, by its text.
    Document,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Image => "image",
            Kind::Pdf => "pdf",
            Kind::Text => "text",
            Kind::Document => "document",
        }
    }

    /// Its bytes travel to the model as a part of their own, not as text.
    pub fn is_media(self) -> bool {
        matches!(self, Kind::Image | Kind::Pdf)
    }
}

/// One accepted file.
#[derive(Debug, Clone)]
pub struct Attachment {
    pub name: String,
    pub kind: Kind,
    /// The type the bytes sniff as.
    pub mime: String,
    /// The type the client declared (decides nothing).
    pub declared: String,
    pub size: usize,
    /// The first 12 hex characters of the bytes' SHA-256.
    pub digest: String,
    /// The bytes of an image or a PDF; empty for the others.
    pub data: Vec<u8>,
    /// The text of a text file or a document; empty for the others.
    pub text: String,
    /// A document's text stops before the end of the file.
    pub truncated: bool,
}

/// C0 and C1 control characters other than tab, newline and carriage return.
pub(super) fn not_text(c: char) -> bool {
    matches!(c as u32, 0x00..=0x08 | 0x0b | 0x0c | 0x0e..=0x1f | 0x7f..=0x9f)
}

fn clean_name(value: Option<&Value>, index: usize) -> String {
    let raw = match value {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(s)) => s.clone(),
        Some(other) => other.to_string(),
    };
    let base = raw.replace('\\', "/");
    let last = base.rsplit('/').next().unwrap_or("");
    let cleaned: String = last
        .chars()
        .filter(|c| !not_text(*c))
        .collect::<String>()
        .replace(['\n', '\r'], " ");
    let trimmed: String = cleaned.trim().chars().take(MAX_NAME_CHARS).collect();
    if trimmed.is_empty() {
        format!("attachment-{}", index + 1)
    } else {
        trimmed
    }
}

fn clean_mime(value: &str) -> String {
    let text = value.split(';').next().unwrap_or("").trim().to_lowercase();
    match text.as_str() {
        "image/jpg" | "image/pjpeg" => "image/jpeg".into(),
        "application/x-pdf" => MIME_PDF.into(),
        _ => text,
    }
}

/// What the bytes are, read as far as the turn needs them.
struct Contents {
    kind: Kind,
    mime: &'static str,
    text: String,
    truncated: bool,
}

impl Contents {
    fn media(kind: Kind, mime: &'static str) -> Self {
        Self {
            kind,
            mime,
            text: String::new(),
            truncated: false,
        }
    }
}

fn read_contents(data: &[u8]) -> Result<Contents, String> {
    if let Some((_, mime)) = IMAGE_SIGNATURES
        .iter()
        .find(|(sig, _)| data.starts_with(sig))
    {
        return Ok(Contents::media(Kind::Image, mime));
    }
    if data.len() >= 12 && &data[..4] == b"RIFF" && &data[8..12] == b"WEBP" {
        return Ok(Contents::media(Kind::Image, "image/webp"));
    }
    if data.starts_with(PDF_SIGNATURE) {
        if data
            .windows(PDF_ENCRYPTED.len())
            .any(|w| w == PDF_ENCRYPTED)
        {
            return Err(
                "is a password-protected PDF. Save a copy without the password, then attach it."
                    .into(),
            );
        }
        return Ok(Contents::media(Kind::Pdf, MIME_PDF));
    }
    if data.starts_with(documents::ZIP_SIGNATURE) {
        let document = documents::read(data, MAX_TEXT_CHARS).map_err(|r| r.to_string())?;
        return Ok(Contents {
            kind: Kind::Document,
            mime: document.mime,
            text: document.text,
            truncated: document.truncated,
        });
    }
    if data.starts_with(OLE_SIGNATURE) {
        return Err(
            "is an older or password-protected Office file. Save it as .docx or .xlsx with no \
             password, then attach it."
                .into(),
        );
    }
    if let Some((_, what)) = REJECTED_SIGNATURES
        .iter()
        .find(|(sig, _)| data.starts_with(sig))
    {
        return Err(format!("is {what}, which is not supported. {SUPPORTED}"));
    }
    match std::str::from_utf8(data) {
        Ok(text) if !text.chars().any(not_text) => Ok(Contents {
            kind: Kind::Text,
            mime: "text/plain",
            text: text.to_string(),
            truncated: false,
        }),
        _ => Err(format!("is not a supported file. {SUPPORTED}")),
    }
}

/// A declared type that the bytes contradict is refused: the client is
/// confused or lying about the file, and going on with the bytes alone
/// would hide it.
fn check_declaration(kind: Kind, sniffed: &str, declared: &str) -> Result<(), String> {
    if declared.is_empty() || declared == "application/octet-stream" || declared == sniffed {
        return Ok(());
    }
    let (agrees, bytes) = match kind {
        Kind::Image | Kind::Pdf => (false, sniffed),
        Kind::Text => (TEXT_DECLARATIONS.contains(&declared), "plain text"),
        Kind::Document => (
            ZIP_DECLARATIONS.contains(&declared) || MACRO_ALIASES.contains(&(sniffed, declared)),
            sniffed,
        ),
    };
    if agrees {
        return Ok(());
    }
    Err(format!(
        "was sent as {declared} but its bytes are {bytes}. Send the file with its real type."
    ))
}

fn decode(raw: Option<&Value>) -> Result<(Vec<u8>, String), String> {
    let Some(Value::String(raw)) = raw else {
        return Err("carries no data.".into());
    };
    let mut payload = raw.trim();
    if payload.is_empty() {
        return Err("carries no data.".into());
    }
    let mut inline_mime = String::new();
    if let Some(m) = DATA_URL.as_ref().and_then(|re| re.captures(payload)) {
        inline_mime = clean_mime(m.get(1).map(|g| g.as_str()).unwrap_or(""));
        let end = m.get(0).map(|g| g.end()).unwrap_or(0);
        payload = &payload[end..];
    }
    if payload.chars().count() > MAX_ENCODED_CHARS {
        return Err(format!(
            "is larger than the {} kB limit for one file.",
            MAX_ATTACHMENT_BYTES / 1000
        ));
    }
    let data = base64::engine::general_purpose::STANDARD
        .decode(payload)
        .map_err(|_| String::from("is not valid base64."))?;
    if data.is_empty() {
        return Err("is empty.".into());
    }
    Ok((data, inline_mime))
}

fn accept_one(name: String, item: &Map<String, Value>) -> Result<Attachment, String> {
    let (data, inline_mime) = decode(item.get("data"))?;
    if data.len() > MAX_ATTACHMENT_BYTES {
        return Err(format!(
            "is {} kB, over the {} kB limit for one file.",
            data.len() / 1000,
            MAX_ATTACHMENT_BYTES / 1000
        ));
    }
    let contents = read_contents(&data)?;
    let declared = match item.get("mime") {
        Some(Value::String(s)) => clean_mime(s),
        Some(Value::Null) | None => String::new(),
        Some(other) => clean_mime(&other.to_string()),
    };
    let declared = if declared.is_empty() {
        inline_mime
    } else {
        declared
    };
    check_declaration(contents.kind, contents.mime, &declared)?;
    Ok(Attachment {
        name,
        kind: contents.kind,
        mime: contents.mime.into(),
        declared,
        size: data.len(),
        digest: hex::encode(Sha256::digest(&data))[..12].to_string(),
        data: if contents.kind.is_media() {
            data
        } else {
            Vec::new()
        },
        text: contents.text,
        truncated: contents.truncated,
    })
}

/// Validate a turn's `attachments` and return the accepted files, in order.
/// Any refusal refuses the whole turn: a turn that went out without the file
/// the question was about is the failure this exists to prevent. Unpacking a
/// document takes time: call it on the blocking pool.
pub fn parse_attachments(raw: Option<&Value>) -> Result<Vec<Attachment>, AttachmentError> {
    let items = match raw {
        None | Some(Value::Null) => return Ok(Vec::new()),
        Some(Value::Array(a)) if a.is_empty() => return Ok(Vec::new()),
        Some(Value::Array(a)) => a,
        Some(_) => return Err(AttachmentError("attachments must be a list.".into())),
    };
    if items.len() > MAX_ATTACHMENTS {
        return Err(AttachmentError(format!(
            "A turn may carry at most {} attachments; {} were sent.",
            MAX_ATTACHMENTS,
            items.len()
        )));
    }
    let mut accepted = Vec::new();
    let mut total = 0usize;
    for (index, item) in items.iter().enumerate() {
        let Value::Object(item) = item else {
            return Err(AttachmentError(format!(
                "Attachment {} must be a JSON object.",
                index + 1
            )));
        };
        let name = clean_name(item.get("name"), index);
        let file = accept_one(name.clone(), item)
            .map_err(|m| AttachmentError(format!("{} {}", name, m)))?;
        total += file.size;
        if total > MAX_TOTAL_BYTES {
            return Err(AttachmentError(format!(
                "The attachments total more than the {} kB limit for one turn.",
                MAX_TOTAL_BYTES / 1000
            )));
        }
        let chars = file.text.chars().count();
        if chars > MAX_TEXT_CHARS {
            return Err(AttachmentError(format!(
                "{} is {} characters, over the {} character limit for a text attachment. Attach a shorter extract.",
                file.name, chars, MAX_TEXT_CHARS
            )));
        }
        accepted.push(file);
    }
    tracing::info!(
        "Agent turn carries {} attachment(s): {}",
        accepted.len(),
        accepted
            .iter()
            .map(|a| format!("{} {} {}B", a.name, a.mime, a.size))
            .collect::<Vec<_>>()
            .join(", ")
    );
    Ok(accepted)
}

/// What the files of a turn ask of its model.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Carried {
    pub count: usize,
    /// It must read images.
    pub images: bool,
    /// It must read PDF files.
    pub pdfs: bool,
}

impl Carried {
    pub fn by(files: &[Attachment]) -> Self {
        let any = |kind| files.iter().any(|f| f.kind == kind);
        Self {
            count: files.len(),
            images: any(Kind::Image),
            pdfs: any(Kind::Pdf),
        }
    }
}

/// The text files and documents as `<attachment>` blocks, joined by blank
/// lines. A cut document's block says how much of it was read.
pub fn prompt_block(files: &[Attachment]) -> String {
    files
        .iter()
        .filter(|f| !f.kind.is_media())
        .map(|f| {
            let size = f.size.to_string();
            let read = f
                .truncated
                .then(|| format!("the first {} characters", f.text.chars().count()));
            wrap_attachment(
                &f.name,
                &f.text,
                &[
                    ("media_type", Some(f.mime.as_str())),
                    ("bytes", Some(size.as_str())),
                    ("read", read.as_deref()),
                ],
            )
        })
        .collect::<Vec<_>>()
        .join("\n\n")
}

/// What is stored on the message row: no bytes, no text.
pub fn stored_metadata(files: &[Attachment]) -> Vec<Value> {
    files
        .iter()
        .map(|f| {
            let mut kept = json!({
                "name": f.name,
                "kind": f.kind.as_str(),
                "mime": f.mime,
                "size": f.size,
                "digest": f.digest,
            });
            if f.truncated {
                kept["truncated"] = json!(true);
            }
            kept
        })
        .collect()
}

#[cfg(test)]
mod tests;
