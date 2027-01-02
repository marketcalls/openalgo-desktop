//! SerpApi (the web's `_serpapi_search`, openalgo#3029): links from Google's
//! search results, for `web_search` only.
//!
//! SerpApi takes its key in the address and nowhere else, so an address that
//! went to it is a secret itself. No redirect is followed, a failure is told
//! by its kind or its status (`providers::ask_json`), and what SerpApi wrote
//! about an error is never quoted, because it can repeat the address. Where
//! such an address turns up all the same, `agent::redact` masks the key.

use super::fetch_url::MAX_URL_CHARS;
use super::providers::{
    ask_json, bounded, Ask, Auth, Link, Net, Outcome, MAX_SNIPPET_CHARS, MAX_TITLE_CHARS,
    SEARCH_TIMEOUT,
};
use super::SERPAPI;
use crate::agent::models::truthy;
use crate::security::Secret;
use serde_json::Value;
use std::time::Instant;

/// Google's results without its ads and boxes: links and snippets.
const ENGINE: &str = "google_light";

/// The name SerpApi takes its key under.
const KEY_PARAMETER: &str = "api_key";

/// What `organic_results_state` says of a search that matched nothing, which
/// SerpApi answers with an `error` too.
const MATCHED_NOTHING: &str = "Fully empty";

/// Search Google through SerpApi: up to `max_results` links. A failure is not
/// final: the tool tries the next provider and says so.
pub async fn search(net: &Net, query: &str, max_results: usize, key: &Secret) -> Outcome {
    let Ok(_place) = tokio::time::timeout(net.gate_wait, net.gate.acquire()).await else {
        return Outcome::busy(SERPAPI, "Web search");
    };
    let started = Instant::now();
    let payload = match ask_json(Ask {
        provider: SERPAPI,
        url: &net.serpapi_search,
        auth: Auth::Query(KEY_PARAMETER, key),
        body: None,
        query: &[("engine", ENGINE), ("q", query)],
        timeout: SEARCH_TIMEOUT,
    })
    .await
    {
        Ok(p) => p,
        Err(message) => return Outcome::failed(SERPAPI, message),
    };
    if !payload.is_object() {
        return Outcome::failed(SERPAPI, "SerpApi returned an invalid response.");
    }
    let results = if !payload.get("error").is_some_and(truthy) {
        links(&payload, max_results)
    } else if matched_nothing(&payload) {
        Vec::new()
    } else {
        tracing::warn!("SerpApi returned an error with HTTP 200");
        return Outcome::failed(SERPAPI, "SerpApi could not complete the search.");
    };
    tracing::info!(
        "SerpApi answered with {} result(s) in {} ms",
        results.len(),
        started.elapsed().as_millis()
    );
    Outcome {
        ok: true,
        provider: SERPAPI,
        results,
        key_used: true,
        ..Default::default()
    }
}

fn matched_nothing(payload: &Value) -> bool {
    payload
        .pointer("/search_information/organic_results_state")
        .and_then(Value::as_str)
        == Some(MATCHED_NOTHING)
}

/// The first `max_results` rows that have a link; one without is no result
/// and takes no place.
fn links(payload: &Value, max_results: usize) -> Vec<Link> {
    super::keyed::objects(payload, "organic_results")
        .into_iter()
        .filter_map(|row| {
            let url = bounded(row.get("link"), MAX_URL_CHARS);
            let published = bounded(row.get("date"), MAX_TITLE_CHARS);
            (!url.is_empty()).then(|| Link {
                title: bounded(row.get("title"), MAX_TITLE_CHARS),
                url,
                snippet: bounded(row.get("snippet"), MAX_SNIPPET_CHARS),
                published: Some(published).filter(|day| !day.is_empty()),
            })
        })
        .take(max_results)
        .collect()
}
