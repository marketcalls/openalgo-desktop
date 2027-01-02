//! Tavily and Perplexity (the web's `_tavily_search`,
//! `_perplexity_research` and `_parse_perplexity_output`), what every
//! provider call produces, the request every keyed provider goes through
//! (`_provider_json`), and the gate that keeps too many searches from
//! running at once.
//!
//! The web sends these requests on its hub and answers "the web server was
//! too busy" when the hub cannot take one. The desktop's counterpart is a
//! gate of eight searches at a time: a search that waits ten seconds for a
//! place is answered with the same `platform_busy` sentence, the provider
//! never asked, and no other provider tried in its stead.
//!
//! A failure is a sentence for the model, logged by status or kind, never
//! by its text (a transport error can quote the URL, and the URL the
//! query). The web's sentences put a Python error class in brackets; the
//! desktop has none, so that part is left out.
//!
//! Every request goes out on the Agent's own client
//! (`agent::outbound`): no redirect is followed, a name that resolves only
//! to the link-local block is refused, no cookie is kept or sent, and the
//! only credential is the provider's own key. Desktop: an answer is read
//! up to [`MAX_ANSWER_BYTES`] and refused beyond it, so no provider can
//! make the app hold an unbounded body (the web reads it whole).

use super::page_reader::Reach;
use super::{label, PERPLEXITY, TAVILY};
use crate::security::Secret;
use serde_json::{json, Value};
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};
use tokio::sync::Semaphore;

pub const EXA_SEARCH_URL: &str = "https://api.exa.ai/search";
pub const EXA_CONTENTS_URL: &str = "https://api.exa.ai/contents";
pub const EXA_ANSWER_URL: &str = "https://api.exa.ai/answer";
pub const TAVILY_URL: &str = "https://api.tavily.com/search";
pub const PERPLEXITY_URL: &str = "https://api.perplexity.ai/v1/agent";
pub const DUCKDUCKGO_HTML_URL: &str = "https://html.duckduckgo.com/html/";
pub const DUCKDUCKGO_LITE_URL: &str = "https://lite.duckduckgo.com/lite/";
pub const FIRECRAWL_SEARCH_URL: &str = "https://api.firecrawl.dev/v2/search";
pub const FIRECRAWL_SCRAPE_URL: &str = "https://api.firecrawl.dev/v2/scrape";
pub const TINYFISH_SEARCH_URL: &str = "https://api.search.tinyfish.ai";
pub const TINYFISH_FETCH_URL: &str = "https://api.fetch.tinyfish.ai";
pub const SERPAPI_SEARCH_URL: &str = "https://serpapi.com/search.json";

/// The most of one provider answer read: a page's text is kept to 400,000
/// characters, and this leaves room for its JSON and metadata.
pub const MAX_ANSWER_BYTES: usize = 5 * 1024 * 1024;

/// The web's `SEARCH_TIMEOUT_SECONDS`, for every keyed link search.
pub const SEARCH_TIMEOUT: Duration = Duration::from_secs(20);
/// The web's `RESEARCH_TIMEOUT_SECONDS`.
pub const RESEARCH_TIMEOUT: Duration = Duration::from_secs(60);
/// The web's `DUCKDUCKGO_TIMEOUT_SECONDS`, per page.
pub const DUCKDUCKGO_TIMEOUT: Duration = Duration::from_secs(10);
/// The web's `FETCH_TIMEOUT_SECONDS`: a page fetch renders JavaScript and
/// can queue behind the provider's own crawlers.
pub const FETCH_TIMEOUT: Duration = Duration::from_secs(60);
/// What the provider is told to give up after (`FETCH_PROVIDER_TIMEOUT_MS`),
/// below the request's own timeout so its own error arrives first.
pub const FETCH_PROVIDER_TIMEOUT_MS: u64 = 45_000;

