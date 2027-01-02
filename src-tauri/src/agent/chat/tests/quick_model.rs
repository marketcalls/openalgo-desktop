//! The quick model through the routes the page uses (the web's
//! `TestQuickModel` in `test/test_agent_compaction.py`): which questions it
//! answers, that it can ask for no order, that what it keeps for its bot asks
//! the trader as in any answer, and that the chat's own model answers whenever
//! it cannot.

use super::bots::{change, made, prompt_of, tools_of};
use super::drawn_views::WITH_DIRECTORY;
use super::follow_ups::asked;
use super::live::{asked_until_words, chat_of, held, idle, order};
use super::*;
use crate::agent::bots::tests::page::{answer, cards};
use crate::agent::contract::model::ResolvedModel;
use crate::agent::quick_model;
use crate::agent::settings;
use crate::agent::skills::tests::service::{turn_on, upload};
use crate::agent::testing::FakeModels;
use crate::agent::tools::memory;
use genai::adapter::AdapterKind;

const CHAT: &str = "/agent/api/chat/stream";
pub(crate) const CHOSEN: &str = "gpt-fake";
pub(crate) const QUICK: &str = "gpt-fake-mini";

/// The fake model, and a smaller one of the same provider. Both can reason.
fn models(h: &Harness) -> [ResolvedModel; 2] {
    let mut chosen = fake_model(&h.fake.endpoint(), AdapterKind::OpenAI);
    chosen.capabilities.reasoning = true;
    let quick = ResolvedModel {
        id: 8,
        model_name: QUICK.into(),
        display_name: "Fake mini".into(),
        ..chosen.clone()
    };
    [chosen, quick]
}

fn sql(h: &Harness, statement: &str) {
    let conn = h.ctx().sqlite.conn().unwrap();
    conn.execute_batch(statement).unwrap();
}

fn switch(h: &Harness, on: bool) {
    let body = json!({"quick_model": on});
    settings::update(h.ctx(), body.as_object().unwrap()).unwrap();
}

/// A trader who added both models and switched the quick one on.
pub(crate) async fn with_quick(script: Vec<Reply>) -> Harness {
    let h = harness(script).await;
    let now = "2026-01-02T04:30:00";
    for (id, name) in [(7, CHOSEN), (8, QUICK)] {
        sql(
            &h,
            &format!(
                "INSERT INTO ag_provider_model
                 (id, provider_kind, model_name, display_name, last_test_ok, created_at, updated_at)
                 VALUES ({id}, 'openai', '{name}', '{name}', 1, '{now}', '{now}')"
            ),
        );
    }
    let ctx = h.ctx();
    ctx.agent.set_toolkits(TEST_TOOLKITS);
    ctx.agent
        .set_resolver(Arc::new(FakeModels(models(&h).into())));
    let on = json!({"trading_enabled": true});
    settings::update(ctx, on.as_object().unwrap()).unwrap();
    switch(&h, true);
    h
}

/// Ask `message` with Trading on and the model told to think hard; what the
/// page read.
async fn ask(h: &Harness, conv: Option<i64>, message: &str, reply: Reply) -> Vec<Value> {
    h.fake.push(reply);
    let body = json!({
        "message": message, "conversation_id": conv, "trading_enabled": true,
        "reasoning_effort": "high",
    });
    let (s, f, raw) = h.chat(CHAT, body).await;
    assert_eq!(s, StatusCode::OK, "{}", raw);
    idle(h).await;
    f
}

/// The model the last request went to, whether it was offered the order
/// tool, and how hard it was told to think.
fn last_sent(h: &Harness) -> (String, bool, Value) {
    let sent = h.fake.sent();
    let body = sent.last().unwrap();
    let tools = body["tools"].as_array().cloned().unwrap_or_default();
    assert!(tools.iter().any(|t| t["function"]["name"] == "get_quote"));
    (
        body["model"].as_str().unwrap().to_string(),
        tools.iter().any(|t| t["function"]["name"] == "place_order"),
        body["reasoning_effort"].clone(),
    )
}

