//! Each answer is its own bot's, on every way into a chat: what it is told,
//! the model, the tools, whether it may place orders and where they go.

use super::live::{chat_of, idle};
use super::model::{asked, own_model, registered};
use super::*;
use crate::agent::bots::service::UNREADABLE;
use crate::agent::conversations::TRADING_PANEL_BOT;
use crate::agent::settings;
use crate::agent::tools::testkit::{map, Kit};
use crate::brokers::mock::{MockBroker, MockCall};

/// An OpenAlgo with a broker that is Live, where the Agent may trade.
pub(crate) struct Live {
    pub h: Harness,
    pub mock: Arc<MockBroker>,
}

pub(crate) async fn live(script: Vec<Reply>) -> Live {
    let kit = Kit::new();
    kit.analyzer(false);
    kit.price("SBIN", "NSE", 800.0);
    let on = json!({"trading_enabled": true, "voice_trading_enabled": true});
    settings::update(kit.app(), &map(on)).unwrap();
    Live {
        mock: kit.mock.clone(),
        h: signed_in(kit.t, script).await,
    }
}

impl Live {
    /// Orders, and reads of the account, that reached the broker.
    pub fn at_the_broker(&self) -> Vec<MockCall> {
        self.mock
            .calls()
            .into_iter()
            .filter(|c| !matches!(c, MockCall::Quote(_) | MockCall::MultiQuotes(_)))
            .collect()
    }
}

pub(super) fn sbin() -> Reply {
    Reply::Calls(vec![(
        "c9",
        "place_order",
        r#"{"symbol":"SBIN","exchange":"NSE","action":"BUY","quantity":1,"product":"MIS"}"#.into(),
    )])
}

pub(super) fn said(words: &'static str) -> Reply {
    Reply::Text(vec![words])
}

pub(super) async fn made(h: &Harness, fields: Value) -> i64 {
    let (s, v) = h.json("POST", "/agent/api/bots", Some(fields)).await;
    assert_eq!(s, StatusCode::CREATED, "{}", v);
    v["data"]["id"].as_i64().unwrap()
}

pub(super) async fn change(h: &Harness, bot: impl std::fmt::Display, fields: Value) {
    let path = format!("/agent/api/bots/{}", bot);
    let (s, v) = h.json("PATCH", &path, Some(fields)).await;
    assert_eq!(s, StatusCode::OK, "{}", v);
}

/// Ask, and read the whole answer; the chat and its frames.
pub(super) async fn ask(h: &Harness, mut body: Value) -> (i64, Vec<Value>) {
    body["message"] = json!("buy 1 SBIN");
    body["trading_enabled"] = json!(true);
    let (s, f, raw) = h.chat("/agent/api/chat/stream", body).await;
    assert_eq!(s, StatusCode::OK, "{}", raw);
    idle(h).await;
    (f[0]["conversation_id"].as_i64().unwrap(), f)
}

/// The approval of what the last frame of `f` waits for.
pub(super) fn approval(f: &[Value]) -> Value {
    let confirm = f.last().unwrap();
    assert_eq!(confirm["type"], "confirm", "{:?}", f);
    json!({"run_id": confirm["run_id"], "conversation_id": f[0]["conversation_id"],
        "trading_enabled": true, "decisions": {"c9": true}})
}

async fn approve(h: &Harness, f: &[Value]) -> Vec<Value> {
    let (s, after, raw) = h.chat("/agent/api/chat/confirm", approval(f)).await;
    assert_eq!(s, StatusCode::OK, "{}", raw);
    idle(h).await;
    after
}

/// The names of the tools the model was given for its `n`th request.
pub(super) fn tools_of(h: &Harness, n: usize) -> Vec<String> {
    let sent = h.fake.sent();
    let tools = sent[n]["tools"].as_array().cloned().unwrap_or_default();
    tools
        .iter()
        .map(|t| t["function"]["name"].as_str().unwrap().to_string())
        .collect()
}

pub(super) fn prompt_of(h: &Harness, n: usize) -> String {
    let sent = h.fake.sent();
    sent[n]["messages"][0]["content"]
        .as_str()
        .unwrap()
        .to_string()
}

