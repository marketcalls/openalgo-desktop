//! An automation that trades on its own, through the clock, a whole answer and
//! the broker: the cases of the web's `test/test_agent_routine_trading.py`,
//! and what the desktop asks for besides. Who has the switch is in
//! `routines::alone::tests`.

use super::automation_events::{without_one, Desk};
use super::bots::{change, prompt_of, said, sbin, tools_of};
use super::follow_ups::{steer, until};
use super::live::{chat_of, held, idle};
use super::*;
use crate::agent::bots::tests::page::page;
use crate::agent::contract::tool::Surface;
use crate::agent::routines::alone::{
    strategy_of, Allowance, Alone, Stop, CALLS_PER_RUN, CHECKED_FOR, LASTS, LOST,
};
use crate::agent::routines::store as routines;
use crate::agent::routines::store::runs::{self, NewRun, Source, Status};
use crate::agent::safety::{kill_switch, limits};
use crate::agent::settings;
use crate::agent::tools::testing::ctx;
use crate::agent::tools::testkit::map;
use crate::agent::tools::{memory, orders};
use crate::agent::unattended::clock::look;
use crate::agent::unattended::ties::AskedUnder;
use crate::brokers::mock::{AfterSend, MockCall, PlaceGate};
use crate::services::apikey_service::ApiKeyService;
use crate::services::broker_auth_service::BrokerAuthService;
use crate::state::BrokerSession;
use chrono::{DateTime, Duration, Utc};
use futures_util::future::join_all;

/// An automation of 10:05 that trades on its own, a minute after it was made.
async fn alone(script: Vec<Reply>) -> Desk {
    let mut desk = without_one(script).await;
    desk.makes(json!({
        "name": "Open", "task": "Buy one at the open.", "schedule": "daily at 10:05",
        "options": {"trading_enabled": true, "may_trade": true, "web_search": true},
        "confirms_trading_alone": true,
    }))
    .await;
    desk
}

/// The orders, a page that is text from outside, and a tool that asks the
/// trader as the order tools do.
const BESIDE: &[ToolGroup] = &[
    ToolGroup {
        key: "page",
        surfaces: Surfaces::ALL,
        requires: &[],
        order: 10,
        description: "",
        build: page,
    },
    ToolGroup {
        key: "keeps",
        surfaces: Surfaces::ALL,
        requires: &[],
        order: 11,
        description: "",
        build: |_| vec![echo("keep_it", true)],
    },
    memory::GROUP,
    orders::GROUP,
];

