//! Reading one web page from this computer, for `web_fetch` when no provider
//! with a key reads it (the web's `services/agent/page_reader.py`,
//! openalgo#2617).
//!
//! The address has passed the fetch boundary ([`super::fetch_url`]): the
//! trader wrote it or a search returned it. This module guards the
//! connection, because here the request leaves from the trader's own computer
//! and network:
//!
//! - **The public internet only.** http and https on ports 80 and 443, with
//!   no login in the address. Every host is looked up here, on every redirect too, and
//!   the request connects only when every address it has is on the internet,
//!   to those addresses ([`super::super::outbound::place`]). TLS still checks
//!   the name.
//! - **Nothing is sent but the request.** No cookie, no key, no address of the
//!   page before, no proxy.
//! - **Text only, and no links**: a page must not be able to hand the model an
//!   address to send something to ([`super::page_text`]). No script is run and
//!   nothing the page names is loaded.
//! - **Bounded**: [`MAX_BYTES`] as sent and again when unpacked,
//!   [`MAX_REDIRECTS`], [`Reach::time`] for the whole of it, and one of the
//!   web calls' places ([`Net::gate`]).
//!
//! Nothing here logs an address. What a page or its redirect says is outside
//! text, in a failure too: the tool wraps both.

use super::fetch_url::{redirect_refusal, MAX_URL_CHARS};
use super::page_text::{windows_1252, words_of, Words};
use super::providers::{status_failure, Failed, Failure, Net, Outcome};
use super::DIRECT;
use crate::agent::outbound::error_kind;
use crate::agent::outbound::place::{dialled, NotDialled, Place};
use crate::agent::providers::egress::{Lookup, SystemLookup};
use flate2::read::{DeflateDecoder, GzDecoder, ZlibDecoder};
use regex::bytes::Regex;
use reqwest_agent::header::{self, HeaderMap, HeaderName};
use reqwest_agent::Response;
use std::io::{ErrorKind, Read};
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};
use url::Url;

/// The most of a page that is read.
pub const MAX_BYTES: usize = 3_000_000;
pub const MAX_REDIRECTS: usize = 5;
const CONNECT_TIME: Duration = Duration::from_secs(6);
/// The longest silence of the host.
const READ_TIME: Duration = Duration::from_secs(10);
const USER_AGENT: &str = "Mozilla/5.0 (compatible; OpenAlgo agent page reader)";
const ACCEPT: &str = "text/html,application/xhtml+xml,text/plain;q=0.9,*/*;q=0.5";

const HTML_TYPES: &[&str] = &["text/html", "application/xhtml+xml"];
const TEXT_TYPES: &[&str] = &[
    "text/plain",
    "text/markdown",
    "text/csv",
    "text/xml",
    "application/json",
    "application/xml",
    "application/rss+xml",
    "application/atom+xml",
];
const PDF_TYPES: &[&str] = &["application/pdf", "application/x-pdf"];

const TOO_SLOW: &str = "The page took too long to answer.";
const NOT_REACHED: &str = "The page could not be reached.";
const PDF: &str = "That link is a PDF. Download it and attach it to the message: a model that reads PDFs then reads it whole.";
const NO_TEXT: &str = "The page has no readable text without a browser. An Exa, Firecrawl or TinyFish key under Web search in the agent settings reads such pages.";
const CUT: &str = "\n\n[The page is longer than this; the rest was not read.]";

static META_CHARSET: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r#"(?i)<meta[^>]+charset=["']?([A-Za-z0-9_.:-]+)"#).ok());

/// Where a read may connect, and for how long. Only a test changes it.
#[derive(Clone)]
pub struct Reach {
    pub lookup: Arc<dyn Lookup>,
    pub ports: Vec<u16>,
    pub place: Place,
    /// For all of a page, its redirects included.
    pub time: Duration,
}

impl Reach {
    /// The public internet, on the web's usual ports.
    pub fn internet() -> Reach {
        Reach {
            lookup: Arc::new(SystemLookup),
            ports: vec![80, 443],
            place: Place::Internet,
            time: Duration::from_secs(20),
        }
    }
}

/// A page as text.
#[derive(Debug, PartialEq, Eq)]
pub struct Page {
    pub words: Words,
    /// Where the last redirect ended.
    pub final_url: String,
    /// It was longer than [`MAX_BYTES`].
    pub cut: bool,
}

fn failed(kind: Failure, said: impl Into<String>) -> Failed {
    let said = said.into();
    Failed { kind, said }
}