/// The orders the sandbox has.
pub(super) async fn in_the_sandbox(h: &Harness) -> usize {
    let book = h.ctx().sandbox.orderbook().await;
    book.unwrap_or_else(|e| panic!("{}", e.message))
        .data
        .orders
        .len()
}

fn set(h: &Harness, settings: Value) {
    settings::update(h.ctx(), &map(settings)).unwrap();
}

#[tokio::test]
async fn an_answer_has_its_bots_name_job_instructions_and_effort() {
    let h = harness(vec![said("Hi."), said("Hi."), said("Hi.")]).await;
    let mut model = fake_model(&h.fake.endpoint(), genai::adapter::AdapterKind::OpenAI);
    model.capabilities.reasoning = true;
    h.ctx().agent.set_resolver(Arc::new(FakeResolver(model)));
    set(&h, json!({"system_prompt": "ANSWER IN HINDI."}));
    let bot = made(
        &h,
        json!({"name": "Desk", "description": "Watches SBIN",
            "instructions": "Name the exchange.", "reasoning_effort": "high"}),
    )
    .await;
    let (chat, _) = ask(&h, json!({"bot_id": bot})).await;
    // The trader's own instructions for the Agent hold for every bot, and
    // the bot's are added to them.
    let prompt = prompt_of(&h, 0);
    let own = prompt.find("ANSWER IN HINDI.").unwrap();
    let section = prompt
        .find("YOU ARE DESK\nYour name is Desk.\nYour job: Watches SBIN\n\nName the exchange.")
        .unwrap();
    assert!(own < section, "{}", prompt);
    assert_eq!(h.fake.sent()[0]["reasoning_effort"], "high");
    // A spoken question in its chat is answered by it too.
    let spoken = json!({"conversation_id": chat, "surface": "voice", "reasoning_effort": "low"});
    ask(&h, spoken).await;
    assert!(prompt_of(&h, 1).contains("YOU ARE DESK"));
    assert_eq!(
        h.fake.sent()[1]["reasoning_effort"],
        "low",
        "named, so it wins"
    );
    // The built-in bot has no section until the trader gives it something
    // to say: what it is told is what it was told before there were bots.
    ask(&h, json!({})).await;
    let shipped = prompt_of(&h, 2);
    assert!(shipped.contains("ANSWER IN HINDI.") && !shipped.contains("Your name is"));
}

#[tokio::test]
async fn an_answer_runs_on_its_bots_model_and_effort_unless_another_is_named() {
    let (h, ids) = asked(vec![said("1"), said("2"), said("3"), said("4"), said("5")]).await;
    let (own, other) = (registered(&h, "own", true), registered(&h, "other", true));
    let bot = made(&h, json!({"name": "Desk", "model_id": own})).await;
    // The chat page names the bot's model on its first question: the chat
    // follows its bot all the same.
    let (chat, _) = ask(&h, json!({"bot_id": bot, "model_id": own})).await;
    assert_eq!(own_model(&h, chat).await, Value::Null);
    change(&h, bot, json!({"model_id": other})).await;
    ask(&h, json!({"conversation_id": chat})).await;
    ask(&h, json!({"conversation_id": chat, "model_id": own})).await;
    change(&h, bot, json!({"model_id": null})).await;
    ask(&h, json!({"conversation_id": chat})).await;
    // One opened with another model keeps it.
    let (kept, _) = ask(&h, json!({"bot_id": bot, "model_id": other})).await;
    assert_eq!(own_model(&h, kept).await, json!(other));
    assert_eq!(
        *ids.lock().unwrap(),
        [Some(own), Some(other), Some(own), None, Some(other)]
    );
}

