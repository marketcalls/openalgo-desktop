//! `web_research` with two providers (web #2999, `test_agent_webfetch.py`):
//! who is asked first, who takes over, what a second question to a second
//! provider costs the turn and the trader, and one Exa key on all three
//! tools.

use super::fetch::{kit, usage, Kit, OPERATOR, SCREENER};
use super::tool::{args, configure, read};
use super::*;
use crate::agent::contract::tool::ToolOutcome;
use crate::agent::outbound::fake::Answer;
use crate::agent::tools::websearch::GROUP;
use serde_json::{json, Value};

/// The addresses the fake was asked at, in order.
fn asked(fake: &FakeServer) -> Vec<String> {
    fake.seen().iter().map(|s| s.path.clone()).collect()
}

/// One question to a fresh run of the toolkit, as the trader's own words.
async fn ask(k: &Kit) -> ToolOutcome {
    let built = (GROUP.build)(&k.c);
    let question = json!({"question": "fundamentals for reliance"});
    built[1].call(&k.c, args(question)).await
}

fn perplexity_says(text: &str) -> Answer {
    Answer::json(
        200,
        json!({"output": [{"type": "message",
                           "content": [{"type": "output_text", "text": text}]}],
               "usage": {"cost": {"total_cost": 0.025}}}),
    )
}

fn exa_says(text: &str) -> Answer {
    Answer::json(
        200,
        json!({"answer": text, "citations": [], "costDollars": {"total": 0.005}}),
    )
}

/// Web `test_who_answers_a_research_question`.
#[tokio::test]
async fn the_chosen_provider_answers_first_when_it_can_answer_a_question() {
    for (configured, keys, expected) in [
        ("firecrawl", &["exa"][..], "exa"),
        ("firecrawl", &["exa", "perplexity"], "perplexity"),
        ("exa", &["exa", "perplexity"], "exa"),
        ("perplexity", &["exa"], "exa"),
    ] {
        let t = ctx();
        let fake = FakeServer::start().await;
        let _on = OnFake::new(&fake, 8);
        fake.script(EXA_ANSWER, vec![exa_says("Results.")]);
        fake.script(PERPLEXITY_PATH, vec![perplexity_says("Results.")]);
        let k = kit(&t, OPERATOR, keys, 10);
        configure(&t, json!({"provider": configured}));
        let (open, body) = read(&ask(&k).await);
        assert_eq!(body["provider"], expected, "{} {:?}", configured, keys);
        assert_eq!(fake.seen().len(), 1);
        assert_eq!(body.get("model").is_some(), expected == "perplexity");
        assert_eq!(body["notices"], json!([]));
        assert!(open.contains(&format!("provider=\"{}\" trust=\"third-party\"", expected)));
        assert_eq!(usage(&t), 1);
    }
}

/// Web `test_the_other_research_provider_answers_when_the_first_fails`.
#[tokio::test]
async fn the_other_one_answers_when_the_first_fails() {
    let t = ctx();
    let fake = FakeServer::start().await;
    let _on = OnFake::new(&fake, 8);
    fake.script(PERPLEXITY_PATH, vec![Answer::json(503, json!({}))]);
    fake.script(EXA_ANSWER, vec![exa_says("Results.")]);
    let k = kit(&t, OPERATOR, &["exa", "perplexity"], 10);
    let (_, body) = read(&ask(&k).await);
    assert_eq!(asked(&fake), [PERPLEXITY_PATH, EXA_ANSWER]);
    assert_eq!(body["provider"], "exa");
    assert_eq!(
        body["notices"],
        json!(["Perplexity is having an outage (HTTP 503). Exa was tried instead."])
    );
    assert_eq!(usage(&t), 1, "the day counts answers only");
}

/// Web `test_a_failed_research_question_stops_at_the_turn_budget`: a second
/// provider is a second paid request.
#[tokio::test]
async fn a_failed_question_stops_at_the_turns_budget() {
    let t = ctx();
    let fake = FakeServer::start().await;
    let _on = OnFake::new(&fake, 8);
    fake.script(PERPLEXITY_PATH, vec![Answer::json(503, json!({}))]);
    let k = kit(&t, OPERATOR, &["exa", "perplexity"], 1);
    let (_, body) = read(&ask(&k).await);
    assert_eq!(asked(&fake), [PERPLEXITY_PATH]);
    assert_eq!(body["error"], "provider_failed");
    assert_eq!(body["provider"], "perplexity");
    assert_eq!(
        body["notices"],
        json!(["Exa was not tried because this turn's web calls are used."])
    );
    assert_eq!(usage(&t), 0);
}