/// Why a request brought no answer, or not all of it.
fn no_answer(e: reqwest_agent::Error) -> Failed {
    tracing::info!("A page read from this computer failed: {}", error_kind(&e));
    let said = if e.is_timeout() {
        TOO_SLOW
    } else {
        NOT_REACHED
    };
    failed(Failure::NoAnswer, said)
}

fn text(headers: &HeaderMap, name: HeaderName) -> &str {
    let value = headers.get(name).and_then(|value| value.to_str().ok());
    value.unwrap_or_default().trim()
}

impl Reach {
    /// An address a redirect leads to, before its host is looked up.
    fn checked(&self, url: &Url) -> Result<(), Failed> {
        let port = url.port_or_known_default();
        if !matches!(url.scheme(), "http" | "https") || url.host().is_none() {
            return Err("The page redirected to an address that is not a web page.".into());
        }
        if !url.username().is_empty() || url.password().is_some() {
            return Err("The page redirected to an address that carries a login.".into());
        }
        if !port.is_some_and(|port| self.ports.contains(&port)) {
            return Err("The page redirected to a non-standard port, so it is not read.".into());
        }
        if url.as_str().len() > MAX_URL_CHARS {
            return Err("The page redirected to an address that is too long.".into());
        }
        match redirect_refusal(url.as_str()) {
            Some(why) => Err(failed(Failure::Elsewhere, why)),
            None => Ok(()),
        }
    }

    async fn ask(&self, url: &Url) -> Result<Response, Failed> {
        let host = url.host_str().unwrap_or_default();
        let rules = dialled(&*self.lookup, url, self.place).await;
        let rules = rules.map_err(|refused| match refused {
            NotDialled::Unknown => {
                failed(Failure::NoAnswer, format!("{} could not be found.", host))
            }
            NotDialled::Elsewhere => failed(
                Failure::Elsewhere,
                format!(
                    "{} leads to a private or local address, so it is not read.",
                    host
                ),
            ),
            NotDialled::NoClient => failed(Failure::NoAnswer, NOT_REACHED),
        })?;
        let client = rules
            .connect_timeout(CONNECT_TIME)
            .read_timeout(READ_TIME)
            .build()
            .map_err(no_answer)?;
        let request = client
            .get(url.clone())
            .header(header::USER_AGENT, USER_AGENT)
            .header(header::ACCEPT, ACCEPT)
            .header(header::ACCEPT_ENCODING, "gzip, deflate")
            .header(header::ACCEPT_LANGUAGE, "en-IN,en;q=0.9");
        request.send().await.map_err(no_answer)
    }

    /// The page at `address`, after at most [`MAX_REDIRECTS`] redirects, each
    /// checked like the first.
    pub async fn read(&self, address: &str) -> Result<Page, Failed> {
        let mut at = Url::parse(address).map_err(|_| NOT_REACHED)?;
        for _ in 0..=MAX_REDIRECTS {
            self.checked(&at)?;
            let response = self.ask(&at).await?;
            let status = response.status().as_u16();
            let to = text(response.headers(), header::LOCATION);
            if matches!(status, 301 | 302 | 303 | 307 | 308) && !to.is_empty() {
                let to = at.join(to);
                at = to.map_err(|_| "The page redirected to an address that is not valid.")?;
                at.set_fragment(None);
                continue;
            }
            if status >= 400 {
                let said = format!(
                    "The page answered with HTTP {}, so there was nothing to read.",
                    status
                );
                return Err(failed(status_failure(status), said));
            }
            return page(response, at).await;
        }
        Err("The page redirected too many times to be read.".into())
    }
}

/// What a page says it is.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Declared {
    html: bool,
    charset: String,
    encoding: String,
}

fn declared(headers: &HeaderMap) -> Result<Declared, Failed> {
    let stated = text(headers, header::CONTENT_TYPE);
    let mut parts = stated.split(';').map(str::trim);
    let kind = parts.next().unwrap_or_default().to_ascii_lowercase();
    let kind = match kind.as_str() {
        "" => "text/html",
        kind => kind,
    };
    let charset = parts.find_map(|part| {
        let (name, value) = part.split_once('=')?;
        let named = name.trim().eq_ignore_ascii_case("charset");
        named.then(|| value.trim().trim_matches(['"', '\'']).to_string())
    });
    let html = HTML_TYPES.contains(&kind);
    if PDF_TYPES.contains(&kind) {
        return Err(PDF.into());
    }
    if !html && !TEXT_TYPES.contains(&kind) {
        let kind: String = kind.chars().take(60).collect();
        return Err(format!(
            "That link is a {} file, not a page that can be read as text.",
            kind
        )
        .into());
    }
    Ok(Declared {
        html,
        charset: charset.unwrap_or_default(),
        encoding: text(headers, header::CONTENT_ENCODING).to_ascii_lowercase(),
    })
}

