//! The prompt section that says where company figures are looked for
//! first (the web's `services/agent/web_prompt.py`), built from the
//! trader's preferred sources and added only to a run offered the web
//! tools: a surface is never taught a tool it does not have. It carries
//! the order of the sources, what counts as failure and what holds when two
//! of them differ, and leaves the mechanics to the tool descriptions.
//!
//! Desktop: every source the trader prefers comes first, in their order, and
//! the exchanges after them. The web puts the exchanges before all of them but
//! screener.in. Where sources differ the exchange's figure holds on both.

use crate::agent::prompts::PromptSection;

pub const WEB_SECTION_KEY: &str = "web_sources";

/// Straight after USING TOOLS (20), for the reason the external data
/// section gives: the same rule at the end of a long prompt was not
/// followed.
pub const WEB_SECTION_ORDER: i64 = 23;

/// One place a listed company's figures are read.
#[derive(Debug, Clone, Copy)]
struct Source<'a> {
    /// Its domain, as a preferred source names it; empty where it is no
    /// single site.
    site: &'a str,
    /// The page to open, written for the model.
    page: &'a str,
    /// What the page is read for. Neighbours with the same words share one
    /// line of the prompt.
    good_for: &'a str,
}

const fn source(site: &'static str, page: &'static str, good_for: &'static str) -> Source<'static> {
    Source {
        site,
        page,
        good_for,
    }
}

const AGGREGATOR: &str = "if those fail";
const EXCHANGE: &str = "market cap, P/E, results, shareholding";
const PREFERRED: &str = "the operator's own choice";

/// Opened by its symbol alone, and named only while the trader prefers it.
const SCREENER: Source<'static> = source(
    "screener.in",
    "https://www.screener.in/company/<NSE symbol>/consolidated/ (or /company/<NSE symbol>/)",
    "same-day figures",
);

/// Where the figures are read after the trader's own sources, best first
/// (`FUNDAMENTALS_SOURCES`). NSE's site refuses most page reads that do not
/// come from a browser, so BSE's, which answers them, comes first.
const SOURCES: &[Source<'static>] = &[
    source(
        "bseindia.com",
        "BSE's quote page or filings (PDFs)",
        EXCHANGE,
    ),
    source("nseindia.com", "NSE's quote page or filings", EXCHANGE),
    source(
        "",
        "The company's investor pages or annual report",
        "reported results",
    ),
    source("trendlyne.com", "trendlyne.com", AGGREGATOR),
    source("tickertape.in", "tickertape.in", AGGREGATOR),
    source("moneycontrol.com", "moneycontrol.com", AGGREGATOR),
    source(
        "valueresearchonline.com",
        "valueresearchonline.com",
        AGGREGATOR,
    ),
];

const LEAD: &str = "A listed company's fundamentals (market cap, P/E, results, ratios, shareholding, peers): open these pages in order, searching only for one you cannot name:";

const RULES: &str = "Move on when a page cannot be read, lacks the symbol or the figure, shows no date, or a price-based figure is not today's; say in one line which source you used and why. Sources differing (over 2% on market cap, any reported result): say so, use the exchange's. News, blogs, LinkedIn and Wikipedia never give a figure.";

const TOOL_LINES: [&str; 2] = [
    "- Open a page with web_fetch. To find one, call web_search with topic \"fundamentals\"; if a source it found cannot be opened (blocked, not found, an error), call it again with topic \"fundamentals\": that source is dropped and the next one is searched.",
    "- For many companies at once, such as an index's constituents, find one page that lists them and read it in slices, not one page per company.",
];

/// The list for one run: what the trader prefers, then the rest.
fn in_order(preferred: &[String]) -> Vec<Source<'_>> {
    let own = preferred.iter().filter(|site| !site.is_empty());
    let mut rows: Vec<Source<'_>> = own
        .map(|site| {
            let known = SOURCES.iter().find(|s| s.site == site);
            let known = known.filter(|s| s.good_for != AGGREGATOR);
            let screener = Some(&SCREENER).filter(|s| s.site == site);
            known.or(screener).copied().unwrap_or(Source {
                site,
                page: site,
                good_for: PREFERRED,
            })
        })
        .collect();
    let rest = SOURCES
        .iter()
        .filter(|s| !preferred.iter().any(|p| p == s.site));
    rows.extend(rest.copied());
    rows
}

/// The sites to read next once those in `failed` gave nothing
/// (`next_sources`), in the order the prompt teaches.
pub fn next_sources(failed: &[String], preferred: &[String], count: usize) -> Vec<String> {
    in_order(preferred)
        .iter()
        .map(|s| s.site)
        .filter(|site| !site.is_empty() && !failed.iter().any(|f| f == site))
        .take(count)
        .map(str::to_string)
        .collect()
}

/// One numbered line for each run of neighbours read for the same thing.
fn numbered(rows: &[Source<'_>]) -> Vec<String> {
    rows.chunk_by(|a, b| a.good_for == b.good_for)
        .enumerate()
        .map(|(n, group)| {
            let pages: Vec<&str> = group.iter().map(|s| s.page).collect();
            format!("{}. {}: {}", n + 1, pages.join(", "), group[0].good_for)
        })
        .collect()
}

/// The section for one run, or `None` when no source is preferred (the
/// model then searches the open web as it always did).
pub fn section(preferred: &[String]) -> Option<PromptSection> {
    if preferred.iter().all(String::is_empty) {
        return None;
    }
    let mut lines = vec![LEAD.to_string()];
    lines.extend(numbered(&in_order(preferred)));
    lines.push(RULES.into());
    lines.extend(TOOL_LINES.map(String::from));
    Some(PromptSection::new(
        WEB_SECTION_KEY,
        "WHERE TO LOOK FOR COMPANY FIGURES",
        &lines.join("\n"),
        WEB_SECTION_ORDER,
    ))
}