pub const MAX_SNIPPET_CHARS: usize = 400;
pub const MAX_TITLE_CHARS: usize = 200;
pub const MAX_ANSWER_CHARS: usize = 8000;
pub const MAX_CITATIONS: usize = 20;
/// The most of one page's text asked for and kept (`MAX_PAGE_CHARS`).
pub const MAX_PAGE_CHARS: usize = 400_000;

/// Sent with every research question (`RESEARCH_INSTRUCTIONS`): the app's own
/// words, so nothing in the conversation can rewrite what is asked for.
pub const RESEARCH_INSTRUCTIONS: &str = "Answer the question from current web sources. Be concise and factual, lead with the answer, and cite the sources you used. The reader is a trader on an Indian markets platform, so prefer recent primary sources and state the date of anything time sensitive. Say plainly when the sources disagree or when you could not find an answer.";
pub const PERPLEXITY_MAX_OUTPUT_TOKENS: u32 = 1500;
pub const PERPLEXITY_SEARCH_CONTEXT_SIZE: &str = "medium";
pub const PERPLEXITY_MAX_SEARCH_RESULTS: u32 = 10;

/// How many searches may run at once, and how long one waits for a place
/// (the web's `HUB_WAIT_MARGIN_SECONDS`).
pub const MAX_IN_FLIGHT: usize = 8;
pub const GATE_WAIT: Duration = Duration::from_secs(10);

/// The sentence for a search the gate could not take (the web's
/// `PLATFORM_BUSY_MESSAGE`; `what` is `Web search`, `Web research` or
/// `Web fetch`).
pub fn busy_message(what: &str) -> String {
    format!(
        "{} could not run because the web server was too busy to take it. Try the search again in a moment.",
        what
    )
}

/// How old the copy of a page may be that a provider answers with. Each keeps
/// copies, Firecrawl for two days unless it is told otherwise.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Age {
    /// As `web_fetch` asks, the same as the web.
    Usual,
    /// The page as it is now: an older copy would hide what changed on it.
    Now,
}

/// Where the providers are, and the gate (a test's are its own).
#[derive(Clone)]
pub struct Net {
    pub exa_search: String,
    pub exa_contents: String,
    pub exa_answer: String,
    pub tavily: String,
    pub perplexity: String,
    pub duckduckgo_html: String,
    pub duckduckgo_lite: String,
    pub firecrawl_search: String,
    pub firecrawl_scrape: String,
    pub tinyfish_search: String,
    pub tinyfish_fetch: String,
    pub serpapi_search: String,
    /// Where a page read from this computer may be.
    pub pages: Reach,
    pub gate: Arc<Semaphore>,
    pub gate_wait: Duration,
}

static DEFAULT_NET: LazyLock<Net> = LazyLock::new(|| Net {
    exa_search: EXA_SEARCH_URL.into(),
    exa_contents: EXA_CONTENTS_URL.into(),
    exa_answer: EXA_ANSWER_URL.into(),
    tavily: TAVILY_URL.into(),
    perplexity: PERPLEXITY_URL.into(),
    duckduckgo_html: DUCKDUCKGO_HTML_URL.into(),
    duckduckgo_lite: DUCKDUCKGO_LITE_URL.into(),
    firecrawl_search: FIRECRAWL_SEARCH_URL.into(),
    firecrawl_scrape: FIRECRAWL_SCRAPE_URL.into(),
    tinyfish_search: TINYFISH_SEARCH_URL.into(),
    tinyfish_fetch: TINYFISH_FETCH_URL.into(),
    serpapi_search: SERPAPI_SEARCH_URL.into(),
    pages: Reach::internet(),
    gate: Arc::new(Semaphore::new(MAX_IN_FLIGHT)),
    gate_wait: GATE_WAIT,
});

#[cfg(test)]
thread_local! {
    static TEST_NET: std::cell::RefCell<Option<Net>> = const { std::cell::RefCell::new(None) };
}

/// Point this test thread's searches at local servers.
#[cfg(test)]
pub fn set_test_net(net: Option<Net>) {
    TEST_NET.with(|n| *n.borrow_mut() = net);
}

