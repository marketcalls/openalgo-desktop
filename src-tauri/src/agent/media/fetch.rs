//! Fetching one image, video or sound a connector's answer named (the web's
//! `media_store.download`).
//!
//! - **The public internet only.** https on 443, with no login in the
//!   address. Every host is looked up here, on every redirect too, and the
//!   request connects only when every address it has is on the internet, to
//!   those addresses ([`super::super::outbound::place`]).
//! - **Nothing is sent but the request.** No cookie, no credential, none of
//!   the connector's headers, no proxy.
//! - **What is kept is what it says it is.** The declared type has to be one
//!   OpenAlgo shows and of the kind the answer named, and the first bytes
//!   have to agree with it.
//! - **Bounded**: a size for its kind, a time for the whole of it. Nothing is
//!   decoded on the way, and a compressed answer is refused.

use super::file::Part;
use super::found::{is_what_it_says, media_type, Kind, MediaType};
use super::{NotKept, Why};
use crate::agent::outbound::error_kind;
use crate::agent::outbound::place::{pinned, place, resolve, Place};
use crate::agent::providers::egress::Lookup;
use reqwest_agent::header::{self, HeaderMap};
use reqwest_agent::Response;
use std::sync::Arc;
use std::time::Duration;
use url::Url;

const USER_AGENT: &str = "OpenAlgo media fetch";
const MAX_REDIRECTS: usize = 3;
const CONNECT_TIME: Duration = Duration::from_secs(6);
/// The longest silence of the host.
const READ_TIME: Duration = Duration::from_secs(15);
/// What decides a file's type.
const HEAD: usize = 32;

/// Where a fetch may connect. Only a test widens it.
#[derive(Clone)]
pub struct Reach {
    pub lookup: Arc<dyn Lookup>,
    pub scheme: &'static str,
    pub port: u16,
    pub place: Place,
}

impl Reach {
    /// The public internet, over https on its usual port.
    pub fn internet(lookup: Arc<dyn Lookup>) -> Reach {
        Reach {
            lookup,
            scheme: "https",
            port: 443,
            place: Place::Internet,
        }
    }

    /// An address this fetch may go to, before its host is looked up.
    fn checked(&self, url: &Url) -> Result<(), NotKept> {
        let plain = url.username().is_empty() && url.password().is_none();
        let refused = if url.scheme() != self.scheme || url.host().is_none() {
            "an address that is not https"
        } else if !plain {
            "an address that carries a login"
        } else if url.port_or_known_default() != Some(self.port) {
            "an address on another port"
        } else {
            return Ok(());
        };
        Err(NotKept::unreachable(refused))
    }

    async fn ask(&self, url: &Url, kind: Kind) -> Result<Response, NotKept> {
        self.checked(url)?;
        let addresses = resolve(&*self.lookup, url).await;
        let addresses = addresses.ok_or(NotKept::unreachable("a host with no address"))?;
        if !addresses.iter().all(|a| place(a.ip()) == self.place) {
            return Err(NotKept::unreachable("a host that is not on the internet"));
        }
        let client = pinned(url, &addresses)
            .and_then(|rules| {
                let rules = rules.connect_timeout(CONNECT_TIME).read_timeout(READ_TIME);
                // The model client's crate turns gzip on for every client here. It
                // would be decoded, and its header gone before `declared` reads it.
                let rules = rules.no_gzip().no_deflate().no_brotli().no_zstd();
                rules.build().map_err(|e| e.to_string())
            })
            .map_err(|_| NotKept::unreachable("no client"))?;
        client
            .get(url.clone())
            .header(header::USER_AGENT, USER_AGENT)
            .header(header::ACCEPT, format!("{}/*", kind.as_str()))
            .header(header::ACCEPT_ENCODING, "identity")
            .send()
            .await
            .map_err(|e| NotKept::unreachable(error_kind(&e)))
    }

    /// The answer to `address`, after at most [`MAX_REDIRECTS`] redirects,
    /// each checked like the first.
    async fn follow(&self, address: &str, kind: Kind) -> Result<Response, NotKept> {
        let mut at = Url::parse(address).map_err(|_| NotKept::unreachable("not an address"))?;
        for _ in 0..=MAX_REDIRECTS {
            let response = self.ask(&at, kind).await?;
            let moved = matches!(response.status().as_u16(), 301 | 302 | 303 | 307 | 308);
            let to = text(response.headers(), header::LOCATION).filter(|_| moved);
            let Some(to) = to else {
                return Ok(response);
            };
            at = at
                .join(to)
                .map_err(|_| NotKept::unreachable("a redirect to no address"))?;
        }
        Err(NotKept::unreachable("too many redirects"))
    }
}

fn text(headers: &HeaderMap, name: header::HeaderName) -> Option<&str> {
    headers.get(name)?.to_str().ok()
}

/// The type an answer declares, when it may be kept as `expected`'s kind.
fn declared(response: &Response, expected: &MediaType) -> Result<&'static MediaType, NotKept> {
    if response.status().as_u16() != 200 {
        return Err(NotKept::unreachable("the host did not answer with it"));
    }
    let headers = response.headers();
    let declared = text(headers, header::CONTENT_TYPE).and_then(media_type);
    let declared = declared.filter(|d| d.kind == expected.kind);
    let declared = declared.ok_or(NotKept::Not(Why::NotMedia, "another type"))?;
    match text(headers, header::CONTENT_ENCODING) {
        None | Some("") | Some("identity") => Ok(declared),
        Some(_) => Err(NotKept::unreachable("the host sent it compressed")),
    }
}

/// Fetch `address` into `into`, which is removed again unless it is kept.
/// `limit` is the most bytes it may have, and `time` what all of it may take.
pub async fn download(
    reach: &Reach,
    address: &str,
    expected: &MediaType,
    into: &mut Part,
    (limit, time): (u64, Duration),
) -> Result<&'static MediaType, NotKept> {
    let fetched = async {
        let mut response = reach.follow(address, expected.kind).await?;
        let declared = declared(&response, expected)?;
        if response.content_length().is_some_and(|size| size > limit) {
            return Err(NotKept::TooLarge(limit));
        }
        let mut head: Vec<u8> = Vec::with_capacity(HEAD);
        loop {
            let chunk = response.chunk().await;
            let chunk = chunk.map_err(|e| NotKept::unreachable(error_kind(&e)))?;
            let first = head.len() < HEAD;
            if let Some(chunk) = &chunk {
                head.extend(chunk.iter().take(HEAD - head.len()));
            }
            // As soon as it can be told, so nothing else is written first.
            if first && (chunk.is_none() || head.len() == HEAD) && !is_what_it_says(&head, declared)
            {
                return Err(NotKept::Not(Why::NotMedia, "other bytes than it says"));
            }
            let Some(chunk) = chunk else {
                return Ok(declared);
            };
            if into.size() + chunk.len() as u64 > limit {
                return Err(NotKept::TooLarge(limit));
            }
            into.write(&chunk).await?;
        }
    };
    match tokio::time::timeout(time, fetched).await {
        Ok(fetched) => fetched,
        Err(_) => Err(NotKept::unreachable("it took too long")),
    }
}