#[tokio::test]
async fn a_bot_has_the_tools_it_was_given_and_no_others() {
    let live = live(vec![said("1"), said("2"), said("3")]).await;
    let h = &live.h;
    let bot = made(
        h,
        json!({"name": "Desk", "may_trade": true, "toolkits": ["market"]}),
    )
    .await;
    let (chat, _) = ask(h, json!({"bot_id": bot, "web_search": true})).await;
    let given = tools_of(h, 0);
    assert!(given.contains(&"get_quote".to_string()), "{:?}", given);
    // Its trading switch decides the order tools, not the list. What draws
    // only what it read, and what names a switch that is off, every bot has.
    for always in ["place_order", "show_data", "show_setting"] {
        assert!(given.contains(&always.to_string()), "{}", always);
    }
    let told = prompt_of(h, 0);
    assert!(
        told.contains("the account tools [bot_account]")
            && told.contains("in this bot's settings, Tools"),
        "{}",
        told
    );
    for other in [
        "get_funds",
        "web_search",
        "list_mcp_tools",
        "plot_price_chart",
    ] {
        assert!(!given.contains(&other.to_string()), "{}", other);
    }
    // The next answer reads the bot again.
    change(h, bot, json!({"toolkits": ["account"]})).await;
    ask(h, json!({"conversation_id": chat, "web_search": true})).await;
    let given = tools_of(h, 1);
    assert!(given.contains(&"get_funds".to_string()), "{:?}", given);
    assert!(!given.contains(&"get_quote".to_string()), "{:?}", given);
    // Every tool again, for the built-in bot as it ships.
    ask(h, json!({"web_search": true})).await;
    let given = tools_of(h, 2);
    for every in ["get_quote", "get_funds", "web_search", "place_order"] {
        assert!(given.contains(&every.to_string()), "{}", every);
    }
}

/// A bot is made with trading off, and has no order tool on any way into
/// its chat, whatever the page asks for.
#[tokio::test]
async fn a_bot_that_may_not_trade_has_no_order_tool_on_any_way_in() {
    let live = live(vec![said("1"), said("2"), said("3"), said("4")]).await;
    let h = &live.h;
    let bot = made(h, json!({"name": "Desk"})).await;
    let (chat, _) = ask(h, json!({"bot_id": bot})).await;
    ask(h, json!({"conversation_id": chat, "surface": "voice"})).await;
    // The chart's Assistant is the built-in bot.
    change(h, "builtin", json!({"may_trade": false})).await;
    ask(h, json!({"surface": "chart"})).await;
    for n in 0..3 {
        let given = tools_of(h, n);
        assert!(
            !given
                .iter()
                .any(|t| t.ends_with("_order") || t.starts_with("close_")),
            "{}: {:?}",
            n,
            given
        );
        // And it can say which switch is off; a spoken answer has no card.
        let tag = if n == 1 { "" } else { " [bot_trading]" };
        let named = format!("\"May place orders\"{} in this bot's settings", tag);
        assert!(prompt_of(h, n).contains(&named), "{}", n);
        assert_eq!(given.contains(&"show_setting".to_string()), n != 1);
    }
    change(h, "builtin", json!({"may_trade": true})).await;
    ask(h, json!({"surface": "chart"})).await;
    assert!(tools_of(h, 3).contains(&"place_order".to_string()));
    assert!(!prompt_of(h, 3).contains("May place orders"));
}

/// The trader turned the bot's trading off while its order waited: the
/// approval places nothing, at the broker or in the sandbox.
#[tokio::test]
async fn an_approval_after_trading_was_turned_off_places_nothing() {
    let live = live(vec![sbin(), said("It was not placed.")]).await;
    let h = &live.h;
    let bot = made(h, json!({"name": "Desk", "may_trade": true})).await;
    let (_, waiting) = ask(h, json!({"bot_id": bot})).await;
    change(h, bot, json!({"may_trade": false})).await;
    approve(h, &waiting).await;
    assert_eq!(live.at_the_broker(), []);
    assert_eq!(in_the_sandbox(h).await, 0);
}