/// Where searches go now.
pub fn net() -> Net {
    #[cfg(test)]
    if let Some(n) = TEST_NET.with(|n| n.borrow().clone()) {
        return n;
    }
    DEFAULT_NET.clone()
}

/// One link result, in the web's key order (`{title, url, snippet}`, and
/// `published` when the provider says).
#[derive(Debug, Clone, PartialEq, Default, serde::Serialize)]
pub struct Link {
    pub title: String,
    pub url: String,
    pub snippet: String,
    /// The day the page was published (Exa).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub published: Option<String>,
}

/// One source behind a research answer, in the web's key order
/// (`{id, url, title}`, and `published` when the provider says).
#[derive(Debug, Clone, PartialEq, Default, serde::Serialize)]
pub struct Citation {
    pub id: String,
    pub url: String,
    pub title: String,
    /// The day the page was published (Exa).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub published: Option<String>,
}

/// What kind of failure it was, for a caller that says it in words of its
/// own: [`Outcome::error`] is for a model, and may hold what a provider wrote.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Failure {
    /// The provider was not reached, had an outage, or was not asked because
    /// too many searches ran.
    NoAnswer,
    /// It refused the request, or its key.
    Refused,
    /// Its account is out of credits, or asked too often.
    UsedUp,
    TooLarge,
    /// The page led to an address that is not read: a private or local one.
    Elsewhere,
    /// It answered with nothing that can be read.
    #[default]
    NotReadable,
}

/// A failure with its sentence for the model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failed {
    pub kind: Failure,
    pub said: String,
}

impl From<String> for Failed {
    fn from(said: String) -> Failed {
        Failed {
            kind: Failure::default(),
            said,
        }
    }
}

impl From<&str> for Failed {
    fn from(said: &str) -> Failed {
        said.to_string().into()
    }
}

/// What one provider call produced (the web's `ProviderOutcome`).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Outcome {
    pub ok: bool,
    pub provider: &'static str,
    /// Links: `{title, url, snippet}`.
    pub results: Vec<Link>,
    pub answer: String,
    /// The sources behind an answer.
    pub citations: Vec<Citation>,
    pub cost_usd: Option<f64>,
    pub error: String,
    /// What kind of failure `error` tells of.
    pub failure: Failure,
    /// The gate could not take it: the provider was never asked.
    pub busy: bool,
    /// The provider answered, so its key was used.
    pub key_used: bool,
    /// A fetched page's readable text (`web_fetch` only).
    pub text: String,
    /// A fetched page's title.
    pub title: String,
    /// Where a fetch ended up after redirects, when the provider says.
    pub final_url: String,
}

impl Outcome {
    pub fn failed(provider: &'static str, error: impl Into<Failed>) -> Outcome {
        let Failed { kind, said } = error.into();
        Outcome {
            provider,
            error: said,
            failure: kind,
            ..Default::default()
        }
    }

    pub fn busy(provider: &'static str, what: &str) -> Outcome {
        tracing::warn!(
            "{} request could not be sent: too many searches at once",
            provider
        );
        Outcome {
            busy: true,
            failure: Failure::NoAnswer,
            ..Outcome::failed(provider, busy_message(what))
        }
    }
}

/// A provider field as one bounded string: trimmed, and cut with `...`
/// (the web's `_text`).
pub fn bounded(value: Option<&Value>, limit: usize) -> String {
    let text = match value {
        None | Some(Value::Null) => return String::new(),
        Some(Value::String(s)) => s.trim().to_string(),
        Some(other) => crate::agent::settings::pyrepr::py_str(other)
            .trim()
            .to_string(),
    };
    if text.chars().count() <= limit {
        return text;
    }
    let head: String = text.chars().take(limit - 3).collect();
    format!("{}...", head.trim_end())
}

