//! The Agent's order tools end to end: through the real `/api/v1`
//! handlers in process, the sandbox, Semi-Auto, the mock broker, the
//! persisted risk counters, the kill switch and the audit trail, as a run
//! calls them after the trader approved.

use crate::api_v1_support::H;
use openalgo_desktop_lib::agent::contract::tool::{
    AgentTool, Capabilities, Surface, ToolCtx, ToolOutcome, TurnResults,
};
use openalgo_desktop_lib::agent::contract::viz::VizSink;
use openalgo_desktop_lib::agent::run::failures;
use openalgo_desktop_lib::agent::safety::audit::{self, Filter, Listing};
use openalgo_desktop_lib::agent::safety::kill_switch;
use openalgo_desktop_lib::agent::tools::orders;
use openalgo_desktop_lib::brokers::mock::{AfterSend, MockCall, PlaceGate};
use openalgo_desktop_lib::security::Secret;
use openalgo_desktop_lib::services::apikey_service::ApiKeyService;
use serde_json::{json, Value};
use std::sync::Arc;
use tokio_util::sync::CancellationToken;

/// The trader's Agent settings, as rows (the config part owns the table;
/// it is created here when that part is not in this build).
pub(crate) fn settings(h: &H, pairs: &[(&str, &str)]) {
    let c = h.ctx.sqlite.conn().unwrap();
    c.execute_batch("CREATE TABLE IF NOT EXISTS ag_setting (key TEXT PRIMARY KEY, value TEXT)")
        .unwrap();
    for (k, v) in pairs {
        c.execute(
            "INSERT INTO ag_setting (key, value) VALUES (?1, ?2)
             ON CONFLICT (key) DO UPDATE SET value = excluded.value",
            [k, v],
        )
        .unwrap();
    }
}

fn trading(h: &H) {
    settings(h, &[("trading_enabled", "true")]);
}

/// A run of the chat `session`, whose calls the trader approves now.
pub(crate) fn run(h: &H, session: &str) -> ToolCtx {
    ToolCtx {
        app: h.ctx.clone(),
        surface: Surface::Chat,
        chat_app: false,
        among_others: false,
        conversation_id: Some(1),
        run_id: format!("run-{}", session),
        session_id: session.into(),
        approved_at: h.ctx.now(),
        user_id: "trader".into(),
        api_key: Secret::new(h.key.clone()),
        caps: Capabilities {
            trading_enabled: true,
            ..Default::default()
        },
        scope: Default::default(),
        switches_off: Vec::new(),
        analyzer_mode: false,
        operator_message: Default::default(),
        operator_history: String::new(),
        chart_context: None,
        viz: VizSink::new(),
        results: TurnResults::new(),
        pages: Default::default(),
        outside: Default::default(),
        unattended: None,
        alone: None,
        cancel: CancellationToken::new(),
    }
}

fn tool(ctx: &ToolCtx, name: &str) -> Arc<dyn AgentTool> {
    (orders::GROUP.build)(ctx)
        .into_iter()
        .find(|t| t.spec().name == name)
        .unwrap()
}

async fn answer(ctx: &ToolCtx, name: &str, args: Value) -> ToolOutcome {
    let args = args.as_object().cloned().unwrap();
    tool(ctx, name).call(ctx, args).await
}

/// What the model reads: the JSON inside the `<tool_result>` block. What the
/// trader reads of it, the step's mark, says the same.
pub(crate) async fn call(ctx: &ToolCtx, name: &str, args: Value) -> Value {
    let outcome = answer(ctx, name, args).await;
    let ended = failures::ended(&outcome);
    match outcome {
        ToolOutcome::Ok(text) => {
            let start = text.find('\n').unwrap();
            let end = text.rfind('\n').unwrap();
            let out: Value = serde_json::from_str(&text[start + 1..end]).unwrap();
            let unclear = out["status"] == "unknown";
            assert_eq!(
                (ended.failed, ended.unclear),
                (out["ok"] == false && !unclear, unclear),
                "{}",
                text
            );
            out
        }
        ToolOutcome::Retry(text) => json!({"retry": text}),
    }
}

pub(crate) fn buy(symbol: &str) -> Value {
    json!({"symbol": symbol, "exchange": "NSE", "action": "BUY", "quantity": 1, "product": "MIS"})
}

fn placed(h: &H) -> usize {
    h.mock
        .calls()
        .iter()
        .filter(|c| matches!(c, MockCall::PlaceOrder(_)))
        .count()
}

pub(crate) async fn trail(h: &H) -> Vec<Value> {
    let f = Filter {
        limit: 500,
        ..Filter::default()
    };
    match audit::list(&h.ctx, "trader", f).await.unwrap() {
        Listing::Rows(r) => r,
        Listing::NotYours => panic!(),
    }
}

/// X-037: with analyzer mode on, an approved order goes to the sandbox and
/// the reply says so; nothing reaches the broker. The audit pair is
/// written and linked, and no credential reaches either row.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_approved_order_in_analyzer_mode_goes_to_the_sandbox() {
    let h = H::new().await;
    trading(&h);
    h.analyze(true);
    let out = call(&run(&h, "s1"), "place_order", buy("SBIN")).await;
    assert_eq!(out["ok"], true, "{}", out);
    assert_eq!(out["status"], "success");
    assert_eq!(out["response"]["mode"], "analyze", "{}", out);
    assert_eq!(out["order"]["strategy"], "OpenAlgo Agent");
    assert_eq!(out["risk"]["code"], "ok");
    let ids = out["order_ids"].as_array().unwrap().clone();
    assert_eq!(ids.len(), 1, "{}", out);
    assert_eq!(placed(&h), 0, "nothing reached the broker");
    let rows = trail(&h).await;
    let (result, attempt) = (&rows[0], &rows[1]);
    assert_eq!(
        (attempt["phase"].as_str(), result["phase"].as_str()),
        (Some("attempt"), Some("result"))
    );
    assert_eq!(result["attempt_id"], attempt["id"]);
    assert_eq!(result["ok"], true);
    assert_eq!(result["risk_verdict"], "ok");
    assert_eq!(result["order_ids"], json!(ids));
    assert_eq!(attempt["args"]["symbol"], "SBIN");
    assert!(!serde_json::to_string(&rows).unwrap().contains(&h.key));
    assert_eq!(ran_in_the_sandbox(&h), [Some(true), Some(true)]);
    h.shutdown().await;
}

/// What each row of the trail says of where its call ran, oldest first.
pub(crate) fn ran_in_the_sandbox(h: &H) -> Vec<Option<bool>> {
    let logs = h.ctx.logs.conn().unwrap();
    let mut rows = logs
        .prepare("SELECT paper FROM ag_audit ORDER BY id")
        .unwrap();
    let said = rows.query_map([], |r| r.get(0)).unwrap();
    said.collect::<Result<_, _>>().unwrap()
}