/// `TEST_TOOLKITS` offers its order tool whether Trading is on or not, so it
/// is the quick answer itself that leaves it out.
#[tokio::test]
async fn a_short_question_is_answered_by_the_quick_model_which_has_no_order_tool() {
    let h = with_quick(vec![]).await;
    let f = ask(&h, None, "What is a covered call?", Reply::Text(vec!["A."])).await;
    assert_eq!(
        types(&f),
        ["quick_model", "start", "token", "usage", "done"]
    );
    assert_eq!(f[0], json!({"type": "quick_model", "model": "Fake mini"}));
    assert_eq!(last_sent(&h), (QUICK.into(), false, Value::Null));
    let prompt = h.fake.sent()[0]["messages"][0]["content"].to_string();
    assert!(prompt.contains(quick_model::TOLD), "{}", prompt);

    // The chat says so when it is opened again, and its own model is the
    // one the trader chose: it answers what could lead to an order.
    let conv = f[1]["conversation_id"].as_i64().unwrap();
    let v = chat_of(&h, conv).await;
    assert_eq!(v["messages"][1]["notices"][0], f[0]);
    assert_eq!(v["data"]["model_id"], Value::Null);
    let f = ask(&h, Some(conv), "Buy 1 SBIN at market", order()).await;
    assert_eq!(types(&f), ["start", "usage", "confirm"]);
    assert_eq!(last_sent(&h), (CHOSEN.into(), true, json!("high")));
    let prompt = h.fake.sent()[1]["messages"][0]["content"].to_string();
    assert!(!prompt.contains("quick model"));
}

/// As on the web, it is the order tools a quick answer has none of; what only
/// draws stays, and its view is checked and kept like any other.
#[tokio::test]
async fn the_quick_model_may_draw_a_view() {
    let h = with_quick(vec![]).await;
    h.ctx().agent.set_toolkits(WITH_DIRECTORY);
    let program = json!({"markup": "root = Col([t])\nt = Title(\"Covered call\")"});
    h.fake
        .push(Reply::Calls(vec![("c1", "render_ui", program.to_string())]));
    let f = ask(&h, None, "What is a covered call?", Reply::Text(vec!["A."])).await;
    assert_eq!(
        types(&f),
        [
            "quick_model",
            "start",
            "usage",
            "tool_start",
            "tool_end",
            "ui",
            "token",
            "usage",
            "done"
        ]
    );
    assert_eq!(h.fake.sent()[0]["model"], QUICK);
    let tools = tools_of(&h, 0);
    for (tool, offered) in [
        ("render_ui", true),
        ("read_ui_guide", true),
        ("show_data", true),
        ("place_order", false),
    ] {
        assert_eq!(tools.iter().any(|t| t == tool), offered, "{}", tool);
    }
}

/// A model can name any tool; the run has only those it was built with.
#[tokio::test]
async fn an_order_the_quick_model_asks_for_all_the_same_is_never_offered_or_placed() {
    let h = with_quick(vec![]).await;
    h.fake.push(order());
    let said = Reply::Text(vec!["I cannot."]);
    let f = ask(&h, None, "What is a covered call?", said).await;
    assert_eq!(
        types(&f),
        ["quick_model", "start", "usage", "token", "usage", "done"]
    );
    let sent = h.fake.sent();
    assert_eq!(sent.len(), 2);
    let answer = sent[1]["messages"].as_array().unwrap().last().unwrap();
    assert!(
        answer["content"]
            .as_str()
            .unwrap()
            .contains("does not exist or is not available"),
        "{}",
        answer
    );
}

/// Into the quick answer it would have been read by a model with no order
/// tools, and with Trading on it is the chosen model's.
#[tokio::test]
async fn a_message_sent_into_a_quick_answer_waits_for_a_model_of_its_own() {
    let (reply, go_on) = held("A.", Reply::Text(vec!["."]));
    let h = with_quick(vec![reply, order()]).await;
    let first = json!({"message": "What is a call?", "trading_enabled": true});
    let (conv, body) = asked_until_words(&h, first).await;
    let sent = json!({
        "message": "Buy 1 SBIN", "trading_enabled": true, "follow_up": "steer"
    });
    let path = format!("/agent/api/conversations/{}/queue", conv);
    let (s, v) = h.json("POST", &path, Some(sent)).await;
    assert_eq!(
        (s, v["action"].as_str()),
        (StatusCode::CREATED, Some("queue"))
    );
    go_on.notify_one();
    drop(body);
    within("the second request", h.fake.wait_for_requests(2)).await;
    idle(&h).await;
    assert_eq!(asked(&h, conv), ["What is a call?", "Buy 1 SBIN"]);
    assert_eq!(last_sent(&h).0, CHOSEN);
    assert!(last_sent(&h).1, "the chosen model may ask to order");
}