const KEEPS: (&str, &str, &str) = ("k1", "keep_it", r#"{"symbol":"SBIN"}"#);
const PAGE: (&str, &str, &str) = ("p1", "read_page", "{}");

fn calls(all: &[(&'static str, &'static str, &str)]) -> Reply {
    let all = all.iter();
    Reply::Calls(
        all.map(|(id, tool, args)| (*id, *tool, args.to_string()))
            .collect(),
    )
}

fn trade(side: &str, quantity: i64) -> String {
    json!({"symbol": "SBIN", "exchange": "NSE", "action": side, "quantity": quantity,
           "product": "MIS"})
    .to_string()
}

/// As many cancels as `ids`, which nothing holds back.
fn cancels(ids: &[&'static str]) -> Reply {
    let one = |id: &&'static str| (*id, "cancel_order", format!(r#"{{"order_id":"{}"}}"#, id));
    Reply::Calls(ids.iter().map(one).collect())
}

impl Desk {
    fn id(&self) -> i64 {
        self.made["id"].as_i64().unwrap()
    }

    /// The clock looks, so many minutes later. It was 10:01.
    async fn after(&self, minutes: i64) {
        self.h.t.clock.advance(Duration::minutes(minutes));
        look(self.h.ctx()).await;
    }

    /// Its run of 10:05, on time, to its end or its card.
    async fn runs_at_ten_past_five(&self) {
        self.after(4).await;
        idle(&self.h).await;
    }

    async fn run(&self) -> Value {
        self.runs().await.remove(0)
    }

    /// What the chat of its run waits for, one line a call: its tool and why
    /// the trader is asked.
    async fn waits(&self) -> Vec<(String, Option<String>)> {
        let chat = self.run().await["conversation_id"].as_i64().unwrap();
        let open = chat_of(&self.h, chat).await["open_requests"].clone();
        let open = open.as_array().unwrap().first().cloned();
        let asked = open.map(|open| open["requirements"].as_array().unwrap().clone());
        let text = |value: &Value| value.as_str().map(str::to_string);
        let asked = asked.unwrap_or_default();
        let lines = asked
            .iter()
            .map(|one| (text(&one["tool_name"]).unwrap(), text(&one["reason"])));
        lines.collect()
    }

    /// It waits with one order, for `why`.
    async fn asks_for(&self, why: Stop) {
        let waits = self.waits().await;
        let asked = vec![("place_order".to_string(), Some(why.reason().to_string()))];
        assert_eq!(waits, asked);
        assert_eq!(self.at_the_broker(), 0, "nothing was sent");
    }

    async fn in_the_inbox(&self) -> i64 {
        let (_, v) = self.h.json("GET", "/agent/api/inbox", None).await;
        v["data"]["count"].as_i64().unwrap()
    }

    /// The report its bot's chat has of its newest run.
    async fn report(&self) -> String {
        look(self.h.ctx()).await;
        let chat = self.run().await["report_to"].as_i64().unwrap();
        let chat = chat_of(&self.h, chat).await;
        let last = chat["messages"].as_array().unwrap().last().unwrap().clone();
        last["content"].as_str().unwrap().to_string()
    }

    /// The decisions in the audit trail: what was decided, and by whom.
    fn decided_by(&self) -> Vec<(String, Value)> {
        let logs = self.h.ctx().logs.conn().unwrap();
        let sql =
            "SELECT risk_verdict, response FROM ag_audit WHERE phase = 'decision' ORDER BY id";
        let mut rows = logs.prepare(sql).unwrap();
        let rows = rows.query_map([], |r| {
            let said: String = r.get(1)?;
            Ok((r.get(0)?, serde_json::from_str(&said).unwrap()))
        });
        rows.unwrap().collect::<rusqlite::Result<_>>().unwrap()
    }
}

/// The web's `test_a_run_approves_its_own_orders_and_answers`: the order is at
/// the broker, in the audit, the journal and the report, each time as placed
/// by the automation with nobody asked, and nothing waits.
#[tokio::test]
async fn a_scheduled_run_places_its_order_with_nobody_asked() {
    let d = alone(vec![sbin(), said("Bought one.")]).await;
    d.runs_at_ten_past_five().await;
    assert_eq!((d.at_the_broker(), d.h.fake.sent().len()), (1, 2));
    assert_eq!(*d.mock.strategies.lock(), [strategy_of(d.id())]);
    assert_eq!((d.waits().await, d.in_the_inbox().await), (vec![], 0));

    let run = d.run().await;
    assert_ne!(run["finished_at"], Value::Null);
    let placed = &run["orders"][0];
    let number = placed["orderid"].as_str().unwrap();
    let line = format!("BUY 1 SBIN on NSE: done, order {}", number);
    assert_eq!(
        *placed,
        json!({"call": "place_order", "action": "BUY", "quantity": "1", "symbol": "SBIN",
               "exchange": "NSE", "result": "done", "orderid": number, "sandbox": false,
               "line": line})
    );
    assert_eq!(
        d.report().await,
        format!(
            "Orders this automation placed on its own, with nobody asked:\n- {}\n\nBought one.",
            line
        )
    );

    let (verdict, by) = d.decided_by().remove(0);
    assert_eq!(verdict, "decision:automation");
    assert_eq!(by["actor"], format!("automation {}", d.id()));
    assert!(by["note"].as_str().unwrap().ends_with("Nobody was asked."));
    let (_, journal) =
        d.h.json("GET", "/agent/api/bots/builtin/journal", None)
            .await;
    assert!(
        journal.to_string().contains("approved_by_automation"),
        "{}",
        journal
    );

    // What the bot and the chat are told.
    let told = d.h.fake.sent()[0]["messages"][1]["content"].to_string();
    assert!(
        told.contains("trade on its own: up to 10 order calls in this run go through"),
        "{}",
        told
    );
    let chat = chat_of(&d.h, run["conversation_id"].as_i64().unwrap()).await;
    assert!(chat.to_string().contains("go through without asking you"));
}

/// The web's `test_only_a_scheduled_run_on_time_trades_alone`: a run that is
/// late, and one the trader starts, ask as they always did.
#[tokio::test]
async fn a_late_run_and_run_now_ask() {
    // Five minutes late is on time, and six are not.
    let d = alone(vec![sbin(), said("Bought one.")]).await;
    d.after(9).await;
    idle(&d.h).await;
    assert_eq!(d.at_the_broker(), 1);

    let d = alone(vec![sbin()]).await;
    d.after(10).await;
    idle(&d.h).await;
    assert_eq!(d.waits().await, [("place_order".to_string(), None)]);
    assert_eq!((d.at_the_broker(), d.in_the_inbox().await), (0, 1));
    let told = d.h.fake.sent()[0]["messages"][1]["content"].to_string();
    assert!(
        told.contains("started 6 minutes after its time, more than 5 minutes late"),
        "{}",
        told
    );

    let d = alone(vec![sbin()]).await;
    let path = format!("/agent/api/routines/{}/run", d.id());
    let (s, v) = d.h.json("POST", &path, Some(json!({}))).await;
    assert_eq!(s, StatusCode::OK, "{}", v);
    idle(&d.h).await;
    assert_eq!(d.waits().await, [("place_order".to_string(), None)]);
    assert_eq!(d.at_the_broker(), 0);
    let told = d.h.fake.sent()[0]["messages"][1]["content"].to_string();
    assert!(!told.contains("on its own"), "{}", told);
}

/// A one-time automation is switched off by the clock as its run begins, and
/// one with a last run as that begins. Neither is the trader's pause (the web
/// takes both for one).
#[tokio::test]
async fn the_last_run_of_one_trades_as_the_others_do() {
    for schedule in [
        json!("2026-10-09 10:05"),
        json!({"text": "daily at 10:05", "repeat": 1}),
    ] {
        let mut d = without_one(vec![]).await;
        let (reply, go_on) = held("Up", sbin());
        d.h.fake.push(reply);
        d.h.fake.push(said("Bought one."));
        d.makes(json!({
            "schedule": schedule, "confirms_trading_alone": true,
            "options": {"trading_enabled": true, "may_trade": true},
        }))
        .await;
        d.after(4).await;
        d.h.fake.wait_for_requests(1).await;
        let id = d.id();
        let off = || {
            let conn = d.h.ctx().sqlite.conn().unwrap();
            let now = routines::get(&conn, id, USER).unwrap().unwrap();
            !now.fields.enabled
        };
        until("the clock to switch it off", off).await;
        go_on.notify_one();
        idle(&d.h).await;
        assert_eq!(d.at_the_broker(), 1, "{}", schedule);
    }
}

type Change = (&'static str, &'static str, Value);

/// What a change of the trader's on a page comes to while the run answers;
/// none where its card is over at once as well.
fn changes(id: i64) -> Vec<(Change, Option<Stop>)> {
    let one = format!("/agent/api/routines/{}", id).leak() as &'static str;
    let off = json!({"options": {"trading_enabled": true, "may_trade": false}});
    let (bot, over) = (
        "/agent/api/bots/builtin",
        "/agent/api/bots/builtin/automations",
    );
    let all = "/agent/api/automations/pause";
    vec![
        (("DELETE", one, Value::Null), None),
        (
            ("PATCH", one, json!({"enabled": false})),
            Some(Stop::Changed),
        ),
        (
            ("PATCH", one, json!({"task": "Buy two."})),
            Some(Stop::Changed),
        ),
        (("PATCH", one, off), Some(Stop::Changed)),
        (("PATCH", bot, json!({"may_trade": false})), Some(Stop::Bot)),
        (("PATCH", over, json!({"on": false})), Some(Stop::Paused)),
        (("PUT", all, json!({"paused": true})), Some(Stop::Paused)),
    ]
}

/// The web's `test_a_routine_deleted_or_switched_off_meanwhile_asks`: what the
/// trader changes while the model thinks holds for the order it then asks for.
#[tokio::test]
async fn what_the_trader_changes_meanwhile_holds_for_the_next_order() {
    for n in 0..7 {
        let (reply, go_on) = held("Up", sbin());
        let d = alone(vec![reply]).await;
        d.after(4).await;
        d.h.fake.wait_for_requests(1).await;
        let ((method, path, body), asks) = changes(d.id()).remove(n);
        let (s, v) = d.h.json(method, path, Some(body.clone())).await;
        assert_eq!(s, StatusCode::OK, "{} {} {}", method, path, v);
        go_on.notify_one();
        idle(&d.h).await;
        match asks {
            Some(why) => d.asks_for(why).await,
            None => assert_eq!(d.at_the_broker(), 0, "{} {}", method, body),
        }
    }
}

type Happens = fn(&Desk);

/// The account's own switches, its mode and its broker, likewise.
#[tokio::test]
async fn what_changes_for_the_account_holds_for_the_next_order() {
    let happenings: [(&str, Happens, Option<Stop>); 6] = [
        (
            "trading is switched off",
            |d| {
                let off = map(json!({"trading_enabled": false}));
                settings::update(d.h.ctx(), &off).unwrap();
            },
            Some(Stop::TradingOff),
        ),
        (
            "the kill switch",
            |d| {
                let on = map(json!({"kill_switch": true}));
                settings::update(d.h.ctx(), &on).unwrap();
            },
            Some(Stop::TradingOff),
        ),
        (
            "the kill switch file",
            |d| {
                let path = limits::read(d.h.ctx()).kill_switch_path;
                kill_switch::set(&path, true).unwrap();
            },
            Some(Stop::TradingOff),
        ),
        (
            "analyzer mode",
            |d| d.h.ctx().sqlite.set_analyze_mode(true).unwrap(),
            None,
        ),
        ("another broker account", |d| signs_in(d, "ZZ9999"), None),
        ("no broker", |d| d.h.ctx().set_broker_session(None), None),
    ];
    for (what, happens, asks) in happenings {
        let (reply, go_on) = held("Up", sbin());
        let d = alone(vec![reply]).await;
        d.after(4).await;
        d.h.fake.wait_for_requests(1).await;
        happens(&d);
        go_on.notify_one();
        idle(&d.h).await;
        match asks {
            Some(why) => d.asks_for(why).await,
            None => assert_eq!(d.at_the_broker(), 0, "{}", what),
        }
    }
}

fn signs_in(d: &Desk, account: &str) {
    let session = BrokerSession {
        broker_id: "zerodha".into(),
        auth_token: "another-token".into(),
        feed_token: None,
        user_id: account.into(),
        user_name: None,
        authenticated_at: d.h.ctx().now(),
    };
    BrokerAuthService::persist(d.h.ctx(), &session).unwrap();
}

/// Stricter than the web: what the run has read from outside may be what asks
/// for the order, in the same step and in every later one.
#[tokio::test]
async fn once_it_has_read_text_from_outside_its_orders_wait() {
    let order = trade("BUY", 1);
    let beside = calls(&[PAGE, ("c9", "place_order", &order)]);
    for script in [vec![calls(&[PAGE]), sbin()], vec![beside]] {
        let d = alone(script).await;
        d.h.ctx().agent.set_toolkits(BESIDE);
        d.runs_at_ten_past_five().await;
        d.asks_for(Stop::OutsideText).await;
    }
    // What came before it is placed.
    let d = alone(vec![
        sbin(),
        calls(&[PAGE]),
        calls(&[("c10", "place_order", &order)]),
    ])
    .await;
    d.h.ctx().agent.set_toolkits(BESIDE);
    d.runs_at_ten_past_five().await;
    assert_eq!(d.at_the_broker(), 1);
    let asked = d.waits().await;
    assert_eq!(asked[0].1.as_deref(), Some(Stop::OutsideText.reason()));
}

/// The web's `test_every_other_call_waits`: an order beside anything else
/// that asks, or one that lacks an argument, waits with all of them.
#[tokio::test]
async fn an_order_beside_another_question_waits_with_it() {
    let order = trade("BUY", 1);
    let d = alone(vec![calls(&[KEEPS, ("c9", "place_order", &order)])]).await;
    d.h.ctx().agent.set_toolkits(BESIDE);
    d.runs_at_ten_past_five().await;
    let waits: Vec<String> = d.waits().await.into_iter().map(|(tool, _)| tool).collect();
    assert_eq!(waits, ["keep_it", "place_order"]);
    assert_eq!(d.at_the_broker(), 0);

    let lacks = r#"{"symbol":"SBIN","exchange":"NSE","action":"BUY","quantity":1}"#;
    let d = alone(vec![calls(&[
        ("c9", "place_order", &order),
        ("c10", "place_order", lacks),
    ])])
    .await;
    d.runs_at_ten_past_five().await;
    assert_eq!((d.waits().await.len(), d.at_the_broker()), (2, 0));
    assert!(d.decided_by().is_empty(), "nothing was let through");
}

/// The web's `test_the_eleventh_call_waits`, and none is spent where the calls
/// of one step do not all fit.
#[tokio::test]
async fn a_run_makes_at_most_ten_order_calls_by_itself() {
    let six = ["a1", "a2", "a3", "a4", "a5", "a6"];
    let d = alone(vec![
        cancels(&six),
        cancels(&["b1", "b2", "b3"]),
        cancels(&["c1", "c2"]),
    ])
    .await;
    d.runs_at_ten_past_five().await;
    let cancelled = || {
        let calls = d.mock.calls();
        let of = calls
            .iter()
            .filter(|c| matches!(c, MockCall::CancelOrder(_)));
        of.count()
    };
    assert_eq!(cancelled(), 9);
    let asked = vec![
        (
            "cancel_order".to_string(),
            Some(Stop::Spent.reason().to_string())
        );
        2
    ];
    assert_eq!(d.waits().await, asked);
    assert_eq!(d.decided_by().len(), 9);
    assert_eq!(d.run().await["orders"].as_array().unwrap().len(), 9);
}

/// The approval of a card never gives a run its allowance back: what it asks
/// for next waits as well, and so does what the trader then asks in its chat.
#[tokio::test]
async fn after_a_card_every_order_waits() {
    let (order, next) = (trade("BUY", 1), trade("BUY", 2));
    let d = alone(vec![
        calls(&[KEEPS, ("c9", "place_order", &order)]),
        calls(&[("c10", "place_order", &next)]),
    ])
    .await;
    d.h.ctx().agent.set_toolkits(BESIDE);
    d.runs_at_ten_past_five().await;
    let chat = d.run().await["conversation_id"].as_i64().unwrap();
    let confirm = |run: Value, decisions: Value| {
        json!({"run_id": run, "conversation_id": chat, "trading_enabled": true,
               "decisions": decisions})
    };
    let open = || async { chat_of(&d.h, chat).await["open_requests"][0]["run_id"].clone() };
    let yes = confirm(open().await, json!({"k1": true, "c9": true}));
    let (s, frames, raw) = d.h.chat("/agent/api/chat/confirm", yes).await;
    assert_eq!(s, StatusCode::OK, "{}", raw);
    assert_eq!(frames.last().unwrap()["type"], "confirm", "{}", raw);
    idle(&d.h).await;
    assert_eq!(d.at_the_broker(), 1, "the one that was approved");
    assert_eq!(d.waits().await, [("place_order".to_string(), None)]);
    // The order the trader approved is theirs, so it is not in the run's list.
    assert_eq!(d.run().await["orders"], json!([]));

    let no = confirm(open().await, json!({"c10": false}));
    d.h.fake.push(said("Left it."));
    assert_eq!(
        d.h.chat("/agent/api/chat/confirm", no).await.0,
        StatusCode::OK
    );
    idle(&d.h).await;
    d.h.fake.push(sbin());
    let more = json!({"message": "Buy one more", "conversation_id": chat, "trading_enabled": true});
    let (_, frames, raw) = d.h.chat("/agent/api/chat/stream", more).await;
    assert_eq!(frames.last().unwrap()["type"], "confirm", "{}", raw);
    idle(&d.h).await;
    assert_eq!(d.at_the_broker(), 1);
}

/// A message the trader sends into the run ends it at once, before the model
/// has read it.
#[tokio::test]
async fn what_the_trader_writes_into_the_run_ends_it() {
    let (reply, go_on) = held("Up", sbin());
    let d = alone(vec![reply]).await;
    d.after(4).await;
    d.h.fake.wait_for_requests(1).await;
    let chat = d.run().await["conversation_id"].as_i64().unwrap();
    steer(&d.h, chat, "Wait, what do you see?").await;
    go_on.notify_one();
    idle(&d.h).await;
    d.asks_for(Stop::Followed).await;
}

/// The web's `routine_orders`: the risk guard lets an order through whose
/// price or funds it could not read, for the trader has seen it. Here nobody
/// has, so it is refused, and the next one is checked as if it never was.
#[tokio::test]
async fn an_order_whose_checks_cannot_be_made_is_not_placed() {
    let quote = "The quote for SBIN on NSE could not be read";
    let funds = "The account's funds could not be read";
    for (breaks, side, says) in [
        ("quotes", "BUY", Some(quote)),
        ("quotes", "SELL", Some(quote)),
        ("funds", "BUY", Some(funds)),
        ("funds", "SELL", None),
    ] {
        let first = trade(side, 1);
        let d = alone(vec![
            calls(&[("c9", "place_order", &first)]),
            calls(&[("c10", "place_order", &first)]),
            said("Done."),
        ])
        .await;
        match breaks {
            "quotes" => d.mock.quotes.lock().clear(),
            _ => *d.mock.funds.lock() = Some(Err("No answer".into())),
        }
        d.runs_at_ten_past_five().await;
        let orders = d.run().await["orders"].clone();
        match says {
            Some(says) => {
                assert_eq!(d.at_the_broker(), 0, "{} {}", breaks, side);
                for order in orders.as_array().unwrap() {
                    assert_eq!(order["result"], "refused");
                    let why = order["message"].as_str().unwrap();
                    assert!(why.starts_with(says), "{} {}: {}", breaks, side, why);
                }
            }
            // The second is the same order again, which the guard refuses.
            None => {
                assert_eq!(d.at_the_broker(), 1);
                assert_eq!(orders[0]["result"], "done");
                assert_eq!(orders[1]["result"], "refused");
            }
        }
        assert_eq!(orders.as_array().unwrap().len(), 2);
    }
}

/// An order whose answer is lost is never tried again: nothing after it is
/// called, the run ends there, and it says to check the order book.
#[tokio::test]
async fn an_order_without_an_answer_ends_the_run() {
    let order = trade("BUY", 1);
    let d = alone(vec![
        calls(&[
            ("c9", "place_order", &order),
            ("c10", "cancel_order", r#"{"order_id":"77"}"#),
        ]),
        said("Never asked."),
    ])
    .await;
    let lost = (AfterSend::Dropped, "open");
    d.mock.after_send.lock().push_back(lost);
    d.runs_at_ten_past_five().await;
    assert_eq!((d.at_the_broker(), d.h.fake.sent().len()), (1, 1));
    let cancels = |c: &MockCall| matches!(c, MockCall::CancelOrder(_));
    assert!(!d.mock.calls().iter().any(cancels));
    let run = d.run().await;
    assert!(run["outcome"].as_str().unwrap().ends_with(LOST), "{}", run);
    assert_eq!(run["orders"][0]["result"], "unknown");
    assert_eq!(run["orders"].as_array().unwrap().len(), 1);
    let report = d.report().await;
    assert!(
        report.contains("no answer came, so it may be at your broker")
            && report.contains("Check the order book and your positions."),
        "{}",
        report
    );
}

/// A run that is stopped while its order is on its way says so: it was written
/// down before it was sent.
#[tokio::test]
async fn an_order_on_its_way_when_the_run_is_stopped_is_told() {
    let d = alone(vec![sbin()]).await;
    let gate = Arc::new(PlaceGate::default());
    *d.mock.place_gate.lock() = Some(gate.clone());
    d.after(4).await;
    within("the order at the broker", gate.entered.notified()).await;
    let chat = d.run().await["conversation_id"].as_i64().unwrap();
    d.h.ctx().agent.runs().stop(chat);
    idle(&d.h).await;
    gate.release.notify_one();
    let run = d.run().await;
    assert_eq!(run["outcome"], "It was stopped.");
    assert_eq!(run["orders"][0]["result"], "unknown");
    let report = d.report().await;
    assert!(report.starts_with("Orders this automation placed on its own"));
    assert!(report.ends_with("Check the order book and your positions."));
}

/// In Semi-Auto an order waits in the Action Center, whoever let it through.
#[tokio::test]
async fn in_semi_auto_its_order_waits_in_the_action_center() {
    let d = alone(vec![sbin(), said("It waits.")]).await;
    ApiKeyService::set_order_mode(d.h.ctx(), "semi_auto").unwrap();
    d.runs_at_ten_past_five().await;
    assert_eq!(d.at_the_broker(), 0);
    let placed = d.run().await["orders"][0].clone();
    assert_eq!(placed["result"], "queued for approval");
    assert!(placed["line"]
        .as_str()
        .unwrap()
        .ends_with("waiting in the Action Center for you"));
}

/// In analyzer mode, and for a bot that trades in the sandbox, its order goes
/// there.
#[tokio::test]
async fn in_the_sandbox_its_order_goes_to_the_sandbox() {
    for by_bot in [false, true] {
        let d = alone(vec![sbin(), said("Bought one.")]).await;
        match by_bot {
            true => change(&d.h, "builtin", json!({"paper": true})).await,
            false => d.h.ctx().sqlite.set_analyze_mode(true).unwrap(),
        }
        d.runs_at_ten_past_five().await;
        assert_eq!(d.at_the_broker(), 0);
        let placed = d.run().await["orders"][0].clone();
        assert_eq!(
            (&placed["result"], &placed["sandbox"]),
            (&json!("done"), &json!(true)),
            "{}",
            placed
        );
    }
}

/// The web's `test_a_run_that_trades_alone_has_no_skills`: what a skill says
/// is not what the trader agreed to.
#[tokio::test]
async fn it_has_no_skill_and_its_late_run_has() {
    for (minutes, has) in [(4, false), (10, true)] {
        let d = alone(vec![said("Ok.")]).await;
        {
            let conn = d.h.ctx().sqlite.conn().unwrap();
            conn.execute("UPDATE ag_builtin_bot SET skills = '[\"openscript\"]'", [])
                .unwrap();
            conn.execute(
                "INSERT INTO ag_skill (user_id, bot_id, name, description, body, revision,
                     enabled, created_at, updated_at)
                 VALUES (?1, 0, 'expiry', 'On expiry days', 'Sell.', 1, 1, '', '')",
                [USER],
            )
            .unwrap();
        }
        d.after(minutes).await;
        idle(&d.h).await;
        let tools = tools_of(&d.h, 0).join(" ");
        let offered = d.h.fake.sent()[0]["tools"].to_string();
        let prompt = prompt_of(&d.h, 0);
        assert_eq!(offered.contains("skill_manage"), has, "{}", tools);
        assert_eq!(prompt.contains("YOUR SKILLS"), has);
        assert_eq!(offered.contains("get_skill_instructions"), has, "{}", tools);
    }
}

/// A computer that slept in the middle of the run, or a model that hung, does
/// not place the morning's order in the afternoon: fifteen minutes after its
/// time the run asks, by the clock on the wall. So it does where that clock
/// was set back to before its time.
#[tokio::test]
async fn a_decision_that_has_grown_old_asks() {
    let second = Duration::seconds(1);
    for (passes, asks) in [
        (LASTS, None),
        (LASTS + second, Some(Stop::TookLong)),
        (Duration::hours(5), Some(Stop::TookLong)),
        (-second, Some(Stop::ClockSetBack)),
    ] {
        let (reply, go_on) = held("Up", sbin());
        let d = alone(vec![reply, said("Bought one.")]).await;
        d.after(4).await;
        d.h.fake.wait_for_requests(1).await;
        d.h.t.clock.advance(passes);
        go_on.notify_one();
        idle(&d.h).await;
        match asks {
            Some(why) => d.asks_for(why).await,
            None => assert_eq!(d.at_the_broker(), 1, "{}", passes),
        }
    }
}

/// The same between an order's checks and its sending: the price the risk
/// guard read is then of before the computer slept. The order is refused, and
/// past the fifteen minutes so is every later one.
#[tokio::test]
async fn an_order_is_not_sent_on_checks_made_before_the_computer_slept() {
    let second = Duration::seconds(1);
    for (sleeps, says) in [
        (CHECKED_FOR, None),
        (CHECKED_FOR + second, Some("were read minutes ago")),
        (-second, Some("The computer's clock was set back")),
        (LASTS + second, Some("More than 15 minutes have passed")),
    ] {
        let d = alone(vec![sbin(), said("Done.")]).await;
        let gate = Arc::new(PlaceGate::default());
        *d.mock.quote_gate.lock() = Some(gate.clone());
        d.after(4).await;
        within("the order's own quote", gate.entered.notified()).await;
        d.h.t.clock.advance(sleeps);
        gate.release.notify_one();
        idle(&d.h).await;
        let order = d.run().await["orders"][0].clone();
        let Some(says) = says else {
            assert_eq!((d.at_the_broker(), &order["result"]), (1, &json!("done")));
            continue;
        };
        assert_eq!(d.at_the_broker(), 0, "{}", sleeps);
        assert_eq!(order["result"], "refused");
        let why = order["message"].as_str().unwrap();
        assert!(why.contains(says), "{}", why);
    }
}

/// Nobody was asked, so the record is part of the permission: an order that
/// cannot be written down on its run is not sent, and the next one asks.
#[tokio::test]
async fn an_order_that_cannot_be_written_down_is_not_sent() {
    let full = json!([{"call": "cancel_order", "result": "done", "sandbox": false}]);
    let full = Value::Array(vec![full[0].clone(); 20]);
    for breaks in [
        "CREATE TRIGGER no_orders BEFORE UPDATE OF orders ON ag_routine_run
         BEGIN SELECT RAISE(ABORT, 'the disk is full'); END"
            .to_string(),
        format!("UPDATE ag_routine_run SET orders = '{}'", full),
    ] {
        let (reply, go_on) = held("Up", sbin());
        let next = trade("BUY", 2);
        let d = alone(vec![reply, calls(&[("c10", "place_order", &next)])]).await;
        d.after(4).await;
        d.h.fake.wait_for_requests(1).await;
        {
            let conn = d.h.ctx().sqlite.conn().unwrap();
            conn.execute_batch(&breaks).unwrap();
        }
        go_on.notify_one();
        idle(&d.h).await;
        d.asks_for(Stop::Unread).await;
        let told = d.h.fake.sent()[1]["messages"].to_string();
        assert!(told.contains("could not be written down"), "{}", told);
    }
}

/// One whose run has no row any more either.
#[tokio::test]
async fn an_order_of_a_run_without_a_row_is_not_sent() {
    let d = alone(vec![]).await;
    let (allowance, ctx, _) = let_through(&d);
    let order = map(json!({"order_id": "1"}));
    allowance
        .approve(&ctx, "c1", "cancel_order", &order)
        .await
        .unwrap();
    {
        let conn = d.h.ctx().sqlite.conn().unwrap();
        conn.execute("DELETE FROM ag_routine_run", []).unwrap();
    }
    let begun = allowance.begins(&ctx, "cancel_order", &order).await;
    assert_eq!(begun, Err(Stop::Unread));
    assert!(!allowance.is_lost(), "nothing was sent");
    assert_eq!(allowance.has_room(1), Err(Stop::Unread));
}

/// The allowance of a run that was claimed right now, outside any answer.
fn let_through(d: &Desk) -> (Allowance, ToolCtx, DateTime<Utc>) {
    let app = d.h.ctx().clone();
    let now = app.now();
    let of = {
        let conn = app.sqlite.conn().unwrap();
        let routine = routines::get(&conn, d.id(), USER).unwrap().unwrap();
        let run = NewRun {
            routine: d.id(),
            user: USER,
            scheduled_for: now,
            source: Source::Schedule,
            status: Status::Starting,
            outcome: None,
        };
        let run = runs::claim(&conn, &run, now).unwrap().unwrap();
        Alone::of_a_run(&routine, run, Source::Schedule, (now, now))
    };
    let under = AskedUnder::now(&app, false, true);
    let allowance = Allowance::new(of.unwrap(), under);
    (allowance, ctx(app, Surface::Chat, Default::default()), now)
}

/// The web's `test_an_allowance_is_spent_once`: of more calls that reach for
/// it at the same moment, ten get it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn of_calls_that_race_for_it_ten_get_it() {
    let d = alone(vec![]).await;
    let (allowance, ctx, now) = let_through(&d);
    let args = map(json!({"order_id": "1"}));
    let ids: Vec<String> = (0..2 * CALLS_PER_RUN).map(|n| n.to_string()).collect();
    let all = ids
        .iter()
        .map(|id| allowance.approve(&ctx, id, "cancel_order", &args));
    let got = join_all(all).await;
    assert_eq!(got.iter().filter(|one| one.is_ok()).count(), CALLS_PER_RUN);
    assert!(got
        .iter()
        .all(|one| !matches!(one, Err(why) if *why != Stop::Spent)));
    assert_eq!(allowance.approved_at(), Some(now));
}