/// X-035, X-036 (decision 14): in Semi-Auto an approved new order waits in
/// the Action Center, and modify, cancel, cancel all and close all are
/// refused with the platform's own sentence.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn semi_auto_queues_new_orders_and_refuses_the_rest() {
    let h = H::new().await;
    settings(
        &h,
        &[
            ("trading_enabled", "true"),
            ("allow_bulk_destructive", "true"),
        ],
    );
    h.analyze(false);
    ApiKeyService::set_order_mode(&h.ctx, "semi_auto").unwrap();
    let ctx = run(&h, "semi");
    let out = call(&ctx, "place_order", buy("SBIN")).await;
    assert_eq!(out["ok"], true, "{}", out);
    assert_eq!(
        out["response"]["message"],
        "Order queued for approval in Action Center"
    );
    assert_eq!(out["response"]["mode"], "semi_auto");
    assert!(out["response"]["pending_order_id"].is_i64(), "{}", out);
    assert_eq!(out["order_ids"], json!([]));
    assert_eq!(placed(&h), 0);
    held(&h, 50);
    let square_off = call(
        &ctx,
        "close_position",
        json!({"symbol": "SBIN", "exchange": "NSE", "product": "MIS"}),
    )
    .await;
    assert_eq!(square_off["ok"], true, "{}", square_off);
    assert_eq!(
        square_off["response"]["message"],
        "Order queued for approval in Action Center"
    );
    assert_eq!(placed(&h), 0, "a square-off waits in the Action Center too");
    working_order(&h, "A1");
    let modify = json!({"order_id": "A1", "symbol": "SBIN", "exchange": "NSE", "action": "BUY",
        "quantity": 1, "product": "MIS", "price_type": "LIMIT", "price": (sbin_ltp(&h) * 20.0).round() / 20.0});
    for (name, args, sentence) in [
        ("modify_order", modify, "Modify order operation is not allowed in Semi-Auto mode. Please switch to Auto mode to modify orders"),
        ("cancel_order", json!({"order_id": "A1"}), "Cancel order operation is not allowed in Semi-Auto mode. Please switch to Auto mode to cancel orders"),
        ("cancel_all_orders", json!({}), "Cancel all orders operation is not allowed in Semi-Auto mode. Please switch to Auto mode to cancel orders"),
        ("close_all_positions", json!({}), "Close position operation is not allowed in Semi-Auto mode. Please switch to Auto mode to close positions"),
    ] {
        let out = call(&ctx, name, args).await;
        assert_eq!((out["ok"].as_bool(), out["retry"].as_bool()), (Some(false), Some(false)), "{}: {}", name, out);
        let message = out["message"].as_str().unwrap();
        assert!(message.contains(sentence), "{}: {}", name, message);
        assert!(message.starts_with("The broker or the platform refused this request"), "{}", message);
    }
    h.shutdown().await;
}

/// Q-548: a refusal from the broker is reported, not retried, and gives
/// the claim back: the same order can be sent again at once.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_broker_refusal_gives_the_claim_back_and_says_why() {
    let h = H::new().await;
    trading(&h);
    h.analyze(false);
    h.mock
        .order_ids
        .lock()
        .push_back(Err("Invalid quantity".into()));
    let ctx = run(&h, "refused");
    let out = call(&ctx, "place_order", buy("SBIN")).await;
    assert_eq!(out["ok"], false, "{}", out);
    assert_eq!(out["status"], "error");
    assert_eq!(out["retry"], false);
    let message = out["message"].as_str().unwrap();
    assert!(message.contains("Invalid quantity"), "{}", message);
    assert!(
        !message.contains("call the tool again") && !message.contains("HTTP"),
        "{}",
        message
    );
    let again = call(&ctx, "place_order", buy("SBIN")).await;
    assert_eq!(again["ok"], true, "the claim was given back: {}", again);
    // The chat tells the trader in the broker's own words.
    h.mock
        .order_ids
        .lock()
        .push_back(Err("Invalid quantity".into()));
    let told = failures::ended(&answer(&ctx, "place_order", buy("INFY")).await);
    assert!(told.reason.unwrap().contains("Invalid quantity"));
    h.shutdown().await;
}

/// Q-735, Q-549: an order whose answer was lost after it reached the
/// broker is reported as unknown, never as failed or safe to resend, and
/// its claim is kept, so the identical order sent again at once is refused
/// as a duplicate instead of being placed twice.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_lost_answer_is_unknown_and_never_sent_twice() {
    let h = H::new().await;
    trading(&h);
    h.analyze(false);
    h.mock
        .after_send
        .lock()
        .push_back((AfterSend::Dropped, "open"));
    let ctx = run(&h, "lost");
    let out = call(&ctx, "place_order", buy("SBIN")).await;
    assert_eq!(out["status"], "unknown", "{}", out);
    assert_eq!(out["retry"], false);
    assert!(out["message"]
        .as_str()
        .unwrap()
        .contains("do NOT send it again"));
    let again = call(&ctx, "place_order", buy("SBIN")).await;
    assert_eq!(again["status"], "blocked", "{}", again);
    assert_eq!(again["code"], "duplicate_order");
    assert_eq!(placed(&h), 1, "the order reached the broker once");
    let rows = trail(&h).await;
    let unknown = rows
        .iter()
        .find(|r| r["response"]["status"] == "unknown")
        .unwrap();
    assert!(
        unknown["response"]["exception"]
            .as_str()
            .unwrap()
            .starts_with("Uncertain"),
        "{}",
        unknown
    );
    h.shutdown().await;
}

/// D-003 (Q-1036): the session order cap and the duplicate window survive
/// a restart; the web forgot both. The cap leaves room for one more order
/// in the second session, so its refusal can only be the window.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_session_cap_and_duplicate_window_survive_a_restart() {
    let h = H::new().await;
    settings(
        &h,
        &[("trading_enabled", "true"), ("max_orders_per_session", "2")],
    );
    h.analyze(true);
    let sized = |symbol: &str, quantity: i64| {
        let mut o = buy(symbol);
        o["quantity"] = json!(quantity);
        o
    };
    for q in [1, 2] {
        let out = call(&run(&h, "capped"), "place_order", sized("SBIN", q)).await;
        assert_eq!(out["ok"], true, "{}", out);
    }
    let out = call(&run(&h, "window"), "place_order", sized("RELIANCE", 1)).await;
    assert_eq!(out["ok"], true, "{}", out);
    let h = h.restart().await;
    h.analyze(true);
    let capped = call(&run(&h, "capped"), "place_order", sized("RELIANCE", 3)).await;
    assert_eq!(capped["code"], "session_cap_reached", "{}", capped);
    let repeated = call(&run(&h, "window"), "place_order", sized("RELIANCE", 1)).await;
    assert_eq!(repeated["code"], "duplicate_order", "{}", repeated);
    h.shutdown().await;
}

fn refused_from_another_chat(out: &Value) {
    assert_eq!(out["status"], "blocked", "{}", out);
    assert_eq!(out["code"], "duplicate_order", "{}", out);
    let message = out["message"].as_str().unwrap();
    assert!(
        message.contains("in another chat, inside the 10s duplicate window"),
        "{}",
        message
    );
}

/// openalgo#2621: the order one chat just sent is refused from another chat
/// for the same ten seconds, in Live and in the sandbox alike. Another
/// order, and the same one once the window has passed, go through.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_same_order_from_another_chat_is_refused_inside_the_window() {
    let h = H::new().await;
    trading(&h);
    for (analyzer, first, second) in [(false, "a", "b"), (true, "c", "d")] {
        h.analyze(analyzer);
        let out = call(&run(&h, first), "place_order", buy("SBIN")).await;
        assert_eq!(out["ok"], true, "{}", out);
        h.clock.advance(chrono::Duration::seconds(9));
        let again = call(&run(&h, second), "place_order", buy("SBIN")).await;
        refused_from_another_chat(&again);
        let other = call(&run(&h, second), "place_order", buy("RELIANCE")).await;
        assert_eq!(other["ok"], true, "{}", other);
        h.clock.advance(chrono::Duration::seconds(1));
        let later = call(&run(&h, second), "place_order", buy("SBIN")).await;
        assert_eq!(later["ok"], true, "{}", later);
        h.clock.advance(chrono::Duration::seconds(10));
    }
    assert_eq!(placed(&h), 3, "three Live orders, none of them twice");
    h.shutdown().await;
}

