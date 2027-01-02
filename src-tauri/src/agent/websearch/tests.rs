//! Tests of web search: the taint boundary, the fetch boundary, the
//! settings and keys, the daily counter under concurrency (D-019), each
//! provider against a local fake (no real provider, no real key), the
//! prompt section, and the three tools end to end.
//!
//! The web's `test/test_agent_webfetch.py` and
//! `test_agent_websearch_settings.py` are ported in `fetch_url`, `keyed`,
//! `serpapi`, `sources`, `fetch`, `preferred` and `prompt`, its `test_agent_page_reader.py`
//! in `page_reader`.

mod chain;
mod config;
mod exa;
mod fetch;
mod fetch_url;
mod history;
mod keyed;
mod page_reader;
mod preferred;
mod prompt;
mod providers;
mod research;
mod serpapi;
mod sources;
mod taint;
mod tool;
mod watched;

use super::page_reader::Reach;
use super::providers::Net;
use crate::agent::outbound::fake::FakeServer;
use crate::security::Unlocked;
use crate::state::testing::TestCtx;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Semaphore;

pub const EXA_SEARCH: &str = "/exa/search";
pub const EXA_CONTENTS: &str = "/exa/contents";
pub const EXA_ANSWER: &str = "/exa/answer";
pub const TAVILY_PATH: &str = "/tavily/search";
pub const PERPLEXITY_PATH: &str = "/perplexity/v1/agent";
pub const DDG_HTML: &str = "/ddg/html/";
pub const DDG_LITE: &str = "/ddg/lite/";
pub const FIRECRAWL_SEARCH: &str = "/firecrawl/v2/search";
pub const FIRECRAWL_SCRAPE: &str = "/firecrawl/v2/scrape";
pub const TINYFISH_SEARCH: &str = "/tinyfish/search";
pub const TINYFISH_FETCH: &str = "/tinyfish/fetch";
pub const SERPAPI_SEARCH: &str = "/serpapi/search.json";

pub fn ctx() -> TestCtx {
    let t = crate::state::testing::build(crate::brokers::BrokerRegistry::new(), chrono::Utc::now());
    t.ctx.security.install(&Unlocked::random().unwrap());
    t
}

/// Every provider on the fake, with a gate of `places`. A page read from this
/// computer is found nowhere: no test leaves it.
pub fn net_on(fake: &FakeServer, places: usize) -> Net {
    Net {
        exa_search: fake.url(EXA_SEARCH),
        exa_contents: fake.url(EXA_CONTENTS),
        exa_answer: fake.url(EXA_ANSWER),
        tavily: fake.url(TAVILY_PATH),
        perplexity: fake.url(PERPLEXITY_PATH),
        duckduckgo_html: fake.url(DDG_HTML),
        duckduckgo_lite: fake.url(DDG_LITE),
        firecrawl_search: fake.url(FIRECRAWL_SEARCH),
        firecrawl_scrape: fake.url(FIRECRAWL_SCRAPE),
        tinyfish_search: fake.url(TINYFISH_SEARCH),
        tinyfish_fetch: fake.url(TINYFISH_FETCH),
        serpapi_search: fake.url(SERPAPI_SEARCH),
        pages: Reach {
            lookup: Arc::new(page_reader::Names::default()),
            ..Reach::internet()
        },
        gate: Arc::new(Semaphore::new(places)),
        gate_wait: Duration::from_millis(100),
    }
}

/// Point this test thread's searches at the fake; undone on drop.
pub struct OnFake;

impl OnFake {
    pub fn new(fake: &FakeServer, places: usize) -> OnFake {
        OnFake::with(net_on(fake, places))
    }

    /// Point at `net`, whose gate the test holds a handle to.
    pub fn with(net: Net) -> OnFake {
        super::providers::set_test_net(Some(net));
        OnFake
    }
}

impl Drop for OnFake {
    fn drop(&mut self) {
        super::providers::set_test_net(None);
    }
}

/// A DuckDuckGo html page with these `(href, title, snippet)` results.
pub fn ddg_html(rows: &[(&str, &str, &str)]) -> String {
    let mut out = String::from("<html><body><div id=\"links\">");
    for (href, title, snippet) in rows {
        out.push_str(&format!(
            "<div class=\"result results_links web-result\"><div class=\"links_main result__body\">\
             <h2 class=\"result__title\"><a rel=\"nofollow\" class=\"result__a\" href=\"{}\">{}</a></h2>\
             <a class=\"result__snippet\" href=\"{}\">{}</a></div></div>",
            href, title, href, snippet
        ));
    }
    out.push_str("</div></body></html>");
    out
}