/// Where an approved order goes, by what the bot's switch said when it was
/// asked for and what it says at the approval. The sandbox wins: an order
/// shown as a sandbox order never reaches the broker later, and one of a
/// bot moved to the sandbox does not reach it either.
#[tokio::test]
async fn an_approved_order_goes_to_the_sandbox_when_its_bot_trades_there_or_did() {
    for (asked_there, answered_there) in [(true, true), (true, false), (false, true)] {
        let live = live(vec![sbin(), said("Placed.")]).await;
        let h = &live.h;
        let bot = made(
            h,
            json!({"name": "Desk", "may_trade": true, "paper": asked_there}),
        )
        .await;
        let (chat, waiting) = ask(h, json!({"bot_id": bot})).await;
        let case = (asked_there, answered_there);
        let told = prompt_of(h, 0).contains("This bot trades in the sandbox.");
        assert_eq!(told, asked_there, "{:?}", case);
        // The card says where the order goes, in the stream and when the
        // chat is opened again.
        let kept = chat_of(h, chat).await["messages"][1]["notices"].clone();
        let card = |c: &Value| c["type"] == "confirm" && c["paper"] == json!(true);
        assert_eq!(card(waiting.last().unwrap()), asked_there, "{:?}", case);
        let stored = kept.as_array().unwrap().iter().any(card);
        assert_eq!(stored, asked_there, "{:?}: {}", case, kept);
        change(h, bot, json!({"paper": answered_there})).await;
        let after = approve(h, &waiting).await;
        assert_eq!(live.at_the_broker(), [], "{:?}", case);
        assert_eq!(in_the_sandbox(h).await, 1, "{:?}: {:?}", case, after);
    }
}

/// No approval level loosens an order: with the bot and the chat at Full
/// access every order tool still waits for the trader, and says so.
#[tokio::test]
async fn every_order_waits_for_the_trader_at_full_access() {
    const OF_SBIN: &str = r#"{"symbol":"SBIN","exchange":"NSE","action":"BUY","quantity":1,"position_size":1,"product":"MIS","price_type":"LIMIT","price":1,"order_id":"1"}"#;
    for (tool, fields) in [
        (
            "place_order",
            vec!["symbol", "exchange", "action", "quantity", "product"],
        ),
        (
            "place_smart_order",
            vec![
                "symbol",
                "exchange",
                "action",
                "quantity",
                "position_size",
                "product",
            ],
        ),
        (
            "modify_order",
            vec![
                "order_id",
                "symbol",
                "exchange",
                "action",
                "product",
                "price_type",
                "price",
                "quantity",
            ],
        ),
        ("cancel_order", vec!["order_id"]),
        ("cancel_all_orders", vec![]),
        ("close_position", vec!["symbol", "exchange", "product"]),
        ("close_all_positions", vec![]),
    ] {
        let mut args: Map<String, Value> = serde_json::from_str(OF_SBIN).unwrap();
        args.retain(|name, _| fields.contains(&name.as_str()));
        let order = Reply::Calls(vec![("c9", tool, Value::Object(args).to_string())]);
        let live = live(vec![said("Hi."), order]).await;
        let h = &live.h;
        let bot = made(h, json!({"name": "Desk", "may_trade": true})).await;
        let (chat, _) = ask(h, json!({"bot_id": bot})).await;
        for path in [
            format!("bots/{}", bot),
            format!("conversations/{}/level", chat),
        ] {
            let path = format!("/agent/api/commands/{}", path);
            let (s, v) = h.json("PUT", &path, Some(json!({"level": "full"}))).await;
            assert_eq!(s, StatusCode::OK, "{}", v);
        }
        let (_, waiting) = ask(h, json!({"conversation_id": chat})).await;
        let card = waiting.last().unwrap();
        assert_eq!(
            (&card["type"], &card["level"]),
            (&json!("confirm"), &json!("Full access")),
            "{}: {:?}",
            tool,
            waiting
        );
        assert_eq!(card["requirements"][0]["tool_name"], tool);
        assert_eq!(live.at_the_broker(), [], "{}", tool);
        assert_eq!(in_the_sandbox(h).await, 0, "{}", tool);
    }
}