/// A sandbox order is not a Live one: trying an order in one chat does not
/// hold back the same Live order from another, nor the other way round.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_sandbox_order_does_not_hold_back_a_live_one_from_another_chat() {
    let h = H::new().await;
    trading(&h);
    h.analyze(true);
    let tried = call(&run(&h, "a"), "place_order", buy("SBIN")).await;
    assert_eq!(tried["ok"], true, "{}", tried);
    h.analyze(false);
    let live = call(&run(&h, "b"), "place_order", buy("SBIN")).await;
    assert_eq!(live["ok"], true, "{}", live);
    let (sandbox, live) = (Some(true), Some(false));
    assert_eq!(ran_in_the_sandbox(&h), [sandbox, sandbox, live, live]);
    h.analyze(true);
    let from_a_third = call(&run(&h, "c"), "place_order", buy("SBIN")).await;
    refused_from_another_chat(&from_a_third);
    assert_eq!(placed(&h), 1);
    h.shutdown().await;
}

/// An order the broker refused was never placed, so it holds back nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_order_the_broker_refused_is_free_for_another_chat() {
    let h = H::new().await;
    trading(&h);
    h.analyze(false);
    h.mock
        .order_ids
        .lock()
        .push_back(Err("Invalid quantity".into()));
    let refused = call(&run(&h, "a"), "place_order", buy("SBIN")).await;
    assert_eq!(refused["ok"], false, "{}", refused);
    let again = call(&run(&h, "b"), "place_order", buy("SBIN")).await;
    assert_eq!(again["ok"], true, "{}", again);
    h.shutdown().await;
}

/// Chats approved at the same moment send the order once.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn chats_racing_to_send_the_same_order_send_it_once() {
    let h = H::new().await;
    trading(&h);
    h.analyze(false);
    let racing: Vec<_> = (0..6)
        .map(|i| {
            let ctx = run(&h, &format!("race-{}", i));
            tokio::spawn(async move { call(&ctx, "place_order", buy("SBIN")).await })
        })
        .collect();
    let mut sent = 0;
    for chat in racing {
        let out = chat.await.unwrap();
        if out["ok"] == true {
            sent += 1;
        } else {
            assert_eq!(out["code"], "duplicate_order", "{}", out);
            let message = out["message"].as_str().unwrap();
            assert!(message.contains("another chat"), "{}", message);
        }
    }
    assert_eq!((sent, placed(&h)), (1, 1));
    h.shutdown().await;
}

/// Refused as a repeat, told in plain words: nothing was sent, and where to
/// look before asking again.
fn refused_as_a_repeat(out: &Value) {
    assert_eq!(out["status"], "blocked", "{}", out);
    assert_eq!(out["code"], "duplicate_order", "{}", out);
    let message = out["message"].as_str().unwrap();
    for words in ["Nothing was sent for this one", "Order Book"] {
        assert!(message.contains(words), "{}: {}", words, message);
    }
}

/// Place `buy("SBIN")` while the broker takes `seconds` over it.
async fn answered_after(h: &H, ctx: &ToolCtx, seconds: i64) -> Value {
    let gate = Arc::new(PlaceGate::default());
    *h.mock.place_gate.lock() = Some(gate.clone());
    let at_the_broker = async {
        tokio::time::timeout(std::time::Duration::from_secs(20), gate.entered.notified())
            .await
            .expect("no order reached the broker");
        *h.mock.place_gate.lock() = None;
        h.clock.advance(chrono::Duration::seconds(seconds));
        gate.release.notify_one();
    };
    tokio::join!(call(ctx, "place_order", buy("SBIN")), at_the_broker).0
}

/// Approved in two chats at the same moment, the second one's price read
/// stalled until the broker client gave up: its check came half a minute
/// after the first order went out, past the window, and it went out too.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_same_order_approved_in_two_chats_goes_out_once_however_long_a_price_takes() {
    let h = H::new().await;
    trading(&h);
    h.analyze(false);
    let (quick, stalled) = (run(&h, "quick"), run(&h, "stalled"));
    let out = call(&quick, "place_order", buy("SBIN")).await;
    assert_eq!(out["ok"], true, "{}", out);
    h.clock.advance(chrono::Duration::milliseconds(29_700));
    let late = call(&stalled, "place_order", buy("SBIN")).await;
    assert_eq!(placed(&h), 1, "{}", late);
    refused_as_a_repeat(&late);
    // Asked for and approved again, it is a second order.
    let again = call(&run(&h, "stalled"), "place_order", buy("SBIN")).await;
    assert_eq!(again["ok"], true, "{}", again);
    h.shutdown().await;
}

/// A broker that gives no answer takes 30 seconds to say so, longer than the
/// window: the order sent again a second later went out twice. The window
/// runs from the end of that wait, and no longer.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_order_sent_again_after_a_slow_lost_answer_is_refused() {
    let h = H::new().await;
    trading(&h);
    h.analyze(false);
    h.mock
        .after_send
        .lock()
        .push_back((AfterSend::Dropped, "open"));
    let lost = answered_after(&h, &run(&h, "lost"), 30).await;
    assert_eq!(lost["status"], "unknown", "{}", lost);
    h.clock.advance(chrono::Duration::seconds(1));
    for chat in ["lost", "another"] {
        let again = call(&run(&h, chat), "place_order", buy("SBIN")).await;
        assert_eq!(placed(&h), 1, "{}: {}", chat, again);
        refused_as_a_repeat(&again);
    }
    h.clock.advance(chrono::Duration::seconds(9));
    let later = call(&run(&h, "lost"), "place_order", buy("SBIN")).await;
    assert_eq!(later["ok"], true, "{}", later);
    h.shutdown().await;
}

/// Two identical orders approved together run one after the other. The
/// second is refused, as on the web, however long the first one takes; when
/// the broker refuses the first, the second goes.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn two_identical_orders_approved_together_go_out_once() {
    let h = H::new().await;
    trading(&h);
    h.analyze(false);
    let together = run(&h, "together");
    let first = answered_after(&h, &together, 30).await;
    assert_eq!(first["ok"], true, "{}", first);
    let second = call(&together, "place_order", buy("SBIN")).await;
    assert_eq!(second["code"], "duplicate_order", "{}", second);
    assert_eq!(placed(&h), 1);
    h.clock.advance(chrono::Duration::seconds(10));
    h.mock
        .order_ids
        .lock()
        .push_back(Err("Invalid quantity".into()));
    let together = run(&h, "refused-first");
    let first = answered_after(&h, &together, 30).await;
    assert_eq!(first["ok"], false, "{}", first);
    let second = call(&together, "place_order", buy("SBIN")).await;
    assert_eq!(second["ok"], true, "{}", second);
    h.shutdown().await;
}