/// What a provider says a call cost: a finite number, or a text that is one
/// (`_float_or_none`).
pub fn cost_usd(value: Option<&Value>) -> Option<f64> {
    value
        .and_then(|v| {
            v.as_f64()
                .or_else(|| v.as_str().and_then(|s| s.trim().parse().ok()))
        })
        .filter(|cost: &f64| cost.is_finite())
}

/// A provider's HTTP status as a sentence naming the next step
/// (`_status_message`).
pub fn status_message(provider: &str, status: u16) -> String {
    let label = label(provider);
    match status {
        401 | 403 => format!(
            "{} rejected the stored key (HTTP {}). Check the {} key in the agent settings; it is wrong, expired or revoked.",
            label, status, label
        ),
        402 => format!(
            "{} did not answer because the account is out of credits (HTTP {}). Add credits or raise the key's budget at {}.",
            label, status, label
        ),
        429 => format!(
            "{} rate limited this request (HTTP {}). Wait before trying again.",
            label, status
        ),
        s if s >= 500 => format!("{} is having an outage (HTTP {}).", label, s),
        s => format!("{} rejected the request (HTTP {}).", label, s),
    }
}

pub(super) fn status_failure(status: u16) -> Failure {
    match status {
        402 | 429 => Failure::UsedUp,
        status if status >= 500 => Failure::NoAnswer,
        _ => Failure::Refused,
    }
}

/// How a keyed provider is handed its key.
pub enum Auth<'a> {
    /// `Authorization: Bearer <key>` (Tavily, Perplexity, Firecrawl).
    Bearer(&'a Secret),
    /// The key in a header of the provider's own (Exa and TinyFish).
    Header(&'static str, &'a Secret),
    /// The key in the address, under a name of the provider's own (SerpApi,
    /// which takes it nowhere else).
    Query(&'static str, &'a Secret),
}

/// One request to a keyed provider.
pub struct Ask<'a> {
    pub provider: &'static str,
    pub url: &'a str,
    pub auth: Auth<'a>,
    /// A POST's JSON body; `None` sends a GET.
    pub body: Option<&'a Value>,
    /// A GET's query string.
    pub query: &'a [(&'a str, &'a str)],
    pub timeout: Duration,
}

/// The JSON a provider answered with, or the sentence that says why there
/// is none (`_provider_json`): it could not be reached, it answered a status
/// other than 200, its body is not JSON, or (desktop) its body is larger
/// than [`MAX_ANSWER_BYTES`]. Logged by kind and status only: the key is in
/// the request and a transport error can quote it. The caller makes the
/// sentence its provider's failed outcome.
pub async fn ask_json(ask: Ask<'_>) -> Result<Value, Failed> {
    let label = label(ask.provider);
    let not_reached = || Failed {
        kind: Failure::NoAnswer,
        said: format!("{} could not be reached.", label),
    };
    let client = crate::agent::outbound::client().map_err(|e| {
        tracing::error!("Web search could not build its HTTP client: {}", e);
        not_reached()
    })?;
    let mut url = ::url::Url::parse(ask.url).map_err(|_| {
        tracing::error!("{} has no usable address", label);
        not_reached()
    })?;
    if !ask.query.is_empty() {
        url.query_pairs_mut().extend_pairs(ask.query.iter());
    }
    if let Auth::Query(name, key) = ask.auth {
        url.query_pairs_mut().append_pair(name, key.expose());
    }
    let mut request = match ask.body {
        Some(body) => client.post(url.as_str()).json(body),
        None => client.get(url.as_str()),
    };
    request = match ask.auth {
        Auth::Bearer(key) => request.bearer_auth(key.expose()),
        Auth::Header(name, key) => request.header(name, key.expose()),
        Auth::Query(..) => request,
    };
    let mut response = request.timeout(ask.timeout).send().await.map_err(|e| {
        tracing::error!(
            "{} request failed: {}",
            label,
            crate::agent::outbound::error_kind(&e)
        );
        not_reached()
    })?;
    let status = response.status().as_u16();
    if status != 200 {
        tracing::warn!("{} returned HTTP {}", label, status);
        return Err(Failed {
            kind: status_failure(status),
            said: status_message(ask.provider, status),
        });
    }
    let mut body: Vec<u8> = Vec::new();
    loop {
        match response.chunk().await {
            Ok(Some(chunk)) if body.len() + chunk.len() > MAX_ANSWER_BYTES => {
                tracing::warn!("{} returned more than {} bytes", label, MAX_ANSWER_BYTES);
                return Err(Failed {
                    kind: Failure::TooLarge,
                    said: format!("{} returned an answer too large to read.", label),
                });
            }
            Ok(Some(chunk)) => body.extend_from_slice(&chunk),
            Ok(None) => break,
            Err(e) => {
                tracing::error!(
                    "{} answer could not be read: {}",
                    label,
                    crate::agent::outbound::error_kind(&e)
                );
                return Err(not_reached());
            }
        }
    }
    serde_json::from_slice(&body).map_err(|_| {
        tracing::warn!("{} returned a body that is not JSON", label);
        format!("{} returned a body that is not JSON.", label).into()
    })
}