async fn page(mut response: Response, at: Url) -> Result<Page, Failed> {
    let declared = declared(response.headers())?;
    let mut body = Vec::new();
    let mut cut = false;
    while let Some(chunk) = response.chunk().await.map_err(no_answer)? {
        let room = MAX_BYTES - body.len();
        cut = chunk.len() > room;
        body.extend_from_slice(&chunk[..chunk.len().min(room)]);
        if cut {
            break;
        }
    }
    drop(response);
    // Up to a few megabytes of markup.
    let read = tokio::task::spawn_blocking(move || words(&body, &declared));
    let (words, shortened) = read.await.map_err(|_| NOT_REACHED)??;
    Ok(Page {
        words,
        final_url: at.into(),
        cut: cut || shortened,
    })
}

/// The words of what was received, and whether it was cut as it was unpacked.
fn words(body: &[u8], declared: &Declared) -> Result<(Words, bool), Failed> {
    let (raw, cut) = match declared.encoding.as_str() {
        "" | "identity" => (None, false),
        "gzip" | "x-gzip" | "deflate" => {
            let (raw, cut) =
                unpacked(body).ok_or("The page was sent compressed and could not be unpacked.")?;
            (Some(raw), cut)
        }
        _ => return Err("The page was sent compressed in a way that cannot be read.".into()),
    };
    let text = characters(raw.as_deref().unwrap_or(body), &declared.charset);
    let words = if declared.html {
        words_of(&text)
    } else {
        Words {
            text,
            title: String::new(),
        }
    };
    if words.text.trim().is_empty() {
        return Err(NO_TEXT.into());
    }
    Ok((words, cut))
}

/// A body unpacked, at most [`MAX_BYTES`] of it, and whether there was more.
/// Some hosts send `deflate` without its header.
fn unpacked(body: &[u8]) -> Option<(Vec<u8>, bool)> {
    bounded(GzDecoder::new(body))
        .or_else(|| bounded(ZlibDecoder::new(body)))
        .or_else(|| bounded(DeflateDecoder::new(body)))
}

fn bounded(mut packed: impl Read) -> Option<(Vec<u8>, bool)> {
    let mut out = Vec::new();
    let mut piece = vec![0; 64 * 1024];
    loop {
        match packed.read(&mut piece) {
            Ok(0) => return Some((out, false)),
            Ok(read) => {
                let room = MAX_BYTES - out.len();
                out.extend_from_slice(&piece[..read.min(room)]);
                if read > room {
                    return Some((out, true));
                }
            }
            // It was cut as it was received.
            Err(e) if e.kind() == ErrorKind::UnexpectedEof && !out.is_empty() => {
                return Some((out, true));
            }
            Err(_) => return None,
        }
    }
}

/// The body as characters: in the set its header names, or its markup, and
/// UTF-8 otherwise. Of another set than these two the letters of ASCII are
/// right, and figures with them.
fn characters(raw: &[u8], charset: &str) -> String {
    let start = &raw[..raw.len().min(4096)];
    let in_markup = META_CHARSET.as_ref().and_then(|re| re.captures(start));
    let in_markup = in_markup.map(|found| String::from_utf8_lossy(&found[1]).into_owned());
    let named = [charset.to_string(), in_markup.unwrap_or_default()]
        .into_iter()
        .find(|name| !name.trim().is_empty())
        .unwrap_or_default()
        .to_ascii_lowercase();
    match named.as_str() {
        "iso-8859-1" | "iso8859-1" | "latin1" | "latin-1" | "windows-1252" | "cp1252" => {
            raw.iter().map(|byte| windows_1252(*byte)).collect()
        }
        _ => {
            let text = String::from_utf8_lossy(raw);
            text.strip_prefix('\u{feff}').unwrap_or(&text).to_string()
        }
    }
}