/// An order the broker has not answered yet holds back the same one approved
/// meanwhile. One whose answer never comes, because the trader closed the
/// page, does so for the two minutes a call may take and the window after
/// them, not for hours.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_order_still_at_the_broker_holds_back_the_same_one() {
    let h = H::new().await;
    trading(&h);
    h.analyze(false);
    let gate = Arc::new(PlaceGate::default());
    *h.mock.place_gate.lock() = Some(gate.clone());
    let ctx = run(&h, "slow");
    let turn = tokio::spawn(async move { call(&ctx, "place_order", buy("SBIN")).await });
    tokio::time::timeout(std::time::Duration::from_secs(20), gate.entered.notified())
        .await
        .expect("no order reached the broker");
    *h.mock.place_gate.lock() = None;
    h.clock.advance(chrono::Duration::seconds(60));
    let meanwhile = call(&run(&h, "another"), "place_order", buy("SBIN")).await;
    assert_eq!(placed(&h), 0, "{}", meanwhile);
    refused_as_a_repeat(&meanwhile);
    turn.abort();
    gate.release.notify_one();
    h.clock.advance(chrono::Duration::seconds(69));
    let still = call(&run(&h, "another"), "place_order", buy("SBIN")).await;
    refused_as_a_repeat(&still);
    h.clock.advance(chrono::Duration::seconds(1));
    let later = call(&run(&h, "another"), "place_order", buy("SBIN")).await;
    assert_eq!(later["ok"], true, "{}", later);
    h.shutdown().await;
}

/// Quitting while an approved order is at the broker: the Agent's run ends
/// at once, and the quit waits for the order, which is recorded.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_quit_waits_for_an_approved_order_at_the_broker() {
    use std::time::Duration;
    let h = H::new().await;
    trading(&h);
    h.analyze(false);
    let gate = Arc::new(PlaceGate::default());
    *h.mock.place_gate.lock() = Some(gate.clone());
    let ctx = run(&h, "quit");
    let turn = tokio::spawn(async move { call(&ctx, "place_order", buy("SBIN")).await });
    tokio::time::timeout(Duration::from_secs(20), gate.entered.notified())
        .await
        .expect("no order reached the broker");
    turn.abort();
    let app = h.ctx.clone();
    let quit = tokio::spawn(async move { app.shutdown().await });
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(!quit.is_finished(), "the quit left an order on its way");
    gate.release.notify_one();
    tokio::time::timeout(Duration::from_secs(30), quit)
        .await
        .expect("the quit never ended")
        .unwrap();
    let rows = h.ctx.logs.recent_order_logs(50).unwrap();
    let recorded = rows.iter().filter(|r| r.2.contains("MOCK-")).count();
    assert_eq!(recorded, 1, "the order was not recorded: {:?}", rows);
}

/// The kill switch, both halves, on and off; it stops cancels too.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_kill_switch_stops_every_order_tool_until_released() {
    let h = H::new().await;
    trading(&h);
    h.analyze(true);
    let ctx = run(&h, "kill");
    // The file half alone, at the default path in the data folder.
    let path = h.ctx.data_dir.join(kill_switch::FILE_NAME);
    kill_switch::set(&path, true).unwrap();
    let out = call(&ctx, "place_order", buy("SBIN")).await;
    assert_eq!(out["code"], "kill_switch", "{}", out);
    assert_eq!(out["risk"]["details"]["source"], "file");
    assert_eq!(
        call(&ctx, "cancel_order", json!({"order_id": "A1"})).await["code"],
        "kill_switch"
    );
    kill_switch::set(&path, false).unwrap();
    assert_eq!(call(&ctx, "place_order", buy("SBIN")).await["ok"], true);
    settings(&h, &[("kill_switch", "true")]);
    let out = call(&ctx, "place_order", buy("RELIANCE")).await;
    assert_eq!(out["risk"]["details"]["source"], "setting", "{}", out);
    settings(&h, &[("kill_switch", "false")]);
    assert_eq!(call(&ctx, "place_order", buy("RELIANCE")).await["ok"], true);
    h.shutdown().await;
}

/// X-004, X-005, X-023: the trading switch turned off after the approval,
/// analyzer-only in live mode, and an account-wide operation while those
/// are off, each refused by the guard inside the tool.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn trading_switch_analyzer_only_and_bulk_permission_are_enforced() {
    let h = H::new().await;
    h.analyze(false);
    let ctx = run(&h, "switches");
    assert_eq!(
        call(&ctx, "place_order", buy("SBIN")).await["code"],
        "trading_disabled"
    );
    settings(
        &h,
        &[
            ("trading_enabled", "true"),
            ("require_analyzer_mode", "true"),
        ],
    );
    assert_eq!(
        call(&ctx, "place_order", buy("SBIN")).await["code"],
        "analyzer_required"
    );
    h.analyze(true);
    assert_eq!(call(&ctx, "place_order", buy("SBIN")).await["ok"], true);
    let bulk = call(&ctx, "cancel_all_orders", json!({})).await;
    assert_eq!(bulk["code"], "bulk_operation_not_allowed", "{}", bulk);
    assert_eq!(
        call(&ctx, "close_all_positions", json!({})).await["code"],
        "bulk_operation_not_allowed"
    );
    settings(&h, &[("allow_bulk_destructive", "true")]);
    let allowed = call(&ctx, "cancel_all_orders", json!({})).await;
    assert_eq!(allowed["ok"], true, "{}", allowed);
    h.shutdown().await;
}

/// The size, value and price limits through the tools.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn quantity_value_and_price_limits_hold_for_new_orders() {
    let h = H::new().await;
    settings(
        &h,
        &[
            ("trading_enabled", "true"),
            ("max_order_quantity", "100"),
            ("max_order_value", "1000"),
        ],
    );
    h.analyze(true);
    let ctx = run(&h, "limits");
    let big = json!({"symbol": "SBIN", "exchange": "NSE", "action": "BUY", "quantity": 101, "product": "MIS"});
    assert_eq!(
        call(&ctx, "place_order", big).await["code"],
        "quantity_exceeded"
    );
    let dear = json!({"symbol": "SBIN", "exchange": "NSE", "action": "BUY", "quantity": 100, "product": "MIS"});
    assert_eq!(
        call(&ctx, "place_order", dear).await["code"],
        "notional_exceeded"
    );
    settings(&h, &[("max_order_value", "100000000")]);
    let far = json!({"symbol": "SBIN", "exchange": "NSE", "action": "BUY", "quantity": 1, "product": "MIS",
        "price_type": "LIMIT", "price": 1.0});
    assert_eq!(
        call(&ctx, "place_order", far).await["code"],
        "price_deviation"
    );
    h.shutdown().await;
}

/// T-162: a fixable argument is a correction the model reads; nothing is
/// checked or sent, and the attempt and its validation result are on
/// record.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_fixable_argument_is_a_correction_with_its_audit_pair() {
    let h = H::new().await;
    trading(&h);
    h.analyze(false);
    let mut args = buy("SBIN");
    args["price"] = json!(1450.5);
    let out = call(&run(&h, "fix"), "place_order", args).await;
    let text = out["retry"].as_str().unwrap();
    assert!(
        text.starts_with("The 'price' argument is invalid: a MARKET order carries no limit price"),
        "{}",
        text
    );
    assert_eq!(placed(&h), 0);
    let rows = trail(&h).await;
    assert_eq!(rows[0]["response"]["stage"], "validation");
    assert_eq!(rows[0]["attempt_id"], rows[1]["id"]);
    h.shutdown().await;
}