/// Words that make a query a market question (`_FINANCE_WORDS`).
const FINANCE_WORDS: &[&str] = &[
    "bank",
    "banknifty",
    "bond",
    "bse",
    "bull",
    "bear",
    "buyback",
    "capital",
    "commodity",
    "crude",
    "currency",
    "dividend",
    "earnings",
    "equity",
    "etf",
    "fii",
    "finance",
    "financial",
    "finnifty",
    "fno",
    "forex",
    "fund",
    "futures",
    "gdp",
    "gold",
    "guidance",
    "index",
    "inflation",
    "investor",
    "ipo",
    "market",
    "mcx",
    "merger",
    "nifty",
    "nse",
    "option",
    "options",
    "profit",
    "quarter",
    "quarterly",
    "rbi",
    "repo",
    "results",
    "revenue",
    "rupee",
    "sebi",
    "sensex",
    "share",
    "shares",
    "stock",
    "stocks",
    "trade",
    "trading",
    "valuation",
    "yield",
];

/// Tavily's topic for a query: `finance` for a market question.
pub fn tavily_topic(query: &str) -> &'static str {
    let finance = crate::agent::words::split(query)
        .map(|t| crate::agent::words::strip_edges(t).to_lowercase())
        .any(|w| FINANCE_WORDS.contains(&w.as_str()));
    if finance {
        "finance"
    } else {
        "general"
    }
}

/// Search Tavily (`_tavily_search`). A failure is not final: the caller
/// falls back to DuckDuckGo and says so.
pub async fn tavily(net: &Net, query: &str, max_results: usize, key: &Secret) -> Outcome {
    let Ok(_place) = tokio::time::timeout(net.gate_wait, net.gate.acquire()).await else {
        return Outcome::busy(TAVILY, "Web search");
    };
    let topic = tavily_topic(query);
    let body = json!({
        "query": query,
        "max_results": max_results,
        "search_depth": if topic == "finance" { "advanced" } else { "basic" },
        "topic": topic,
    });
    let started = Instant::now();
    let payload = match ask_json(Ask {
        provider: TAVILY,
        url: &net.tavily,
        auth: Auth::Bearer(key),
        body: Some(&body),
        query: &[],
        timeout: SEARCH_TIMEOUT,
    })
    .await
    {
        Ok(p) => p,
        Err(message) => return Outcome::failed(TAVILY, message),
    };
    let results: Vec<Link> = payload
        .get("results")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .take(max_results)
        .filter_map(|row| {
            let url = bounded(row.get("url"), MAX_SNIPPET_CHARS);
            (row.is_object() && !url.is_empty()).then(|| Link {
                title: bounded(row.get("title"), MAX_TITLE_CHARS),
                url,
                snippet: bounded(row.get("content"), MAX_SNIPPET_CHARS),
                published: None,
            })
        })
        .collect();
    tracing::info!(
        "Tavily answered with {} result(s) on topic={} in {} ms",
        results.len(),
        topic,
        started.elapsed().as_millis()
    );
    Outcome {
        ok: true,
        provider: TAVILY,
        results,
        key_used: true,
        ..Default::default()
    }
}

