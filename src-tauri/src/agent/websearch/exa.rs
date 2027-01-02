//! Exa (the web's `_exa_search`, `_exa_fetch` and `_exa_research`): one key
//! finds pages, reads a whole page and answers a question with its sources,
//! so it serves all three web tools.
//!
//! A search takes the passages of a page that match the query as its
//! extract. Each request goes through `providers::ask_json`, so a failure
//! reads the same as every other provider's and never carries the key.

use super::fetch_url::MAX_URL_CHARS;
use super::keyed::{answered_failure, first_text, objects, page};
use super::providers::{
    ask_json, bounded, cost_usd, Age, Ask, Auth, Citation, Link, Net, Outcome,
    FETCH_PROVIDER_TIMEOUT_MS, FETCH_TIMEOUT, MAX_ANSWER_CHARS, MAX_CITATIONS, MAX_PAGE_CHARS,
    MAX_SNIPPET_CHARS, MAX_TITLE_CHARS, RESEARCH_INSTRUCTIONS, RESEARCH_TIMEOUT, SEARCH_TIMEOUT,
};
use super::EXA;
use crate::agent::{models::truthy, words};
use crate::security::Secret;
use serde_json::{json, Value};
use std::time::{Duration, Instant};

/// Exa's own key header.
const EXA_KEY_HEADER: &str = "x-api-key";

/// A page Exa crawled longer ago than this is read again before it answers
/// (`EXA_MAX_AGE_HOURS`).
const EXA_MAX_AGE_HOURS: u32 = 1;

/// The longest failure tag of Exa's that is quoted.
const MAX_TAG_CHARS: usize = 60;

/// One Exa request (`_exa_json`): its answer, or the outcome that says why
/// there is none. `what` names the call when the gate is full.
async fn ask_exa(
    net: &Net,
    url: &str,
    body: &Value,
    key: &Secret,
    what: &str,
    timeout: Duration,
) -> Result<Value, Box<Outcome>> {
    let Ok(_place) = tokio::time::timeout(net.gate_wait, net.gate.acquire()).await else {
        return Err(Box::new(Outcome::busy(EXA, what)));
    };
    ask_json(Ask {
        provider: EXA,
        url,
        auth: Auth::Header(EXA_KEY_HEADER, key),
        body: Some(body),
        query: &[],
        timeout,
    })
    .await
    .map_err(|message| Box::new(Outcome::failed(EXA, message)))
}

/// A query without its `site:` terms, and the sites they named
/// (`_SITE_TERM`): Exa takes a domain as a parameter and documents no
/// search operators. A query that is nothing but such terms is kept whole.
pub(super) fn without_sites(query: &str) -> (String, Vec<String>) {
    let (mut kept, mut sites) = (Vec::new(), Vec::new());
    for word in words::split(query) {
        let site = word
            .get(..5)
            .filter(|head| head.eq_ignore_ascii_case("site:"))
            .and_then(|_| word.get(5..))
            .filter(|rest| !rest.starts_with([',', ';']) && !rest.is_empty());
        let Some(rest) = site else {
            kept.push(word);
            continue;
        };
        let end = rest.find([',', ';']).unwrap_or(rest.len());
        sites.push(rest[..end].to_string());
        let after = rest[end..].trim_start_matches([',', ';']);
        if !after.is_empty() {
            kept.push(after);
        }
    }
    if sites.is_empty() || kept.is_empty() {
        return (query.trim().to_string(), sites);
    }
    (kept.join(" "), sites)
}

/// What a call cost, in US dollars, when the answer says (`_exa_cost`).
fn cost(payload: &Value) -> Option<f64> {
    cost_usd(payload.pointer("/costDollars/total"))
}

/// The day a result was published, when Exa says (`_exa_published`).
fn published(row: &Value) -> Option<String> {
    let day: String = bounded(row.get("publishedDate"), MAX_TITLE_CHARS)
        .chars()
        .take(10)
        .collect();
    (!day.is_empty()).then_some(day)
}

/// Search Exa (`_exa_search`). A failure is not final: the tool tries the
/// next provider and says so.
pub async fn search(net: &Net, query: &str, max_results: usize, key: &Secret) -> Outcome {
    let started = Instant::now();
    let (text, sites) = without_sites(query);
    let mut body = json!({
        "query": text,
        "type": "auto",
        "numResults": max_results,
        "contents": {"highlights": {"maxCharacters": MAX_SNIPPET_CHARS}},
    });
    if !sites.is_empty() {
        body["includeDomains"] = json!(sites);
    }
    let asked = ask_exa(
        net,
        &net.exa_search,
        &body,
        key,
        "Web search",
        SEARCH_TIMEOUT,
    );
    let payload = match asked.await {
        Ok(p) => p,
        Err(outcome) => return *outcome,
    };
    let results: Vec<Link> = objects(&payload, "results")
        .into_iter()
        .filter_map(link)
        .take(max_results)
        .collect();
    tracing::info!(
        "Exa answered with {} result(s) in {} ms",
        results.len(),
        started.elapsed().as_millis()
    );
    Outcome {
        ok: true,
        provider: EXA,
        results,
        cost_usd: cost(&payload),
        key_used: true,
        ..Default::default()
    }
}