/// Q-546, Q-547: a square-off that reads zero sends nothing and says that
/// zero is not proof the position is closed; one with a held quantity
/// sends the platform's square-off (a smart order to zero).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn closing_a_position_reads_it_first() {
    let h = H::new().await;
    trading(&h);
    h.analyze(false);
    let ctx = run(&h, "close");
    let out = call(
        &ctx,
        "close_position",
        json!({"symbol": "NSE:SBIN", "exchange": "", "product": "intraday"}),
    )
    .await;
    assert_eq!(out["status"], "nothing_to_close", "{}", out);
    assert_eq!(
        (
            out["symbol"].as_str(),
            out["exchange"].as_str(),
            out["product"].as_str()
        ),
        (Some("SBIN"), Some("NSE"), Some("MIS"))
    );
    assert!(out["message"]
        .as_str()
        .unwrap()
        .contains("does not prove the position is closed"));
    assert_eq!(placed(&h), 0);
    h.mock
        .positions
        .lock()
        .replace(Ok(vec![openalgo_desktop_lib::brokers::types::Position {
            symbol: "SBIN".into(),
            exchange: "NSE".into(),
            product: "MIS".into(),
            quantity: 50,
            average_price_basis: None,
            overnight_quantity: 0,
            average_price: 100.0,
            ltp: 100.0,
            pnl: 0.0,
            realized_pnl: 0.0,
            unrealized_pnl: 0.0,
            buy_quantity: 50,
            buy_value: 5000.0,
            sell_quantity: 0,
            sell_value: 0.0,
        }]));
    let out = call(
        &ctx,
        "close_position",
        json!({"symbol": "SBIN", "exchange": "NSE", "product": "MIS"}),
    )
    .await;
    assert_eq!(out["ok"], true, "{}", out);
    assert_eq!(placed(&h), 1, "the square-off was sent");
    h.shutdown().await;
}

pub(crate) fn held(h: &H, quantity: i32) {
    h.mock
        .positions
        .lock()
        .replace(Ok(vec![openalgo_desktop_lib::brokers::types::Position {
            symbol: "SBIN".into(),
            exchange: "NSE".into(),
            product: "MIS".into(),
            quantity,
            average_price_basis: None,
            overnight_quantity: 0,
            average_price: 100.0,
            ltp: 100.0,
            pnl: 0.0,
            realized_pnl: 0.0,
            unrealized_pnl: 0.0,
            buy_quantity: quantity.max(0),
            buy_value: 0.0,
            sell_quantity: (-quantity).max(0),
            sell_value: 0.0,
        }]));
}

pub(crate) fn sbin_ltp(h: &H) -> f64 {
    h.mock.quotes.lock().get("NSE:SBIN").map(|q| q.ltp).unwrap()
}

pub(crate) fn target(position_size: i64) -> Value {
    json!({"symbol": "SBIN", "exchange": "NSE", "action": "BUY", "quantity": 0,
        "position_size": position_size, "product": "MIS"})
}

fn sent_quantities(h: &H) -> Vec<(String, u64)> {
    h.mock
        .calls()
        .iter()
        .filter_map(|c| match c {
            MockCall::PlaceOrder(o) => Some((o.action.as_str().to_string(), o.quantity as u64)),
            _ => None,
        })
        .collect()
}

/// Security review (2026-10-27): a smart order sends the difference from
/// the position held, so the guard checks that order, side and size. The
/// web checked the larger of target and quantity: a reversal from long
/// 500 to short 500 sends 1,000 and was checked as 500.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_smart_order_is_checked_on_what_it_sends() {
    let h = H::new().await;
    h.analyze(false);
    let ltp = sbin_ltp(&h);
    let cap = format!("{:.2}", ltp * 700.0);
    settings(
        &h,
        &[
            ("trading_enabled", "true"),
            ("max_order_value", &cap),
            ("max_order_quantity", "55"),
        ],
    );
    let ctx = run(&h, "smart");
    held(&h, 500);
    let reversal = call(&ctx, "place_smart_order", target(-500)).await;
    assert_eq!(reversal["code"], "quantity_exceeded", "{}", reversal);
    assert_eq!(
        reversal["risk"]["details"]["quantity"], 1000,
        "{}",
        reversal
    );
    settings(&h, &[("max_order_quantity", "10000")]);
    let reversal = call(&ctx, "place_smart_order", target(-500)).await;
    assert_eq!(
        reversal["code"], "notional_exceeded",
        "the notional of 1,000, not 500: {}",
        reversal
    );
    held(&h, 100);
    let increase = call(&ctx, "place_smart_order", target(150)).await;
    assert_eq!(increase["ok"], true, "{}", increase);
    assert_eq!(increase["risk_checked_quantity"], 50);
    assert_eq!(increase["held_quantity"], 100);
    assert_eq!(
        increase["sends"],
        json!({"held": 100, "target": 150, "action": "BUY", "quantity": 50})
    );
    settings(&h, &[("max_order_quantity", "55")]);
    let reduce = call(&ctx, "place_smart_order", target(40)).await;
    assert_eq!(
        reduce["code"], "quantity_exceeded",
        "SELL 60 against a cap of 55: {}",
        reduce
    );
    settings(&h, &[("max_order_quantity", "60")]);
    let reduce = call(&ctx, "place_smart_order", target(40)).await;
    assert_eq!(reduce["ok"], true, "{}", reduce);
    assert_eq!(reduce["risk"]["details"]["action"], "SELL");
    assert_eq!(
        sent_quantities(&h),
        [("BUY".to_string(), 50), ("SELL".to_string(), 60)]
    );
    h.shutdown().await;
}

/// The position already at the target: nothing to place, nothing sent, no
/// claim; a position that cannot be read: refused, never guessed.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_smart_order_with_nothing_to_send_or_an_unreadable_position() {
    let h = H::new().await;
    trading(&h);
    h.analyze(false);
    let ctx = run(&h, "smart-edge");
    held(&h, 100);
    let same = call(&ctx, "place_smart_order", target(100)).await;
    assert_eq!(same["ok"], true, "{}", same);
    assert_eq!(
        same["message"],
        "No OpenPosition Found. Not placing Exit order."
    );
    assert_eq!(same["order_ids"], json!([]));
    h.mock
        .positions
        .lock()
        .replace(Err("Session expired".into()));
    let unknown = call(&ctx, "place_smart_order", target(150)).await;
    assert_eq!(
        (unknown["ok"].as_bool(), unknown["retry"].as_bool()),
        (Some(false), Some(false)),
        "{}",
        unknown
    );
    assert!(
        unknown["message"]
            .as_str()
            .unwrap()
            .starts_with("The position held in SBIN on NSE under MIS could not be read"),
        "{}",
        unknown
    );
    assert!(sent_quantities(&h).is_empty(), "nothing was sent");
    let rows = trail(&h).await;
    assert_eq!(rows[0]["response"]["stage"], "position");
    h.shutdown().await;
}

/// The approval card's preview: what the smart order will send from what
/// is held, before the trader approves.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_preview_shows_what_a_smart_order_will_send() {
    let h = H::new().await;
    h.analyze(false);
    held(&h, 500);
    let args = |v: Value| v.as_object().cloned().unwrap();
    let preview = orders::smart_order_preview(&h.ctx, "trader", None, args(target(-500))).await;
    assert_eq!(
        preview,
        json!({"held": 500, "target": -500, "action": "SELL", "quantity": 1000})
    );
    h.mock
        .positions
        .lock()
        .replace(Err("Session expired".into()));
    let unknown = orders::smart_order_preview(&h.ctx, "trader", None, args(target(-500))).await;
    assert_eq!(unknown, json!({"held": null, "target": -500}));
    assert!(sent_quantities(&h).is_empty(), "a preview sends nothing");
    h.shutdown().await;
}