/// Ask Perplexity (`_perplexity_research`): its answer, its citations and
/// what it says the call cost.
pub async fn perplexity(net: &Net, question: &str, model: &str, key: &Secret) -> Outcome {
    let Ok(_place) = tokio::time::timeout(net.gate_wait, net.gate.acquire()).await else {
        return Outcome::busy(PERPLEXITY, "Web research");
    };
    let body = json!({
        "model": model,
        "input": question,
        "tools": [{
            "type": "web_search",
            "search_context_size": PERPLEXITY_SEARCH_CONTEXT_SIZE,
            "max_results": PERPLEXITY_MAX_SEARCH_RESULTS,
        }],
        "instructions": RESEARCH_INSTRUCTIONS,
        "max_output_tokens": PERPLEXITY_MAX_OUTPUT_TOKENS,
    });
    let started = Instant::now();
    let payload = match ask_json(Ask {
        provider: PERPLEXITY,
        url: &net.perplexity,
        auth: Auth::Bearer(key),
        body: Some(&body),
        query: &[],
        timeout: RESEARCH_TIMEOUT,
    })
    .await
    {
        Ok(p) => p,
        Err(message) => return Outcome::failed(PERPLEXITY, message),
    };
    let (answer, citations) = parse_perplexity(&payload);
    let cost = cost_usd(payload.pointer("/usage/cost/total_cost"));
    tracing::info!(
        "Perplexity answered with {} citation(s) in {} ms",
        citations.len(),
        started.elapsed().as_millis()
    );
    if answer.is_empty() && citations.is_empty() {
        return Outcome {
            cost_usd: cost,
            key_used: true,
            ..Outcome::failed(
                PERPLEXITY,
                "Perplexity returned no answer and no citations.",
            )
        };
    }
    Outcome {
        ok: true,
        provider: PERPLEXITY,
        answer,
        citations,
        cost_usd: cost,
        key_used: true,
        ..Default::default()
    }
}

/// The answer and the citations of a Perplexity response
/// (`_parse_perplexity_output`): `search_results` items give the sources
/// (first per URL, at most 20), `message` items the prose.
pub fn parse_perplexity(payload: &Value) -> (String, Vec<Citation>) {
    let mut parts: Vec<String> = Vec::new();
    let mut citations: Vec<Citation> = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    let items = payload
        .get("output")
        .and_then(Value::as_array)
        .into_iter()
        .flatten();
    for item in items.filter(|i| i.is_object()) {
        let kind = item
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim()
            .to_lowercase();
        if kind == "search_results" {
            for source in item
                .get("results")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                let url = bounded(source.get("url"), MAX_SNIPPET_CHARS);
                if !source.is_object()
                    || url.is_empty()
                    || seen.contains(&url)
                    || citations.len() >= MAX_CITATIONS
                {
                    continue;
                }
                seen.push(url.clone());
                citations.push(Citation {
                    id: bounded(source.get("id"), MAX_TITLE_CHARS),
                    url,
                    title: bounded(source.get("title"), MAX_TITLE_CHARS),
                    published: None,
                });
            }
        } else if kind == "message" {
            for block in item
                .get("content")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                let output = block
                    .get("type")
                    .and_then(Value::as_str)
                    .is_some_and(|t| t.trim().eq_ignore_ascii_case("output_text"));
                if let Some(text) = block.get("text").and_then(Value::as_str).filter(|_| output) {
                    if !text.trim().is_empty() {
                        parts.push(text.trim().to_string());
                    }
                }
            }
        }
    }
    let joined = Value::String(parts.join("\n\n"));
    (bounded(Some(&joined), MAX_ANSWER_CHARS), citations)
}