/// What the tests above would show if the switch did nothing: a Live bot's
/// approved order goes to the broker.
#[tokio::test]
async fn an_approved_order_of_a_live_bot_goes_to_the_broker() {
    let live = live(vec![sbin(), said("Placed.")]).await;
    let h = &live.h;
    let bot = made(h, json!({"name": "Desk", "may_trade": true})).await;
    let (_, waiting) = ask(h, json!({"bot_id": bot})).await;
    assert!(prompt_of(h, 0).contains("Analyzer mode is off."));
    approve(h, &waiting).await;
    let placed = live.at_the_broker();
    assert!(
        placed.iter().any(|c| matches!(c, MockCall::PlaceOrder(_))),
        "{:?}",
        placed
    );
    assert_eq!(in_the_sandbox(h).await, 0);
}

/// Deleting the bot gives its chat to the built-in one, which trades, and
/// Live: what waited there is no longer approved, whatever the bot could do
/// when it asked or when it was deleted. The chat's next question is the
/// built-in bot's.
#[tokio::test]
async fn an_order_of_a_deleted_bot_is_not_placed() {
    for changed in [
        json!({}),
        json!({"paper": true}),
        json!({"may_trade": false}),
    ] {
        let live = live(vec![sbin(), said("Hi.")]).await;
        let h = &live.h;
        let bot = made(h, json!({"name": "Desk", "may_trade": true})).await;
        let (chat, waiting) = ask(h, json!({"bot_id": bot})).await;
        change(h, bot, changed.clone()).await;
        let path = format!("/agent/api/bots/{}", bot);
        let (s, _) = h.json("DELETE", &path, None).await;
        assert_eq!(s, StatusCode::OK);
        assert_eq!(chat_of(h, chat).await["open_requests"], json!([]));
        let confirm = Some(approval(&waiting));
        let (s, v) = h.json("POST", "/agent/api/chat/confirm", confirm).await;
        assert_eq!(s, StatusCode::CONFLICT, "{}: {}", changed, v);
        assert_eq!(live.at_the_broker(), [], "{}", changed);
        assert_eq!(in_the_sandbox(h).await, 0, "{}", changed);
        ask(h, json!({"conversation_id": chat})).await;
        let next = prompt_of(h, 1);
        assert!(next.contains("Analyzer mode is off.") && !next.contains("YOU ARE DESK"));
    }
}

/// An answer still written while its bot is deleted can ask for an order in
/// what is the built-in bot's chat by then.
#[tokio::test]
async fn an_order_is_not_placed_in_a_chat_that_became_another_bots() {
    let live = live(vec![sbin()]).await;
    let h = &live.h;
    let bot = made(h, json!({"name": "Desk", "may_trade": true})).await;
    let (chat, waiting) = ask(h, json!({"bot_id": bot})).await;
    let conn = h.ctx().sqlite.conn().unwrap();
    let moved = conn.execute(
        "UPDATE ag_conversation SET bot_id = NULL WHERE id = ?1",
        [chat],
    );
    assert_eq!(moved.unwrap(), 1);
    drop(conn);
    let confirm = Some(approval(&waiting));
    let (s, v) = h.json("POST", "/agent/api/chat/confirm", confirm).await;
    assert_eq!(s, StatusCode::CONFLICT, "{}", v);
    assert_eq!((live.at_the_broker(), in_the_sandbox(h).await), (vec![], 0));
}

/// The card of a smart order shows what the order will do from the position
/// it will find: the sandbox's for a bot that trades there.
#[tokio::test]
async fn a_smart_orders_card_reads_the_position_its_bot_trades_from() {
    const SMART: &str = r#"{"symbol":"SBIN","exchange":"NSE","action":"BUY","quantity":0,"position_size":5,"product":"MIS"}"#;
    for paper in [true, false] {
        let smart = Reply::Calls(vec![("c9", "place_smart_order", SMART.into())]);
        let live = live(vec![smart]).await;
        let h = &live.h;
        let bot = made(
            h,
            json!({"name": "Desk", "may_trade": true, "paper": paper}),
        )
        .await;
        let (_, waiting) = ask(h, json!({"bot_id": bot})).await;
        let run = waiting.last().unwrap()["run_id"].as_str().unwrap();
        let path = format!(
            "/agent/api/orders/preview?run_id={}&symbol=SBIN&exchange=NSE&product=MIS&position_size=5&quantity=0&action=BUY",
            run
        );
        let (s, v) = h.json("GET", &path, None).await;
        assert_eq!(
            (s, &v["data"]["held"]),
            (StatusCode::OK, &json!(0)),
            "{}",
            v
        );
        assert_eq!(live.at_the_broker().is_empty(), paper, "{}", paper);
    }
}