fn working_order(h: &H, id: &str) {
    h.mock
        .order_book
        .lock()
        .replace(Ok(vec![openalgo_desktop_lib::brokers::types::Order {
            order_id: id.into(),
            exchange_order_id: None,
            symbol: "SBIN".into(),
            exchange: "NSE".into(),
            side: "BUY".into(),
            quantity: 10,
            filled_quantity: 0,
            pending_quantity: 10,
            price: 100.0,
            trigger_price: 0.0,
            average_price: 0.0,
            order_type: "LIMIT".into(),
            product: "MIS".into(),
            status: "open".into(),
            validity: "DAY".into(),
            order_timestamp: String::new(),
            exchange_timestamp: None,
            rejection_reason: None,
            order_tag: None,
            reported_filled_quantity: None,
        }]));
}

pub(crate) fn modify(symbol: &str, quantity: i64, price: f64) -> Value {
    json!({"order_id": "A1", "symbol": symbol, "exchange": "NSE", "action": "BUY",
        "quantity": quantity, "product": "MIS", "price_type": "LIMIT", "price": price})
}

fn modifies(h: &H) -> usize {
    h.mock
        .calls()
        .iter()
        .filter(|c| matches!(c, MockCall::ModifyOrder(_)))
        .count()
}

/// D-007 done safely (security review, 2026-10-27): a modify is checked
/// against the order the book has, not the model's word for it; one that
/// names another instrument is refused, and one whose order cannot be
/// found or whose book cannot be read is refused rather than checked
/// against its own arguments.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_modify_is_checked_against_the_order_in_the_book() {
    let h = H::new().await;
    settings(
        &h,
        &[("trading_enabled", "true"), ("max_order_quantity", "100")],
    );
    h.analyze(false);
    let ctx = run(&h, "modify");
    let ltp = (sbin_ltp(&h) * 20.0).round() / 20.0;
    working_order(&h, "A1");
    let big = call(&ctx, "modify_order", modify("SBIN", 101, ltp)).await;
    assert_eq!(big["code"], "quantity_exceeded", "{}", big);
    let far = call(
        &ctx,
        "modify_order",
        modify("SBIN", 10, (ltp * 0.5).round()),
    )
    .await;
    assert_eq!(far["code"], "price_deviation", "{}", far);
    let other = call(&ctx, "modify_order", modify("TCS", 10, ltp)).await;
    assert_eq!(other["code"], "invalid_arguments", "{}", other);
    assert!(
        other["message"]
            .as_str()
            .unwrap()
            .contains("symbol TCS (the order has SBIN)"),
        "{}",
        other
    );
    assert_eq!(modifies(&h), 0, "nothing was sent");
    let fine = call(&ctx, "modify_order", modify("SBIN", 20, ltp)).await;
    assert_eq!(fine["ok"], true, "{}", fine);
    assert_eq!(modifies(&h), 1);
    let mut unknown = modify("SBIN", 10, ltp);
    unknown["order_id"] = json!("ZZ9");
    let missing = call(&ctx, "modify_order", unknown).await;
    assert!(
        missing["message"]
            .as_str()
            .unwrap()
            .starts_with("Order ZZ9 is not in the order book"),
        "{}",
        missing
    );
    h.mock
        .order_book
        .lock()
        .replace(Err("Session expired".into()));
    let unreadable = call(&ctx, "modify_order", modify("SBIN", 10, ltp)).await;
    assert!(
        unreadable["message"]
            .as_str()
            .unwrap()
            .starts_with("The order book could not be read"),
        "{}",
        unreadable
    );
    assert_eq!(modifies(&h), 1, "nothing more was sent");
    h.shutdown().await;
}

/// Whether the platform's smart-order service ran: it, and only it, asks
/// the broker for one open position (the tool reads the positions book).
fn smart_order_service_ran(h: &H) -> bool {
    h.mock
        .calls()
        .iter()
        .any(|c| matches!(c, MockCall::OpenPosition(..)))
}

/// Lead decision (2026-10-27): the order sent is the order checked. The
/// card showed long 100; the position is long 150 when the tool runs after
/// the approval, so nothing is sent.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_smart_order_is_not_sent_when_the_position_moved_since_the_card() {
    let h = H::new().await;
    trading(&h);
    h.analyze(false);
    held(&h, 100);
    let args = target(150).as_object().cloned().unwrap();
    let shown = orders::smart_order_preview(&h.ctx, "trader", Some("run-card"), args).await;
    assert_eq!(shown["quantity"], 50, "{}", shown);
    held(&h, 150);
    let out = call(&run(&h, "card"), "place_smart_order", target(150)).await;
    assert_eq!(
        out["message"],
        "Your position in SBIN changed from long 100 to long 150 since this was checked. Nothing was sent; ask again."
    );
    assert_eq!(
        (out["ok"].as_bool(), out["retry"].as_bool()),
        (Some(false), Some(false))
    );
    assert!(sent_quantities(&h).is_empty(), "nothing was sent");
    h.shutdown().await;
}

/// The position unchanged: a plain order of the checked side and size,
/// never a smart order the platform would size again.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_unchanged_position_sends_the_checked_order() {
    let h = H::new().await;
    trading(&h);
    h.analyze(false);
    held(&h, 100);
    let args = target(150).as_object().cloned().unwrap();
    orders::smart_order_preview(&h.ctx, "trader", Some("run-same"), args).await;
    let out = call(&run(&h, "same"), "place_smart_order", target(150)).await;
    assert_eq!(out["ok"], true, "{}", out);
    assert_eq!(out["order"]["action"], "BUY");
    assert_eq!(out["order"]["quantity"], 50);
    assert!(out["order"].get("position_size").is_none(), "{}", out);
    assert_eq!(out["position_size"], 150);
    assert_eq!(sent_quantities(&h), [("BUY".to_string(), 50)]);
    assert!(
        !smart_order_service_ran(&h),
        "a plain order was sent, never a smart order the platform sizes again"
    );
    h.shutdown().await;
}

static FLIP: std::sync::Mutex<Option<Arc<openalgo_desktop_lib::brokers::mock::MockBroker>>> =
    std::sync::Mutex::new(None);
static READS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// On the second read of the positions book (the dispatch's; the tool reads
/// the position through `/api/v1/openposition`, which reads the book), the
/// position has moved: a fill between the check and the send.
fn moves_on_the_second_read(c: &MockCall) {
    if !matches!(c, MockCall::Positions) {
        return;
    }
    if READS.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 1 {
        let mock = FLIP.lock().ok().and_then(|m| m.clone());
        if let Some(mock) = mock {
            mock.positions.lock().replace(Ok(vec![sbin_position(130)]));
        }
    }
}

