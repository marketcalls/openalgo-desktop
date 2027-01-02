//! Reading a page an automation watches: fresh, by one provider, counted
//! like `web_fetch`, and refused where that refuses.

use super::tool::configure;
use super::*;
use crate::agent::outbound::fake::Answer;
use crate::agent::tools::websearch::watched::{no_reader, read_watched, Read, Unread};
use crate::agent::websearch::providers::Failure;
use crate::agent::websearch::{settings, today};
use serde_json::{json, Value};

const PAGE: &str = "https://example.com/notices";

fn with_keys(keys: &[&str], config: Value) -> TestCtx {
    let t = ctx();
    if config != json!({}) {
        configure(&t, config);
    }
    for name in keys {
        let key = json!(format!("{}-test-0123456789", name));
        settings::set_key(&t.ctx, name, Some(&key)).unwrap();
    }
    t
}

fn used(t: &TestCtx) -> i64 {
    let day = today(t.ctx.now());
    settings::usage(&t.ctx.sqlite.conn().unwrap(), &day)
}

fn of_exa(url: &str) -> Answer {
    Answer::json(200, json!({"results": [{"url": url, "text": "Notices"}]}))
}

/// A copy a provider kept would hide what changed: Firecrawl answers with one
/// of up to two days ago unless it is told not to.
#[tokio::test]
async fn every_provider_is_asked_for_the_page_as_it_is_now() {
    let firecrawl = json!({"data": {"markdown": "Notices", "metadata": {"statusCode": 200}}});
    let tinyfish = json!({"results": [{"url": PAGE, "text": "Notices"}], "errors": []});
    for (name, path, answer, field) in [
        ("exa", EXA_CONTENTS, of_exa(PAGE), "maxAgeHours"),
        (
            "firecrawl",
            FIRECRAWL_SCRAPE,
            Answer::json(200, firecrawl),
            "maxAge",
        ),
        (
            "tinyfish",
            TINYFISH_FETCH,
            Answer::json(200, tinyfish),
            "ttl",
        ),
    ] {
        let t = with_keys(&[name], json!({}));
        let fake = FakeServer::start().await;
        let _on = OnFake::new(&fake, 8);
        fake.script(path, vec![answer]);
        let read = read_watched(&t.ctx, PAGE).await;
        let text = "Notices".to_string();
        assert_eq!(
            read,
            Ok(Read {
                provider: name,
                text
            })
        );
        assert_eq!(fake.seen_at(path)[0].json()[field], json!(0), "{}", name);
        assert_eq!(used(&t), 1);
    }
}

/// Another provider words the page in another way, which would look like a
/// change of it, and is a second paid call.
#[tokio::test]
async fn no_other_provider_steps_in() {
    let t = with_keys(&["exa", "tinyfish"], json!({"fetch_provider": "exa"}));
    let fake = FakeServer::start().await;
    let _on = OnFake::new(&fake, 8);
    fake.script(EXA_CONTENTS, vec![Answer::json(503, json!({}))]);
    let why = read_watched(&t.ctx, PAGE).await.unwrap_err();
    assert_eq!(why, Unread::By("exa", Failure::NoAnswer));
    assert_eq!(fake.seen().len(), 1);
    assert_eq!(used(&t), 0, "a failure is not one of the day's");
}

#[tokio::test]
async fn a_page_that_leads_to_a_private_address_is_not_read() {
    let t = with_keys(&["exa"], json!({}));
    let fake = FakeServer::start().await;
    let _on = OnFake::new(&fake, 8);
    fake.script(EXA_CONTENTS, vec![of_exa("http://192.168.1.1/admin")]);
    let why = read_watched(&t.ctx, PAGE).await.unwrap_err();
    assert_eq!(why, Unread::LedElsewhere);
}

/// Nothing goes out for what is refused: an address, a used-up day, no key.
#[tokio::test]
async fn what_is_refused_asks_nobody() {
    let fake = FakeServer::start().await;
    let _on = OnFake::new(&fake, 8);
    let t = with_keys(&["exa"], json!({"daily_cap": 1}));
    let why = read_watched(&t.ctx, "http://127.0.0.1:5000/")
        .await
        .unwrap_err();
    assert_eq!(why, Unread::Address);
    let day = today(t.ctx.now());
    settings::count_one(&t.ctx.sqlite.conn().unwrap(), &day).unwrap();
    let why = read_watched(&t.ctx, PAGE).await.unwrap_err();
    assert_eq!(why, Unread::DayUsed(1));
    assert!(why.said().starts_with("Today's 1 web calls are used."));
    assert_eq!(no_reader(&t.ctx), None);

    let t = with_keys(&["perplexity"], json!({}));
    let why = read_watched(&t.ctx, PAGE).await.unwrap_err();
    assert_eq!(Some(why.said().as_str()), no_reader(&t.ctx));
    assert!(fake.seen().is_empty());
}

/// SECURITY: what a provider writes of a failure may quote the address, and
/// the key in it. Each kind of failure has a sentence of OpenAlgo's own.
#[tokio::test]
async fn a_providers_own_words_are_not_told() {
    let url = "https://example.com/feed?symbol=INFY&apikey=ABCD1234";
    let quoted = format!("could not open {}", url);
    let unread = json!({"results": [], "errors": [{"url": url, "error": quoted}]});
    let why = |status: u16| json!({"error": quoted, "code": status});
    for (answer, failure, said) in [
        (
            Answer::json(200, unread),
            Failure::NotReadable,
            "TinyFish found nothing there that it can read.",
        ),
        (
            Answer::json(400, why(400)),
            Failure::Refused,
            "TinyFish refused to read it. Check its key under Web search in the agent settings.",
        ),
        (
            Answer::json(429, why(429)),
            Failure::UsedUp,
            "The TinyFish account is out of credits, or was asked too often.",
        ),
        (
            Answer::json(502, why(502)),
            Failure::NoAnswer,
            "No answer came from TinyFish.",
        ),
    ] {
        let t = with_keys(&["tinyfish"], json!({}));
        let fake = FakeServer::start().await;
        let _on = OnFake::new(&fake, 8);
        fake.script(TINYFISH_FETCH, vec![answer]);
        let unread = read_watched(&t.ctx, url).await.unwrap_err();
        assert_eq!(unread, Unread::By("tinyfish", failure));
        assert_eq!(unread.said(), said);
    }
    assert_eq!(
        Unread::By("exa", Failure::TooLarge).said(),
        "It is too large to read."
    );
}