#[tokio::test]
async fn an_archived_bot_answers_nothing_until_it_is_restored() {
    let live = live(vec![sbin(), said("Placed.")]).await;
    let h = &live.h;
    let bot = made(h, json!({"name": "Desk", "may_trade": true})).await;
    let (chat, waiting) = ask(h, json!({"bot_id": bot})).await;
    change(h, bot, json!({"archived": true})).await;
    let why = "Desk is archived. Restore it from Archived bots in the sidebar to chat with it.";
    for (path, body) in [
        (
            "/agent/api/chat/stream",
            json!({"message": "hi", "conversation_id": chat}),
        ),
        (
            "/agent/api/chat/stream",
            json!({"message": "hi", "conversation_id": chat, "surface": "voice"}),
        ),
        (
            "/agent/api/chat/stream",
            json!({"message": "hi", "bot_id": bot}),
        ),
        ("/agent/api/conversations", json!({"bot_id": bot})),
        ("/agent/api/chat/confirm", approval(&waiting)),
    ] {
        let (s, v) = h.json("POST", path, Some(body.clone())).await;
        assert_eq!(s, StatusCode::CONFLICT, "{} {}", path, body);
        assert_eq!((&v["message"], &v["kind"]), (&json!(why), &json!("config")));
    }
    assert_eq!(live.at_the_broker(), []);
    let (_, chats) = h.json("GET", "/agent/api/conversations", None).await;
    assert_eq!(
        chats["data"].as_array().unwrap().len(),
        1,
        "none was opened"
    );
    // Its chats are still read, and the card is still there when it is back.
    let (s, v) = h
        .json("GET", &format!("/agent/api/conversations/{}", chat), None)
        .await;
    assert_eq!(
        (s, v["open_requests"].as_array().unwrap().len()),
        (StatusCode::OK, 1)
    );
    change(h, bot, json!({"archived": false})).await;
    approve(h, &waiting).await;
    let placed = live.at_the_broker();
    assert!(
        placed.iter().any(|c| matches!(c, MockCall::PlaceOrder(_))),
        "{:?}",
        placed
    );
}

/// A chat whose bot is not there, or cannot be read, runs as nobody: never
/// as the built-in bot, which may have every tool and trade.
#[tokio::test]
async fn a_chat_whose_bot_cannot_be_read_does_not_answer() {
    for broken in [
        "DELETE FROM ag_bot",
        "UPDATE ag_bot SET toolkits = 'not a list'",
    ] {
        let live = live(vec![sbin()]).await;
        let h = &live.h;
        let bot = made(h, json!({"name": "Desk", "may_trade": true})).await;
        let (chat, waiting) = ask(h, json!({"bot_id": bot})).await;
        h.ctx().sqlite.conn().unwrap().execute(broken, []).unwrap();
        for (path, body) in [
            (
                "/agent/api/chat/stream",
                json!({"message": "hi", "conversation_id": chat}),
            ),
            ("/agent/api/chat/confirm", approval(&waiting)),
        ] {
            let (s, v) = h.json("POST", path, Some(body)).await;
            assert_eq!(
                (s, &v["message"]),
                (StatusCode::SERVICE_UNAVAILABLE, &json!(UNREADABLE)),
                "{} {}",
                broken,
                path
            );
        }
        assert_eq!((h.fake.sent().len(), live.at_the_broker().len()), (1, 0));
    }
}