fn sbin_position(quantity: i32) -> openalgo_desktop_lib::brokers::types::Position {
    openalgo_desktop_lib::brokers::types::Position {
        symbol: "SBIN".into(),
        exchange: "NSE".into(),
        product: "MIS".into(),
        quantity,
        average_price_basis: None,
        overnight_quantity: 0,
        average_price: 100.0,
        ltp: 100.0,
        pnl: 0.0,
        realized_pnl: 0.0,
        unrealized_pnl: 0.0,
        buy_quantity: quantity.max(0),
        buy_value: 0.0,
        sell_quantity: (-quantity).max(0),
        sell_value: 0.0,
    }
}

/// A fill between the check and the send: the position is read again at
/// dispatch, and the checked order is not sent on a position it was not
/// sized from.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_smart_order_is_not_sent_when_the_position_moves_before_dispatch() {
    let h = H::new().await;
    trading(&h);
    h.analyze(false);
    held(&h, 100);
    *FLIP.lock().unwrap() = Some(h.mock.clone());
    READS.store(0, std::sync::atomic::Ordering::SeqCst);
    *h.mock.on_call.lock() = Some(moves_on_the_second_read);
    let out = call(&run(&h, "moves"), "place_smart_order", target(150)).await;
    *h.mock.on_call.lock() = None;
    *FLIP.lock().unwrap() = None;
    assert_eq!(
        out["message"],
        "Your position in SBIN changed from long 100 to long 130 since this was checked. Nothing was sent; ask again.",
        "{}",
        out
    );
    assert!(sent_quantities(&h).is_empty(), "nothing was sent");
    let rows = trail(&h).await;
    assert_eq!(rows[0]["response"]["stage"], "position");
    let again = call(&run(&h, "moves"), "place_smart_order", target(150)).await;
    assert_eq!(again["ok"], true, "the claim was given back: {}", again);
    assert_eq!(sent_quantities(&h), [("BUY".to_string(), 20)]);
    h.shutdown().await;
}

/// Semi-Auto: the Action Center holds the checked order with its fixed side
/// and size, not a smart order to be sized again when it is approved there.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn semi_auto_queues_the_checked_smart_order() {
    let h = H::new().await;
    settings(
        &h,
        &[
            ("trading_enabled", "true"),
            ("max_order_value", "100000000"),
        ],
    );
    h.analyze(false);
    ApiKeyService::set_order_mode(&h.ctx, "semi_auto").unwrap();
    held(&h, 500);
    let out = call(&run(&h, "semi-smart"), "place_smart_order", target(-500)).await;
    assert_eq!(
        out["response"]["message"], "Order queued for approval in Action Center",
        "{}",
        out
    );
    let id = out["response"]["pending_order_id"].as_i64().unwrap();
    let (api, data): (String, String) = h
        .ctx
        .sqlite
        .conn()
        .unwrap()
        .query_row(
            "SELECT api_type, order_data FROM pending_orders WHERE id = ?1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    let data: Value = serde_json::from_str(&data).unwrap();
    assert_eq!(api, "placeorder");
    assert_eq!(
        (data["action"].as_str(), data["quantity"].as_f64()),
        (Some("SELL"), Some(1000.0)),
        "{}",
        data
    );
    assert!(data.get("position_size").is_none());
    assert!(
        sent_quantities(&h).is_empty(),
        "it waits in the Action Center"
    );
    h.shutdown().await;
}

/// The strategies' shares of the Live SBIN position, by the strategy book.
fn shares(h: &H) -> Vec<(String, f64)> {
    let (legs, _) = h.ctx.strategy.book.counted_legs(LIVE, None).unwrap();
    legs.into_iter()
        .filter(|leg| leg.quantity != 0.0)
        .map(|leg| (leg.strategy, leg.quantity))
        .collect()
}

const LIVE: openalgo_desktop_lib::strategy::RunMode = openalgo_desktop_lib::strategy::RunMode::Live;

/// The broker reports an order for 50 SBIN as filled.
fn filled(h: &H, orderid: &str, action: &str) {
    let fill = openalgo_desktop_lib::strategy::book::BookFill {
        orderid,
        mode: LIVE,
        filled_quantity: 50.0,
        average_price: 100.0,
        action,
        completes_order: true,
    };
    h.ctx.strategy.book.apply_fill(&fill).unwrap();
}

/// A workflow called RSI holds 50 SBIN, and so does the account.
fn held_by_a_workflow(h: &H) {
    held(h, 50);
    let order = openalgo_desktop_lib::strategy::book::BookOrder {
        orderid: "W1",
        mode: LIVE,
        user_id: "trader",
        strategy: "RSI",
        symbol: "SBIN",
        exchange: "NSE",
        product: "MIS",
    };
    h.ctx.strategy.book.record_order(&order).unwrap();
    filled(h, "W1", "BUY");
    assert_eq!(shares(h), [("RSI".to_string(), 50.0)]);
}