/// Read a page for `web_fetch` (`_direct_fetch`), in one of the places web
/// calls have.
pub async fn fetch(net: &Net, url: &str) -> Outcome {
    let Ok(_place) = tokio::time::timeout(net.gate_wait, net.gate.acquire()).await else {
        return Outcome::busy(DIRECT, "Web fetch");
    };
    let started = Instant::now();
    let read = tokio::time::timeout(net.pages.time, net.pages.read(url)).await;
    let too_slow = |_| Err(failed(Failure::NoAnswer, TOO_SLOW));
    let page = match read.unwrap_or_else(too_slow) {
        Ok(page) => page,
        Err(why) => return Outcome::failed(DIRECT, why),
    };
    tracing::info!(
        "A page read from this computer has {} bytes of text, in {} ms",
        page.words.text.len(),
        started.elapsed().as_millis()
    );
    let mut text = page.words.text;
    if page.cut {
        text.push_str(CUT);
    }
    Outcome {
        ok: true,
        provider: DIRECT,
        text,
        title: page.words.title,
        final_url: page.final_url,
        ..Outcome::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::write::{DeflateEncoder, GzEncoder, ZlibEncoder};
    use flate2::Compression;
    use std::io::Write;

    fn declared_by(kind: &str, encoding: &str) -> Declared {
        let mut headers = HeaderMap::new();
        headers.insert(header::CONTENT_TYPE, kind.parse().unwrap());
        headers.insert(header::CONTENT_ENCODING, encoding.parse().unwrap());
        declared(&headers).unwrap()
    }

    fn read(body: &[u8], kind: &str, encoding: &str) -> (String, bool) {
        let (words, cut) = words(body, &declared_by(kind, encoding)).unwrap();
        (words.text, cut)
    }

    fn gzip(text: &[u8]) -> Vec<u8> {
        let mut to = GzEncoder::new(Vec::new(), Compression::fast());
        to.write_all(text).unwrap();
        to.finish().unwrap()
    }

    /// The web's `test_a_compressed_page_is_unpacked`, in each form a host
    /// sends, a body that was cut included.
    #[test]
    fn a_compressed_page_is_unpacked() {
        let page = b"<p>Compressed close 24,450</p>";
        let mut zlib = ZlibEncoder::new(Vec::new(), Compression::fast());
        zlib.write_all(page).unwrap();
        let mut raw = DeflateEncoder::new(Vec::new(), Compression::fast());
        raw.write_all(page).unwrap();
        for (body, encoding) in [
            (gzip(page), "gzip"),
            (gzip(page), "X-GZIP"),
            (zlib.finish().unwrap(), "deflate"),
            (raw.finish().unwrap(), "deflate"),
        ] {
            let (text, cut) = read(&body, "text/html", encoding);
            assert_eq!((text.as_str(), cut), ("Compressed close 24,450", false));
        }
        let noise: String = (0..200_000u32)
            .map(|n| char::from(b'a' + (n.wrapping_mul(2_654_435_761) >> 27) as u8 % 26))
            .collect();
        let whole = gzip(noise.as_bytes());
        let (text, cut) = read(&whole[..whole.len() / 2], "text/plain", "gzip");
        assert!(cut && noise.starts_with(&text));
    }

    /// A small body that unpacks to a great deal is cut as it is unpacked.
    #[test]
    fn a_page_that_unpacks_to_a_great_deal_is_cut() {
        let packed = gzip(&vec![b'x'; MAX_BYTES * 20]);
        assert!(packed.len() < MAX_BYTES, "what is sent is within the limit");
        let (text, cut) = read(&packed, "text/plain", "gzip");
        assert_eq!((text.len(), cut), (MAX_BYTES, true));
    }

    /// The web's `test_the_page_s_own_character_set_is_used`.
    #[test]
    fn the_pages_own_character_set_is_used() {
        for (body, kind, says) in [
            (
                b"<p>Caf\xe9</p>".as_slice(),
                "text/html; charset=iso-8859-1",
                "Caf\u{e9}",
            ),
            (
                b"<meta charset=\"windows-1252\"><p>\x93Quoted\x94</p>",
                "text/html",
                "\u{201c}Quoted\u{201d}",
            ),
            (
                "\u{feff}<p>\u{20b9}5</p>".as_bytes(),
                "text/html; Charset=\"UTF-8\"",
                "\u{20b9}5",
            ),
            (
                b"<p>24,450 \xff</p>",
                "text/html; charset=unknown-9",
                "24,450 \u{fffd}",
            ),
        ] {
            assert_eq!(read(body, kind, "").0, says, "{}", kind);
        }
    }
}
