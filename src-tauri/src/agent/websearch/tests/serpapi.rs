//! SerpApi against a local fake (the web's `test_agent_webfetch.py`,
//! `test_serpapi_*`, openalgo#3029): what is sent, how the answer is read,
//! and that the key, which stands in the address, is nowhere else.

use super::fetch::{kit, usage, OPERATOR, SCREENER};
use super::tool::{configure, ddg, read};
use super::*;
use crate::agent::outbound::fake::Answer;
use crate::agent::redact::redact_secrets;
use crate::agent::websearch::providers::{Failure, Outcome, SERPAPI_SEARCH_URL};
use crate::agent::websearch::serpapi;
use crate::security::Secret;
use crate::services::tunnel::fake::capture_logs;
use serde_json::{json, Value};

/// With characters an address has to encode, as the web's test key.
const KEY: &str = "fake-serpapi-key+/=";
/// The part of it that reads the same encoded and not.
const READABLE: &str = "fake-serpapi-key";

/// One search of three results at most, with `answers` from SerpApi, and
/// every line the process logged meanwhile.
async fn searched(answers: Vec<Answer>) -> (Outcome, FakeServer, String) {
    let fake = FakeServer::start().await;
    fake.script(SERPAPI_SEARCH, answers);
    let logs = capture_logs();
    let o = serpapi::search(&net_on(&fake, 8), "reliance & pe", 3, &Secret::new(KEY)).await;
    let logged = logs.text();
    assert!(!logged.contains(READABLE), "{logged}");
    assert!(!o.error.contains(READABLE), "{}", o.error);
    (o, fake, logged)
}

/// Web `test_serpapi_search_skips_rows_without_links_and_caps_the_results`.
#[tokio::test]
async fn a_row_without_a_link_takes_no_place_of_the_results() {
    let fake = FakeServer::start().await;
    fake.script(
        SERPAPI_SEARCH,
        vec![Answer::json(
            200,
            json!({"organic_results": [
                {"title": "No link"},
                "not a row",
                {"title": "Reliance", "link": SCREENER, "snippet": "PE 24", "date": "Dec 4, 2026"},
                {"title": "Second", "link": "https://example.com/"}]}),
        )],
    );
    let net = net_on(&fake, 8);
    let o = serpapi::search(&net, "reliance & pe", 1, &Secret::new(KEY)).await;
    assert!(o.ok && o.key_used);
    assert_eq!(
        serde_json::to_value(&o.results).unwrap(),
        json!([{"title": "Reliance", "url": SCREENER, "snippet": "PE 24",
                "published": "Dec 4, 2026"}])
    );
    let more = serpapi::search(&net, "q", 5, &Secret::new(KEY)).await;
    assert_eq!(more.results.len(), 2);
    assert_eq!(more.results[1].published, None);
}

/// The request is the web's, and the key stands in the address alone.
#[tokio::test]
async fn the_search_is_a_get_with_the_key_in_the_address() {
    let (_, fake, _) = searched(vec![Answer::json(200, json!({"organic_results": []}))]).await;
    let sent = &fake.seen_at(SERPAPI_SEARCH)[0];
    assert_eq!(sent.method, "GET");
    let asked: Vec<(String, String)> = ::url::form_urlencoded::parse(sent.query.as_bytes())
        .into_owned()
        .collect();
    let pair = |name: &str, value: &str| (name.to_string(), value.to_string());
    assert_eq!(
        asked,
        [
            pair("engine", "google_light"),
            pair("q", "reliance & pe"),
            pair("api_key", KEY)
        ]
    );
    assert!(sent.headers.iter().all(|(_, v)| !v.contains(READABLE)));
    assert!(sent.body.is_empty());
    assert_eq!(SERPAPI_SEARCH_URL, "https://serpapi.com/search.json");
}

/// Web `test_serpapi_empty_search_is_successful`: SerpApi calls a search that
/// matched nothing an error too.
#[tokio::test]
async fn a_search_that_matched_nothing_is_no_failure() {
    for body in [
        json!({"error": "Google hasn't returned any results",
               "search_information": {"organic_results_state": "Fully empty"}}),
        json!({"organic_results": []}),
        json!({}),
    ] {
        let (o, _, _) = searched(vec![Answer::json(200, body)]).await;
        assert!(o.ok && o.key_used && o.results.is_empty(), "{:?}", o);
    }
}

/// Web `test_serpapi_does_not_expose_upstream_error_text`.
#[tokio::test]
async fn what_serpapi_writes_about_an_error_is_never_quoted() {
    for (status, said, kind) in [
        (401, "SerpApi rejected the stored key", Failure::Refused),
        (429, "SerpApi rate limited", Failure::UsedUp),
        (200, "SerpApi could not complete", Failure::NotReadable),
    ] {
        let body = json!({"error": format!("Failure for api_key={KEY}")});
        let (o, _, logged) = searched(vec![Answer::json(status, body)]).await;
        assert!(!o.ok && !o.key_used, "{:?}", o);
        assert!(o.error.starts_with(said), "{}", o.error);
        assert_eq!(o.failure, kind);
        assert!(logged.contains("SerpApi returned"), "{logged}");
    }
    // Another state beside an error is a failure, as on the web.
    let partly = json!({"error": "x", "search_information": {"organic_results_state": "Some"}});
    let (o, _, _) = searched(vec![Answer::json(200, partly)]).await;
    assert_eq!(o.error, "SerpApi could not complete the search.");
}