/// A result row as a link, its matching passages the extract. A row without
/// an address is left out.
fn link(row: &Value) -> Option<Link> {
    let url = bounded(row.get("url"), MAX_URL_CHARS);
    if url.is_empty() {
        return None;
    }
    let passages: Vec<&str> = row
        .get("highlights")
        .and_then(Value::as_array)
        .map(|parts| parts.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    let snippet = Value::String(passages.join("\n"));
    Some(Link {
        title: bounded(row.get("title"), MAX_TITLE_CHARS),
        url,
        snippet: bounded(Some(&snippet), MAX_SNIPPET_CHARS),
        published: published(row),
    })
}

/// Read one page as markdown through Exa (`_exa_fetch`), which reports a
/// page it could not read inside a 200 answer.
pub async fn fetch(net: &Net, url: &str, key: &Secret, age: Age) -> Outcome {
    let started = Instant::now();
    let body = json!({
        "urls": [url],
        "text": {"maxCharacters": MAX_PAGE_CHARS},
        "maxAgeHours": match age {
            Age::Usual => EXA_MAX_AGE_HOURS,
            Age::Now => 0,
        },
        "livecrawlTimeout": FETCH_PROVIDER_TIMEOUT_MS,
    });
    let asked = ask_exa(
        net,
        &net.exa_contents,
        &body,
        key,
        "Web fetch",
        FETCH_TIMEOUT,
    );
    let payload = match asked.await {
        Ok(p) => p,
        Err(outcome) => return *outcome,
    };
    let row = objects(&payload, "results").first().copied();
    let field = |name: &str| row.and_then(|r| r.get(name));
    let text = field("text").and_then(Value::as_str).unwrap_or_default();
    tracing::info!(
        "Exa fetched {} character(s) in {} ms",
        text.chars().count(),
        started.elapsed().as_millis()
    );
    if text.trim().is_empty() {
        return answered_failure(EXA, unread(&payload));
    }
    page(
        EXA,
        text.to_string(),
        first_text(field("title")),
        first_text(field("url")),
    )
}

/// Why Exa has no text for a page, from the `statuses` of its answer
/// (`_exa_unread`). Its tag is quoted only when it is one of Exa's own
/// capital-letter codes, so no sentence of a page's reaches the model here.
fn unread(payload: &Value) -> String {
    let error = objects(payload, "statuses")
        .first()
        .and_then(|s| s.get("error"));
    let status = error
        .and_then(|e| e.get("httpStatusCode"))
        .and_then(Value::as_i64)
        .filter(|s| *s >= 400);
    if let Some(status) = status {
        return format!(
            "The page answered with HTTP {}, so there was nothing to read.",
            status
        );
    }
    let tag = error
        .and_then(|e| e.get("tag"))
        .and_then(Value::as_str)
        .filter(|t| (1..=MAX_TAG_CHARS).contains(&t.len()))
        .filter(|t| t.bytes().all(|b| b.is_ascii_uppercase() || b == b'_'));
    match tag {
        Some(tag) => format!("Exa could not read the page ({}).", tag),
        None => "Exa returned the page with no readable text.".into(),
    }
}

/// Ask Exa a question (`_exa_research`): its answer and the sources behind
/// it. A source's id is the number the answer writes in square brackets, so
/// one that is left out keeps its number unused.
pub async fn research(net: &Net, question: &str, key: &Secret) -> Outcome {
    let started = Instant::now();
    let body = json!({"query": question, "systemPrompt": RESEARCH_INSTRUCTIONS});
    let asked = ask_exa(
        net,
        &net.exa_answer,
        &body,
        key,
        "Web research",
        RESEARCH_TIMEOUT,
    );
    let payload = match asked.await {
        Ok(p) => p,
        Err(outcome) => return *outcome,
    };
    let citations: Vec<Citation> = objects(&payload, "citations")
        .into_iter()
        .zip(1..)
        .filter(|(row, _)| row.get("url").is_some_and(truthy))
        .map(|(row, number)| Citation {
            id: format!("{}", number),
            url: bounded(row.get("url"), MAX_URL_CHARS),
            title: bounded(row.get("title"), MAX_TITLE_CHARS),
            published: published(row),
        })
        .take(MAX_CITATIONS)
        .collect();
    tracing::info!(
        "Exa answered with {} citation(s) in {} ms",
        citations.len(),
        started.elapsed().as_millis()
    );
    let answer = payload.get("answer").filter(|a| a.is_string());
    let answer = bounded(answer, MAX_ANSWER_CHARS);
    if answer.is_empty() {
        return Outcome {
            cost_usd: cost(&payload),
            ..answered_failure(EXA, "Exa returned no answer.")
        };
    }
    Outcome {
        ok: true,
        provider: EXA,
        answer,
        citations,
        cost_usd: cost(&payload),
        key_used: true,
        ..Default::default()
    }
}
