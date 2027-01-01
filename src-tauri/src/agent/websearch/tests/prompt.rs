//! The "where to look for company figures" section against the web's own
//! rendering (`tests/fixtures/agent/web_sources.json`, recorded by
//! `scripts/agent/capture_web_sources.py`), and the web's
//! `test_agent_webfetch.py` prompt cases. The pages, the rules and what is
//! said of the tools are the web's; the trader's own sources stand first.

use crate::agent::websearch::prompt::{next_sources, section};
use serde_json::Value;

const FIXTURE: &str = include_str!("../../../../tests/fixtures/agent/web_sources.json");

fn sources(case: &Value) -> Vec<String> {
    case["sources"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s.as_str().unwrap().to_string())
        .collect()
}

fn preferred(sites: &[&str]) -> Vec<String> {
    sites.iter().map(|s| s.to_string()).collect()
}

/// The pages a section names, in their order, without the words on what each
/// is read for.
fn pages(body: &str) -> Vec<&str> {
    let numbered = body.lines().filter(|l| l.starts_with(char::is_numeric));
    numbered
        .flat_map(|line| {
            let pages = line
                .split_once(". ")
                .unwrap()
                .1
                .rsplit_once(": ")
                .unwrap()
                .0;
            pages.split(", ")
        })
        .collect()
}

/// Every recorded case: all but the order of the pages is the web's, letter
/// for letter, and no page of it is missing.
#[test]
fn the_section_says_what_the_webs_says() {
    let fixture: Value = serde_json::from_str(FIXTURE).unwrap();
    let cases = fixture["cases"].as_object().unwrap();
    assert_eq!(cases.len(), 4);
    for (name, case) in cases {
        let ours = section(&sources(case));
        match &case["section"] {
            Value::Null => assert!(ours.is_none(), "{}", name),
            web => {
                let ours = ours.unwrap_or_else(|| panic!("{}: no section", name));
                assert_eq!(ours.key, web["key"].as_str().unwrap(), "{}", name);
                assert_eq!(ours.title, web["title"].as_str().unwrap(), "{}", name);
                let web_body = web["body"].as_str().unwrap();
                let rules = |body: &str| -> Vec<String> {
                    let lines = body.lines().filter(|l| !l.starts_with(char::is_numeric));
                    lines.map(str::to_string).collect()
                };
                assert_eq!(rules(&ours.body), rules(web_body), "{}", name);
                let sorted = |body: &str| {
                    let mut all: Vec<String> = pages(body).iter().map(|s| s.to_string()).collect();
                    all.sort();
                    all
                };
                assert_eq!(sorted(&ours.body), sorted(web_body), "{}", name);
                assert_eq!(ours.order, web["order"].as_i64().unwrap(), "{}", name);
                assert_eq!(ours.pinned, web["pinned"].as_bool().unwrap(), "{}", name);
            }
        }
    }
}

/// Web `test_the_prompt_names_the_sources_in_order_and_the_failure_rule`.
#[test]
fn the_prompt_names_the_sources_in_order_and_the_failure_rule() {
    let s = section(&["screener.in".into(), "scanx.trade".into()]).unwrap();
    assert!(s.body.find("screener.in") < s.body.find("scanx.trade"));
    assert!(s.body.contains("that source is dropped") && s.body.contains("next one is searched"));
    assert!(s
        .body
        .contains("https://www.screener.in/company/<NSE symbol>/consolidated/"));
}

/// Web `test_the_exchanges_come_before_the_aggregators_and_the_operator_s_sites_lead_them`,
/// with the trader's own sources before the exchanges, in their order.
#[test]
fn the_traders_sources_come_first_and_the_exchanges_before_the_rest() {
    let s = section(&preferred(&["tickertape.in", "screener.in", "scanx.trade"])).unwrap();
    assert_eq!(
        pages(&s.body),
        [
            "tickertape.in",
            "https://www.screener.in/company/<NSE symbol>/consolidated/ (or /company/<NSE symbol>/)",
            "scanx.trade",
            "BSE's quote page or filings (PDFs)",
            "NSE's quote page or filings",
            "The company's investor pages or annual report",
            "trendlyne.com",
            "moneycontrol.com",
            "valueresearchonline.com",
        ]
    );
    for says in [
        "Sources differing (over 2% on market cap, any reported result): say so, use the exchange's.",
        "News, blogs, LinkedIn and Wikipedia never give a figure",
    ] {
        assert!(s.body.contains(says), "{}", says);
    }
}

/// An exchange the trader prefers stands where they put it, and once.
#[test]
fn a_preferred_exchange_is_named_once_and_by_its_page() {
    let s = section(&preferred(&["nseindia.com"])).unwrap();
    assert_eq!(
        pages(&s.body)[..2],
        [
            "NSE's quote page or filings",
            "BSE's quote page or filings (PDFs)"
        ]
    );
    assert_eq!(s.body.matches("NSE's quote page").count(), 1);
}

/// The web's `next_sources`: what is read next is what the prompt says.
#[test]
fn what_is_read_next_is_the_next_one_of_the_list() {
    let own = preferred(&["screener.in", "scanx.trade"]);
    let next = |failed: &[&str]| next_sources(&preferred(failed), &own, 2);
    assert_eq!(next(&["screener.in"]), ["scanx.trade", "bseindia.com"]);
    assert_eq!(
        next(&["screener.in", "scanx.trade", "bseindia.com"]),
        ["nseindia.com", "trendlyne.com"]
    );
}

/// Web `test_the_direct_page_advice_is_only_given_when_screener_is_preferred`.
#[test]
fn the_direct_page_advice_is_only_given_when_screener_is_preferred() {
    let s = section(&["scanx.trade".into()]).unwrap();
    assert!(!s.body.contains("screener.in/company"));
}

/// Web `test_no_preferred_source_means_no_prompt_section`.
#[test]
fn no_preferred_source_means_no_prompt_section() {
    assert!(section(&[]).is_none());
}