/// Web `test_two_failed_research_providers_use_the_turn_but_not_the_daily_cap`:
/// the call that failed is on the bill too, and both count for the turn.
#[tokio::test]
async fn two_failures_use_the_turn_but_not_the_day_and_both_are_on_the_bill() {
    let t = ctx();
    let fake = FakeServer::start().await;
    let _on = OnFake::new(&fake, 8);
    let nothing = json!({"output": [], "usage": {"cost": {"total_cost": 0.025}}});
    fake.script(PERPLEXITY_PATH, vec![Answer::json(200, nothing)]);
    fake.script(EXA_ANSWER, vec![exa_says(" ")]);
    let k = kit(&t, OPERATOR, &["exa", "perplexity"], 2);
    let built = (GROUP.build)(&k.c);
    let question = || args(json!({"question": "fundamentals for reliance"}));
    let (open, body) = read(&built[1].call(&k.c, question()).await);
    assert_eq!(asked(&fake), [PERPLEXITY_PATH, EXA_ANSWER]);
    assert!(open.contains("provider=\"exa\" trust=\"third-party\" kind=\"error\""));
    assert_eq!(body["message"], "Exa returned no answer.");
    let cost = body["cost_usd"].as_f64().unwrap();
    assert!((cost - 0.03).abs() < 1e-9, "{}", cost);
    assert_eq!(usage(&t), 0);
    let (_, next) = read(&built[1].call(&k.c, question()).await);
    assert_eq!(next["error"], "per_turn_budget_exhausted");
}

/// Web `test_a_busy_hub_on_research_does_not_ask_the_other_provider`.
#[tokio::test]
async fn a_full_gate_does_not_ask_the_other_provider() {
    let t = ctx();
    let fake = FakeServer::start().await;
    let _on = OnFake::new(&fake, 0);
    let k = kit(&t, OPERATOR, &["exa", "perplexity"], 1);
    let built = (GROUP.build)(&k.c);
    for _ in 0..2 {
        let question = json!({"question": "fundamentals for reliance"});
        let (_, body) = read(&built[1].call(&k.c, args(question)).await);
        assert_eq!(
            body["error"], "platform_busy",
            "it used nothing of the turn"
        );
        assert_eq!(body["provider"], "perplexity");
        assert_eq!(body.get("notices"), None::<&Value>);
    }
    assert!(fake.seen().is_empty());
    assert_eq!(usage(&t), 0);
}

/// Web `test_research_without_a_key_names_both_providers_and_spends_nothing`.
#[tokio::test]
async fn without_a_key_it_names_both_providers_and_spends_nothing() {
    let t = ctx();
    let fake = FakeServer::start().await;
    let _on = OnFake::new(&fake, 8);
    let k = kit(&t, OPERATOR, &["firecrawl"], 10);
    let (_, body) = read(&ask(&k).await);
    assert_eq!(body["error"], "not_configured");
    assert_eq!(body.get("provider"), None::<&Value>);
    assert_eq!(
        body["message"],
        "No Exa or Perplexity key is stored in the agent settings, so cited research is unavailable. Use web_search instead, which needs no key, and tell the operator they can add either key in the agent settings."
    );
    assert!(fake.seen().is_empty());
    assert_eq!(usage(&t), 0);
}

/// Web `test_one_exa_key_runs_all_three_tools_and_every_result_is_third_party`.
#[tokio::test]
async fn one_exa_key_runs_all_three_tools_and_every_result_is_third_party() {
    let t = ctx();
    let fake = FakeServer::start().await;
    let _on = OnFake::new(&fake, 8);
    let row = json!({"url": SCREENER, "title": "Reliance", "highlights": ["PE 24"],
                     "text": "PE 24"});
    let body = json!({"results": [row], "answer": "PE is 24 [1].", "citations": [row]});
    for path in [EXA_SEARCH, EXA_CONTENTS, EXA_ANSWER] {
        fake.script(path, vec![Answer::json(200, body.clone())]);
    }
    let k = kit(&t, OPERATOR, &["exa"], 10);
    let results = [
        k.search(json!({"query": "fundamentals for reliance"}))
            .await,
        k.fetch(json!({"url": SCREENER})).await,
        ask(&k).await,
    ];
    assert_eq!(asked(&fake), [EXA_SEARCH, EXA_CONTENTS, EXA_ANSWER]);
    for result in &results {
        let (open, body) = read(result);
        assert!(
            open.contains("provider=\"exa\" trust=\"third-party\""),
            "{}",
            open
        );
        assert_eq!(body["provider"], "exa");
    }
    assert_eq!(usage(&t), 3);
}