/// The web's `test_a_long_conversation_stays_on_the_chosen_model`, the one
/// for a window that is not known, and
/// `test_after_an_answer_that_used_tools_only_thanks_is_simple`.
#[tokio::test]
async fn a_chat_it_has_no_room_for_or_that_used_a_tool_stays_on_the_chosen_model() {
    let h = with_quick(vec![]).await;
    let quick_reads = |window: Option<u32>| {
        let [chosen, mut quick] = models(&h);
        quick.context_window = window;
        h.ctx()
            .agent
            .set_resolver(Arc::new(FakeModels(vec![chosen, quick])));
    };
    let noted = || Reply::Text(vec!["Noted."]);
    // A new chat fills nothing, so its window need not be known.
    quick_reads(None);
    let f = ask(&h, None, "What is a call?", noted()).await;
    assert_eq!(last_sent(&h).0, QUICK);
    let conv = f[1]["conversation_id"].as_i64();
    // The fake's answers fill 110 tokens.
    for (window, answers) in [(None, CHOSEN), (Some(183), CHOSEN), (Some(184), QUICK)] {
        quick_reads(window);
        ask(&h, conv, "And a put?", noted()).await;
        assert_eq!(last_sent(&h).0, answers, "{:?}", window);
    }
    let quote = ("c1", "get_quote", r#"{"symbol":"INFY"}"#.to_string());
    h.fake.push(Reply::Calls(vec![quote]));
    ask(&h, conv, "Where is INFY?", noted()).await;
    ask(&h, conv, "And TCS?", noted()).await;
    assert_eq!(last_sent(&h).0, CHOSEN);
    ask(&h, conv, "Where is INFY?", noted()).await;
    assert_eq!(last_sent(&h).0, QUICK, "no tool since");
}

/// Which model answers in the chat of a bot with its own: the one the
/// message names, else the chat's, else the bot's, and the trader's switch
/// then hands a simple message to the quick one of that model's provider (the
/// web's order, `_api_quick`). It is that bot all the same, within its tools
/// and its sandbox, and has no order tool whatever the bot may do.
#[tokio::test]
async fn a_bots_simple_message_is_answered_by_its_models_quick_one_within_its_limits() {
    let h = with_quick(vec![]).await;
    h.ctx().agent.set_toolkits(crate::agent::tools::TOOLKITS);
    sql(
        &h,
        "INSERT INTO ag_provider_model
             (id, provider_kind, model_name, display_name, last_test_ok, created_at, updated_at)
         VALUES (9, 'openrouter', 'other', 'other', 1, '2026-01-02T04:30:00', '2026-01-02T04:30:00')",
    );
    let other = ResolvedModel {
        id: 9,
        model_name: "other".into(),
        ..models(&h)[0].clone()
    };
    let known = models(&h).into_iter().chain([other]).collect();
    h.ctx().agent.set_resolver(Arc::new(FakeModels(known)));
    let bot = made(
        &h,
        json!({"name": "Desk", "model_id": 7, "toolkits": ["market"], "may_trade": true,
            "paper": true, "reasoning_effort": "high"}),
    )
    .await;
    async fn asks(h: &Harness, mut body: Value) -> (Value, usize) {
        h.fake.push(Reply::Text(vec!["A."]));
        body["message"] = json!("What is a covered call?");
        body["trading_enabled"] = json!(true);
        let (s, _, raw) = h.chat(CHAT, body).await;
        assert_eq!(s, StatusCode::OK, "{}", raw);
        idle(h).await;
        let sent = h.fake.sent();
        let last = sent.len() - 1;
        (sent[last]["model"].clone(), last)
    }
    let orders = |n: usize| tools_of(&h, n).iter().any(|t| t == "place_order");

    let (model, n) = asks(&h, json!({"bot_id": bot})).await;
    assert_eq!(model, QUICK);
    assert!(h.fake.sent()[n]["reasoning_effort"].is_null());
    let (told, tools) = (prompt_of(&h, n), tools_of(&h, n));
    for own in [
        "YOU ARE DESK",
        "This bot trades in the sandbox.",
        quick_model::TOLD,
    ] {
        assert!(told.contains(own), "{}: {}", own, told);
    }
    assert!(tools.iter().any(|t| t == "get_quote"), "{:?}", tools);
    assert!(!tools.iter().any(|t| t == "get_funds"), "{:?}", tools);
    assert!(!orders(n), "{:?}", tools);

    // A bot that may not trade is told of its own switch, not of a model.
    change(&h, bot, json!({"may_trade": false})).await;
    let (model, n) = asks(&h, json!({"bot_id": bot})).await;
    let told = prompt_of(&h, n);
    assert_eq!(model, QUICK);
    assert!(!told.contains(quick_model::TOLD) && told.contains("[bot_trading]"));
    change(&h, bot, json!({"may_trade": true, "model_id": 9})).await;

    // Its model is another provider's, which has no quick one here.
    let (model, n) = asks(&h, json!({"bot_id": bot})).await;
    assert_eq!((model, orders(n)), (json!("other"), true));
    // Named with the message, so that model's.
    let (model, n) = asks(&h, json!({"bot_id": bot, "model_id": 7})).await;
    assert_eq!((model, orders(n)), (json!(QUICK), false));
}

const KEEPS: &[ToolGroup] = &[
    ToolGroup {
        key: "test",
        surfaces: Surfaces::ALL,
        requires: &[],
        order: 10,
        description: "",
        build: test_tools,
    },
    memory::GROUP,
];

/// "I prefer answers in two lines" is a short message, so the quick model has what the
/// bot keeps in front of it and may add to it. Its change asks where any
/// answer's does, and the approval goes on with the model that asked, still
/// without an order tool. Gone by then, the chosen one goes on.
#[tokio::test]
async fn it_remembers_for_its_bot_and_asks_the_trader_where_any_answer_does() {
    for (gone, goes_on) in [(false, (QUICK, false)), (true, (CHOSEN, true))] {
        let h = with_quick(vec![]).await;
        h.ctx().agent.set_toolkits(KEEPS);
        let memory = "/agent/api/bots/builtin/memory";
        let notes = json!({"notes": "Trades only weeklies", "revision": 0});
        assert_eq!(h.json("PUT", memory, Some(notes)).await.0, StatusCode::OK);
        upload(&h, "Risk half a percent.").await;
        turn_on(&h, "builtin", json!(["trade-plan"])).await;

        let silver = json!({"action": "append", "text": "Trades silver"}).to_string();
        let keep = Reply::Calls(vec![("c1", "memory_update", silver)]);
        let f = ask(&h, None, "What is a covered call?", keep).await;
        assert_eq!(f[0]["type"], "quick_model");
        let asked = &f[1..];
        assert_eq!(cards(asked).len(), 1);
        assert_eq!(cards(asked)[0]["tool_name"], "memory_update");
        assert_eq!(last_sent(&h), (QUICK.into(), false, Value::Null));
        let prompt = prompt_of(&h, 0);
        for kept in ["Trades only weeklies", "Plans a trade."] {
            assert!(prompt.contains(kept), "{}: {}", kept, prompt);
        }

        if gone {
            let [chosen, _] = models(&h);
            let left = Arc::new(FakeModels(vec![chosen]));
            h.ctx().agent.set_resolver(left);
        }
        h.fake.push(Reply::Text(vec!["Noted."]));
        answer(&h, asked, true).await;
        let (model, orders, _) = last_sent(&h);
        assert_eq!((model.as_str(), orders), goes_on, "gone: {}", gone);
        let (_, kept) = h.json("GET", memory, None).await;
        assert!(kept.to_string().contains("Trades silver"), "{}", kept);
    }
}

/// The web reads only the last of the rows a message splits an answer into,
/// which says it used no tool.
#[tokio::test]
async fn an_answer_a_message_was_sent_into_counts_as_one() {
    let h = with_quick(vec![]).await;
    let noted = || Reply::Text(vec!["Noted."]);
    let f = ask(&h, None, "What is a call?", noted()).await;
    let conv = f[1]["conversation_id"].as_i64().unwrap();
    let usage = r#"[{"type":"usage","input_tokens":90,"output_tokens":20}]"#;
    sql(
        &h,
        &format!(
            "INSERT INTO ag_message
                 (conversation_id, role, content, tools, notices, created_at, sent_mid_turn)
             VALUES ({conv}, 'user', 'q', NULL, NULL, '2026-01-02T04:31:00', 0),
                    ({conv}, 'assistant', 'a', '[{{\"id\":\"c1\"}}]', NULL, '2026-01-02T04:31:01', 0),
                    ({conv}, 'user', 'q', NULL, NULL, '2026-01-02T04:31:02', 1),
                    ({conv}, 'assistant', 'b', NULL, '{usage}', '2026-01-02T04:31:03', 0)"
        ),
    );
    ask(&h, Some(conv), "And a put?", noted()).await;
    assert_eq!(last_sent(&h).0, CHOSEN);
    // One that does not say what it used cannot be sized.
    sql(&h, "UPDATE ag_message SET tools = NULL, notices = NULL");
    ask(&h, Some(conv), "And a put?", noted()).await;
    assert_eq!(last_sent(&h).0, CHOSEN);
    ask(&h, Some(conv), "And a put?", noted()).await;
    assert_eq!(last_sent(&h).0, QUICK);
}

/// The web's `_rows_like`, and its
/// `test_with_the_setting_off_no_model_row_is_read_for_it`. A quick model
/// that cannot be used refuses the message on the web.
#[tokio::test]
async fn only_a_model_the_trader_can_use_at_the_same_address_is_the_quick_one() {
    let h = with_quick(vec![]).await;
    async fn asks(h: &Harness, why: &str, answers: &str) {
        let f = ask(h, None, "What is a call?", Reply::Text(vec!["A."])).await;
        assert_eq!(last_sent(h).0, answers, "{}", why);
        assert_eq!(f[0]["type"] == "quick_model", answers == QUICK, "{}", why);
    }
    asks(&h, "as it was added", QUICK).await;
    for (why, change, back) in [
        ("switched off", "enabled = 0", "enabled = 1"),
        ("never tested", "last_test_ok = NULL", "last_test_ok = 1"),
        ("its test failed", "last_test_ok = 0", "last_test_ok = 1"),
        (
            "another address",
            "base_url = 'https://example.com/v1'",
            "base_url = NULL",
        ),
        (
            "another provider",
            "provider_kind = 'openrouter'",
            "provider_kind = 'openai'",
        ),
        (
            "not a quick one",
            "model_name = 'gpt-fake-2'",
            "model_name = 'gpt-fake-mini'",
        ),
    ] {
        let set = |to: &str| format!("UPDATE ag_provider_model SET {to} WHERE id = 8");
        sql(&h, &set(change));
        asks(&h, why, CHOSEN).await;
        sql(&h, &set(back));
        asks(&h, "put back", QUICK).await;
    }
    switch(&h, false);
    asks(&h, "the setting is off", CHOSEN).await;
    switch(&h, true);
    let [chosen, _] = models(&h);
    h.ctx()
        .agent
        .set_resolver(Arc::new(FakeModels(vec![chosen])));
    asks(&h, "it cannot be used", CHOSEN).await;
}

/// The web's `test_the_summary_is_written_by_the_quick_row` and
/// `test_a_summary_the_quick_row_may_not_fit_is_written_by_the_chosen_model`.
#[tokio::test]
async fn it_writes_the_summary_of_a_chat_when_it_has_the_room() {
    let h = with_quick(vec![]).await;
    let mut conv = None;
    for (window, writes) in [(Some(128_000), QUICK), (Some(100), CHOSEN), (None, CHOSEN)] {
        for question in ["Buy a call, or wait?", "Sell a put, or wait?"] {
            let f = ask(&h, conv, question, Reply::Text(vec!["Wait."])).await;
            let start = f.iter().find(|f| f["type"] == "start").unwrap();
            conv = start["conversation_id"].as_i64();
        }
        let [chosen, mut quick] = models(&h);
        quick.context_window = window;
        h.ctx()
            .agent
            .set_resolver(Arc::new(FakeModels(vec![chosen, quick])));
        h.fake.push(Reply::Text(vec!["The operator waits."]));
        let path = format!("/agent/api/conversations/{}/compact", conv.unwrap());
        let (s, v) = h.json("POST", &path, Some(json!({}))).await;
        assert_eq!(s, StatusCode::OK, "{}", v);
        let sent = h.fake.sent();
        let last = sent.last().unwrap();
        assert!(last.get("tools").is_none(), "a summary, not an answer");
        assert_eq!(last["model"], writes, "{:?}", window);
    }
}