/// The Assistant beside the chart is the built-in bot: it does not take a
/// bot, and does not ask or approve in another bot's chat.
#[tokio::test]
async fn the_charts_assistant_stays_out_of_other_bots_chats() {
    let live = live(vec![sbin(), said("Hi.")]).await;
    let h = &live.h;
    let bot = made(h, json!({"name": "Desk", "may_trade": true})).await;
    let (chat, waiting) = ask(h, json!({"bot_id": bot})).await;
    let mut beside = approval(&waiting);
    beside["surface"] = json!("chart");
    for (path, body) in [
        (
            "/agent/api/chat/stream",
            json!({"message": "hi", "conversation_id": chat, "surface": "chart"}),
        ),
        ("/agent/api/chat/confirm", beside),
        (
            "/agent/api/conversations",
            json!({"surface": "chart", "bot_id": bot}),
        ),
    ] {
        let (s, v) = h.json("POST", path, Some(body)).await;
        assert_eq!(
            (s, &v["message"]),
            (StatusCode::BAD_REQUEST, &json!(TRADING_PANEL_BOT)),
            "{}",
            path
        );
    }
    assert_eq!(live.at_the_broker(), []);
    let (own, _) = ask(h, json!({"surface": "chart", "bot_id": bot})).await;
    let (_, v) = h
        .json("GET", &format!("/agent/api/conversations/{}", own), None)
        .await;
    assert_eq!(v["data"]["bot_id"], Value::Null);
}

/// A question spoken in a bot's new chat is that bot's. The first spoken
/// line opens the chat, so it has to name the bot too; a bot that cannot
/// have it leaves no chat, and the question after it is refused.
#[tokio::test]
async fn a_chat_opened_by_voice_is_the_bots_it_was_opened_for() {
    let live = live(vec![said("1"), said("2")]).await;
    let h = &live.h;
    let bot = made(h, json!({"name": "Desk"})).await;
    let spoken = |bot: Value| async move {
        let line = json!({"role": "trader", "text": "buy one SBIN", "bot_id": bot});
        let (s, v) = h
            .json("POST", "/agent/api/voice/transcript", Some(line))
            .await;
        assert_eq!(s, StatusCode::OK, "{}", v);
        v["data"]["conversation_id"].clone()
    };
    let opened = spoken(json!(bot)).await;
    ask(h, json!({"conversation_id": opened, "surface": "voice"})).await;
    // Or the question is there first.
    ask(h, json!({"bot_id": bot, "surface": "voice"})).await;
    for n in 0..2 {
        assert!(
            !tools_of(h, n).contains(&"place_order".to_string()),
            "{}",
            n
        );
        assert!(prompt_of(h, n).contains("Desk"), "{}", n);
    }
    change(h, bot, json!({"archived": true})).await;
    for nobody in [json!(bot), json!(99), json!("Desk")] {
        assert_eq!(spoken(nobody.clone()).await, Value::Null);
        let ask = json!({"message": "buy one SBIN", "bot_id": nobody, "surface": "voice"});
        let (s, _) = h.json("POST", "/agent/api/chat/stream", Some(ask)).await;
        assert!(s.is_client_error(), "{}: {}", nobody, s);
    }
    assert_eq!(h.fake.sent().len(), 2);
}

#[tokio::test]
async fn a_new_chat_names_a_bot_that_exists() {
    let h = harness(vec![]).await;
    for (named, status, message) in [
        (json!(99), 404, "Bot not found"),
        (
            json!("1"),
            400,
            "bot_id must be a bot's id, or null for the built-in bot",
        ),
        (
            json!(true),
            400,
            "bot_id must be a bot's id, or null for the built-in bot",
        ),
    ] {
        for path in ["/agent/api/chat/stream", "/agent/api/conversations"] {
            let body = json!({"message": "hi", "bot_id": named});
            let (s, v) = h.json("POST", path, Some(body)).await;
            assert_eq!(
                (s.as_u16(), v["message"].as_str()),
                (status, Some(message)),
                "{} {}",
                path,
                named
            );
        }
    }
    let (_, v) = h.json("GET", "/agent/api/conversations", None).await;
    assert_eq!(v["data"], json!([]), "none was opened");
}