/// An answer that is JSON but no object.
#[tokio::test]
async fn an_answer_that_is_no_object_is_a_failure() {
    let (o, _, _) = searched(vec![Answer::json(200, json!(["x"]))]).await;
    assert!(!o.ok && !o.key_used);
    assert_eq!(o.error, "SerpApi returned an invalid response.");
}

/// Web `test_serpapi_does_not_expose_a_transport_error`.
#[tokio::test]
async fn a_connection_that_fails_does_not_tell_the_address() {
    let (o, fake, logged) = searched(vec![Answer::none()]).await;
    assert!(!o.ok);
    assert_eq!(o.error, "SerpApi could not be reached.");
    assert!(!fake.seen_at(SERPAPI_SEARCH).is_empty());
    assert!(logged.contains("SerpApi request failed"), "{logged}");
}

/// Web `test_serpapi_does_not_follow_redirects`: the address holds the key,
/// so it goes to nobody else.
#[tokio::test]
async fn a_redirect_is_not_followed() {
    let fake = FakeServer::start().await;
    let elsewhere = fake.url("/elsewhere");
    let moved = Answer::json(302, json!({})).with("Location", elsewhere);
    fake.script(SERPAPI_SEARCH, vec![moved]);
    fake.script(
        "/elsewhere",
        vec![Answer::json(200, json!({"organic_results": []}))],
    );
    let o = serpapi::search(&net_on(&fake, 8), "q", 3, &Secret::new(KEY)).await;
    assert!(!o.ok && o.error.contains("HTTP 302"), "{}", o.error);
    assert_eq!(fake.seen().len(), 1);
}

/// Web `utils/url_redaction.py`, `_SERPAPI_KEY`: where the address turns up
/// all the same, the key in it is masked, encoded or not.
#[test]
fn the_key_is_masked_in_an_address() {
    let encoded = "fake-serpapi-key%2B%2F%3D";
    for key in [KEY, encoded] {
        for address in [
            format!("{SERPAPI_SEARCH_URL}?engine=google_light&q=reliance&api_key={key}"),
            format!("{SERPAPI_SEARCH_URL}?api_key={key}&q=reliance"),
            format!("error sending request for url ({SERPAPI_SEARCH_URL}?q=a&api_key={key})"),
        ] {
            let shown = redact_secrets(&address);
            assert!(
                !shown.contains(READABLE) && shown.contains("serpapi.com"),
                "{shown}"
            );
            let logged = crate::brokers::common::redact::url_safe(&address);
            assert!(!logged.contains(READABLE), "{logged}");
        }
    }
}

/// The links of a SerpApi answer.
fn google(url: &str) -> Answer {
    let rows: Vec<Value> = vec![json!({"title": "t", "link": url, "snippet": ""})];
    Answer::json(200, json!({ "organic_results": rows }))
}

/// Web `KEYED_LINK_PROVIDERS`: with several keys SerpApi is asked after the
/// others, and before DuckDuckGo.
#[tokio::test]
async fn it_is_asked_after_the_other_providers_with_a_key() {
    let t = ctx();
    let fake = FakeServer::start().await;
    let _on = OnFake::new(&fake, 8);
    for path in [TAVILY_PATH, EXA_SEARCH, FIRECRAWL_SEARCH, TINYFISH_SEARCH] {
        fake.script(path, vec![Answer::json(503, json!({}))]);
    }
    fake.script(SERPAPI_SEARCH, vec![google(SCREENER)]);
    ddg(&fake);
    let keys = ["serpapi", "tinyfish", "firecrawl", "exa", "tavily"];
    let k = kit(&t, OPERATOR, &keys, 10);
    let (_, body) = read(&k.search(json!({"query": "reliance screener"})).await);
    let order: Vec<String> = fake.seen().iter().map(|s| s.path.clone()).collect();
    let last = [TAVILY_PATH, EXA_SEARCH, TINYFISH_SEARCH, SERPAPI_SEARCH];
    assert_eq!(order[1..], last, "after the chosen Firecrawl");
    assert_eq!(body["provider"], "serpapi");
    assert_eq!(usage(&t), 1);
}

/// Chosen, it answers alone.
#[tokio::test]
async fn it_answers_first_when_the_trader_chose_it() {
    let t = ctx();
    let fake = FakeServer::start().await;
    let _on = OnFake::new(&fake, 8);
    fake.script(SERPAPI_SEARCH, vec![google(SCREENER)]);
    let k = kit(&t, OPERATOR, &["tavily", "serpapi"], 10);
    configure(&t, json!({"provider": "serpapi"}));
    let (_, body) = read(&k.search(json!({"query": "reliance screener"})).await);
    assert_eq!(body["provider"], "serpapi");
    assert_eq!(body["results"][0]["url"], SCREENER);
    assert_eq!(body["notices"], json!([]));
    assert_eq!(fake.seen().len(), 1);
}