/// The shares once the book has heard whose order `MOCK-1` is, and its fill.
async fn shares_after_the_exit(h: &H) -> Vec<(String, f64)> {
    filled(h, "MOCK-1", "SELL");
    for _ in 0..200 {
        let unheard = h.ctx.strategy.book.pending_fill_count().unwrap();
        if unheard == 0 {
            return shares(h);
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    panic!("the book never heard of the exit");
}

fn close_sbin() -> Value {
    json!({"symbol": "SBIN", "exchange": "NSE", "product": "MIS"})
}

/// A close by the Agent ends what a workflow held, as Close on the Positions
/// page does. It was booked as a trade of the Agent's own beside it, so the
/// workflow's Strategy P&L went on holding 50 and its exit sold them again.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_position_the_agent_closes_ends_the_workflows_share() {
    let h = H::new().await;
    trading(&h);
    h.analyze(false);
    held_by_a_workflow(&h);
    let out = call(&run(&h, "close"), "close_position", close_sbin()).await;
    assert_eq!(out["ok"], true, "{}", out);
    assert_eq!(sent_quantities(&h), [("SELL".to_string(), 50)]);
    let left = shares_after_the_exit(&h).await;
    assert!(left.is_empty(), "{:?}", left);
    h.shutdown().await;
}

/// The same in analyzer mode, where the sandbox reports its own fills.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_sandbox_position_the_agent_closes_ends_the_workflows_share() {
    let h = H::new().await;
    trading(&h);
    h.analyze(true);
    let mut entry = h.with_key(buy("SBIN"));
    entry["strategy"] = json!("RSI");
    entry["pricetype"] = json!("MARKET");
    let (s, v) = h.post("/api/v1/placeorder", entry).await;
    assert_eq!(s.as_u16(), 200, "{}", v);
    let held_now = || {
        let sandbox = openalgo_desktop_lib::strategy::RunMode::Sandbox;
        let (legs, _) = h.ctx.strategy.book.counted_legs(sandbox, None).unwrap();
        let held = legs.into_iter().filter(|leg| leg.quantity != 0.0);
        held.map(|leg| (leg.strategy, leg.quantity))
            .collect::<Vec<_>>()
    };
    let becomes = async |wanted: Vec<(String, f64)>| {
        for _ in 0..200 {
            if held_now() == wanted {
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        panic!("{:?} never became {:?}", held_now(), wanted);
    };
    becomes(vec![("RSI".to_string(), 1.0)]).await;
    let out = call(&run(&h, "close"), "close_position", close_sbin()).await;
    assert_eq!(out["ok"], true, "{}", out);
    becomes(Vec::new()).await;
    assert_eq!(placed(&h), 0, "nothing went to the broker");
    h.shutdown().await;
}

/// A scalping stop at 95 protects the 50 SBIN.
async fn a_stop_waits(h: &H, mode: &str) {
    use openalgo_desktop_lib::scalping::store::SlUpsert;
    let stop = SlUpsert {
        symbol: "SBIN".into(),
        exchange: "NSE".into(),
        product: "MIS".into(),
        mode: mode.into(),
        side: Some("BUY".into()),
        entry_price: Some(100.0),
        quantity: Some(50),
        initial_sl: Some(95.0),
        is_active: Some(true),
        ..Default::default()
    };
    h.ctx.scalping.store.upsert_sl(&stop).unwrap();
    h.ctx.scalping.monitor.sync().await;
}

/// The same, and the price is beyond it.
async fn a_stop_fires(h: &H, mode: &str) {
    a_stop_waits(h, mode).await;
    let monitor = &h.ctx.scalping.monitor;
    monitor.process_tick("SBIN", "NSE", 94.0).await;
    monitor.wait_idle().await;
}

/// The stop's exit is accepted and the position book is late: the Agent's
/// close sells nothing more, approved in the chat or in the Action Center.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_agents_close_sells_nothing_more_than_the_stop_did() {
    for semi_auto in [false, true] {
        let h = H::new().await;
        trading(&h);
        h.analyze(false);
        held_by_a_workflow(&h);
        if semi_auto {
            ApiKeyService::set_order_mode(&h.ctx, "semi_auto").unwrap();
            let out = call(&run(&h, "close"), "close_position", close_sbin()).await;
            let id = out["response"]["pending_order_id"].as_i64().unwrap();
            a_stop_fires(&h, "live").await;
            openalgo_desktop_lib::services::action_center_service::approve(&h.ctx, id, "trader")
                .await;
        } else {
            a_stop_fires(&h, "live").await;
            call(&run(&h, "close"), "close_position", close_sbin()).await;
        }
        assert_eq!(sent_quantities(&h), [("SELL".to_string(), 50)]);
        let left = shares_after_the_exit(&h).await;
        assert!(left.is_empty(), "{:?}", left);
        h.shutdown().await;
    }
}

/// The stop fires while the Agent's close is at the broker.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stop_that_fires_during_the_agents_close_sells_nothing_more() {
    let h = H::new().await;
    trading(&h);
    h.analyze(false);
    held_by_a_workflow(&h);
    let gate = Arc::new(PlaceGate::default());
    *h.mock.place_gate.lock() = Some(gate.clone());
    let fires = async {
        tokio::time::timeout(std::time::Duration::from_secs(20), gate.entered.notified())
            .await
            .expect("the close reached the broker");
        *h.mock.place_gate.lock() = None;
        let monitor = &h.ctx.scalping.monitor;
        monitor.process_tick("SBIN", "NSE", 94.0).await;
        monitor.wait_idle().await;
        gate.release.notify_one();
    };
    a_stop_waits(&h, "live").await;
    let run = run(&h, "close");
    let (out, ()) = tokio::join!(call(&run, "close_position", close_sbin()), fires);
    assert_eq!(out["ok"], true, "{}", out);
    assert_eq!(sent_quantities(&h), [("SELL".to_string(), 50)]);
    h.shutdown().await;
}

/// The same in the sandbox: the stop's exit has filled or waits for a price,
/// or the Agent's close waits for one when the stop is hit. The position ends
/// at nothing and is not turned round.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn in_the_sandbox_the_agents_close_and_a_stop_sell_it_once() {
    use openalgo_desktop_lib::sandbox::Tick;
    for (stop_first, waits) in [(true, false), (true, true), (false, true)] {
        let case = format!("stop first {stop_first}, waits {waits}");
        let h = H::new().await;
        trading(&h);
        h.analyze(true);
        let mut entry = h.with_key(buy("SBIN"));
        entry["pricetype"] = json!("MARKET");
        entry["strategy"] = json!("t");
        let (s, v) = h.post("/api/v1/placeorder", entry).await;
        assert_eq!(s.as_u16(), 200, "{}", v);
        a_stop_waits(&h, "analyze").await;
        if waits {
            h.mock.quotes.lock().remove("NSE:SBIN");
        }
        let monitor = &h.ctx.scalping.monitor;
        let run = run(&h, "close");
        let out = if stop_first {
            monitor.process_tick("SBIN", "NSE", 94.0).await;
            monitor.wait_idle().await;
            call(&run, "close_position", close_sbin()).await
        } else {
            let out = call(&run, "close_position", close_sbin()).await;
            assert_eq!(out["ok"], true, "{case}: {out}");
            h.clock.advance(chrono::Duration::seconds(1));
            monitor.process_tick("SBIN", "NSE", 94.0).await;
            monitor.wait_idle().await;
            out
        };
        let tick = Tick::new("SBIN", "NSE", "94".parse().unwrap());
        h.ctx.sandbox.on_tick(tick).await.unwrap();
        let book = h.ctx.sandbox.positionbook().await.unwrap();
        let book = serde_json::to_value(book).unwrap();
        let rows = book["data"].as_array().unwrap().iter();
        let net: i64 = rows.filter_map(|r| r["quantity"].as_i64()).sum();
        assert_eq!(net, 0, "{case}: {out}");
        assert_eq!(placed(&h), 0, "nothing went to the broker");
        h.shutdown().await;
    }
}

/// In Semi-Auto the close waits in the Action Center and is still a close
/// when the trader approves it there.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_agent_close_approved_in_the_action_center_ends_the_share_too() {
    let h = H::new().await;
    trading(&h);
    h.analyze(false);
    ApiKeyService::set_order_mode(&h.ctx, "semi_auto").unwrap();
    held_by_a_workflow(&h);
    let out = call(&run(&h, "close"), "close_position", close_sbin()).await;
    let id = out["response"]["pending_order_id"].as_i64().unwrap();
    assert_eq!(placed(&h), 0, "it waits");
    let done =
        openalgo_desktop_lib::services::action_center_service::approve(&h.ctx, id, "trader").await;
    assert_eq!(done.status, 200, "{}", done.body);
    assert_eq!(sent_quantities(&h), [("SELL".to_string(), 50)]);
    let left = shares_after_the_exit(&h).await;
    assert!(left.is_empty(), "{:?}", left);
    h.shutdown().await;
}

/// An API client's smart order to size 0 stays a trade of the strategy it
/// names, as on the web, and a client cannot ask for more: the field that
/// marks a queued close is refused like any other unknown one.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_clients_smart_order_to_zero_stays_its_own_trade() {
    let h = H::new().await;
    h.analyze(false);
    held_by_a_workflow(&h);
    let mut order = h.with_key(json!({
        "strategy": "TV", "symbol": "SBIN", "exchange": "NSE", "action": "SELL",
        "product": "MIS", "pricetype": "MARKET", "quantity": 0, "position_size": 0,
    }));
    order["closes_position"] = json!(true);
    let (s, v) = h.post("/api/v1/placesmartorder", order.clone()).await;
    assert_eq!(s.as_u16(), 400, "{}", v);
    assert_eq!(placed(&h), 0);
    order.as_object_mut().unwrap().remove("closes_position");
    let (s, v) = h.post("/api/v1/placesmartorder", order).await;
    assert_eq!(s.as_u16(), 200, "{}", v);
    let after = shares_after_the_exit(&h).await;
    let both = [("RSI".to_string(), 50.0), ("TV".to_string(), -50.0)];
    assert_eq!(after, both);
    h.shutdown().await;
}
