//! The parts of the web's `test/test_agent_watches.py` and
//! `test_agent_order_watches.py` that need no answer: the words, the store,
//! and how prices are judged.

use super::level::{price_text, until, Level};
use super::order_state::OrderState;
use super::prices::Prices;
use super::store::{self, NewWatch, Saw, Target, Watch, WatchedOrder};
use super::{at_quit, section};
use crate::agent::also_send::SetWith;
use crate::agent::bots::lasting::has_read_outside;
use crate::agent::chat::tests::harness;
use crate::agent::check_backs::store::{self as check_backs, Bots};
use crate::agent::conversations::store::delete_conversation;
use crate::agent::routines::switches;
use crate::events::OrderUpdate;
use crate::quantity::Quantity;
use crate::state::testing::{build, TestCtx};
use axum::http::StatusCode;
use chrono::{DateTime, Duration, TimeZone, Utc};
use rusqlite::Connection;
use serde_json::{json, Value};
use std::time::Duration as Wait;
use tokio::time::Instant;

const USER: &str = "trader";
const NIFTY: (&str, &str) = ("NIFTY", "NSE_INDEX");

/// 09:00 IST on Tue 8 Dec 2026.
fn nine() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 8, 3, 30, 0).unwrap()
}

fn app() -> TestCtx {
    build(crate::brokers::BrokerRegistry::new(), nine())
}

fn chat(conn: &Connection) -> i64 {
    conn.execute(
        "INSERT INTO ag_conversation (user_id, surface, created_at, updated_at)
         VALUES (?1, 'chat', '2026-12-08', '2026-12-08')",
        [USER],
    )
    .unwrap();
    conn.last_insert_rowid()
}

fn above(price: f64) -> Target {
    Target::Price(Level { above: true, price })
}

fn of_order(orderid: &str, sandbox: bool, account: Option<&str>) -> Target {
    Target::Order(WatchedOrder {
        orderid: orderid.into(),
        sandbox,
        account: account.map(str::to_string),
    })
}

fn try_add(conn: &Connection, chat: i64, target: &Target, outside: bool) -> Result<i64, String> {
    let new = NewWatch {
        user: USER,
        bot: None,
        conversation: chat,
        symbol: NIFTY.0,
        exchange: NIFTY.1,
        target,
        note: "Check the straddle",
        price: Some(24_380.0),
        expires_at: nine() + Duration::days(7),
        set_with: &SetWith::default(),
        outside,
    };
    store::add(conn, &new, nine()).unwrap()
}

fn add(conn: &Connection, chat: i64, target: &Target) -> i64 {
    try_add(conn, chat, target, false).unwrap()
}

fn get(conn: &Connection, id: i64) -> Watch {
    store::get(conn, id, USER).unwrap().unwrap()
}

fn saw(price: f64) -> Saw {
    Saw {
        price: Some(price),
        words: "NIFTY is there".into(),
        outside: false,
    }
}

/// Web `TestCondition`.
#[test]
fn a_level_is_said_as_above_or_below_a_price() {
    for (when, above, price) in [
        ("above 24450", true, 24_450.0),
        ("Above 24,450.50", true, 24_450.5),
        ("below  980", false, 980.0),
    ] {
        assert_eq!(Level::parse(when), Ok(Level { above, price }), "{}", when);
    }
    for when in [
        "crosses 24450",
        "above",
        "above -5",
        "24450",
        "above 1e5",
        "above inf",
        "above 24450 twice",
        "",
    ] {
        let why = Level::parse(when).unwrap_err();
        assert_eq!(
            why, "Say when as \"above <price>\" or \"below <price>\".",
            "{}",
            when
        );
    }
    assert!(Level::parse("above 0").unwrap_err().contains("above zero"));
    let level = Level::parse("above 24450").unwrap();
    assert!(level.is_met_by(24_450.0) && !level.is_met_by(24_449.95));
    assert!(Level::parse("below 24450").unwrap().is_met_by(24_450.0));
    assert_eq!(level.words(), "at or above 24,450.00");
}

/// A price is shown with the digits of its tick, or one just below a level
/// reads as the level itself.
#[test]
fn a_price_keeps_the_digits_of_a_finer_tick() {
    for (price, said) in [
        (24_450.0, "24,450.00"),
        (24_452.3, "24,452.30"),
        (83.4525, "83.4525"),
        (0.000_012_5, "0.0000125"),
        (100.1 + 0.2, "100.30"),
    ] {
        assert_eq!(price_text(price), said);
    }
}

#[test]
fn a_watch_lasts_a_day_to_a_month() {
    assert_eq!(until(0, 7, nine()), Ok(nine() + Duration::days(7)));
    assert_eq!(until(30, 7, nine()), Ok(nine() + Duration::days(30)));
    for days in [-1, 31, i64::MAX] {
        let why = until(days, 7, nine()).unwrap_err();
        assert_eq!(why, "A watch lasts 1 to 30 days.");
    }
}

fn row(status: &str) -> Value {
    json!({
        "symbol": "NIFTY24DECFUT", "exchange": "NFO", "action": "buy", "quantity": 50,
        "order_status": status,
    })
}

/// Web `TestWords`.
#[test]
fn how_an_order_ended_is_said_in_one_line() {
    let mut filled = row("COMPLETE");
    filled["average_price"] = json!(24_398.5);
    assert_eq!(
        OrderState::of_row(&filled).ended_words("2504"),
        "Order 2504 (BUY 50 NIFTY24DECFUT, NFO) is complete: 50 filled at 24,398.50. You watched it for"
    );
    for (raw, status, ended) in [
        ("COMPLETE", "complete", true),
        ("Canceled", "cancelled", true),
        ("rejected", "rejected", true),
        ("trigger_pending", "trigger pending", false),
        ("open", "open", false),
    ] {
        let state = OrderState::of_row(&row(raw));
        assert_eq!((state.status.as_str(), state.has_ended()), (status, ended));
    }
    let update = |status: &str, filled: i64, reason: &str| {
        OrderState::of_update(&OrderUpdate {
            order_status: status.into(),
            quantity: Quantity::from(50),
            filled_quantity: Quantity::from(filled),
            rejection_reason: reason.into(),
            ..Default::default()
        })
    };
    let rejected = update("rejected", 0, "Insufficient\nmargin");
    assert_eq!(rejected.outcome(), "rejected: Insufficient margin");
    assert!(rejected.quotes_the_broker());
    assert!(!update("rejected", 0, "").quotes_the_broker());
    let part = update("cancelled", 20, "");
    assert_eq!(part.outcome(), "cancelled, 20 of 50 filled first");
    assert_eq!(update("complete", 50, "").outcome(), "complete");
    let long = update("rejected", 0, &"r".repeat(900)).ended_words(&"9".repeat(60));
    assert!(long.chars().count() <= 250, "{}", long);
}

/// A broker's words are shown without what cannot be seen and with no key.
#[test]
fn a_brokers_words_are_cleaned() {
    let key = ["sk-", "abcdefghijklmnopqrstuvwx"].concat();
    let state = OrderState::of_update(&OrderUpdate {
        order_status: "rejected".into(),
        rejection_reason: format!("no\u{202e} margin {}", key),
        ..Default::default()
    });
    let said = state.outcome();
    assert!(said.starts_with("rejected: no margin"), "{}", said);
    assert!(!said.contains(&key), "{}", said);
}

/// Web `test_a_chat_has_at_most_ten`.
#[tokio::test]
async fn a_chat_has_room_for_ten() {
    let t = app();
    let conn = t.ctx.sqlite.conn().unwrap();
    let deleted = try_add(&conn, 999, &above(24_450.0), false);
    assert_eq!(deleted, Err(check_backs::CHAT_DELETED.into()));
    let here = chat(&conn);
    let ids: Vec<i64> = (0..10)
        .map(|_| add(&conn, here, &above(24_450.0)))
        .collect();
    let full = try_add(&conn, here, &above(24_450.0), false);
    assert_eq!(full, Err("This chat already has 10 watches.".into()));
    // One that is paused is still one of them; one that ended is not.
    store::set_paused(&conn, ids[0], USER, true).unwrap();
    assert!(try_add(&conn, here, &above(24_450.0), false).is_err());
    assert!(store::cancel(&conn, ids[0], here, USER, nine()).unwrap());
    add(&conn, here, &above(24_450.0));
    for _ in 0..4 {
        let other = chat(&conn);
        for _ in 0..10 {
            add(&conn, other, &above(24_450.0));
        }
    }
    let of_bot = try_add(&conn, chat(&conn), &above(24_450.0), false);
    assert_eq!(of_bot, Err("This bot already has 50 watches.".into()));
}

/// Web `test_a_met_watch_fires_once_into_a_check_back_due_now`, also when
/// several things notice it at one moment.
#[tokio::test]
async fn a_watch_fires_once_into_a_check_back_due_now() {
    let t = app();
    let (here, id) = {
        let conn = t.ctx.sqlite.conn().unwrap();
        let here = chat(&conn);
        (here, add(&conn, here, &above(24_450.0)))
    };
    let fired: usize = std::thread::scope(|s| {
        let each = || {
            let conn = t.ctx.sqlite.conn().unwrap();
            usize::from(
                store::fire(&conn, id, &saw(24_452.3), nine())
                    .unwrap()
                    .is_some(),
            )
        };
        let all: Vec<_> = (0..4).map(|_| s.spawn(each)).collect();
        all.into_iter().map(|one| one.join().unwrap()).sum()
    });
    assert_eq!(fired, 1);
    let conn = t.ctx.sqlite.conn().unwrap();
    assert_eq!(get(&conn, id).status, "fired");
    let due = check_backs::due(&conn, USER, nine(), 10).unwrap();
    assert_eq!(due.len(), 1);
    assert_eq!(
        (due[0].watch, due[0].seen.as_deref(), due[0].note.as_str()),
        (Some(id), Some("NIFTY is there"), "Check the straddle")
    );
    assert!(store::of_chat(&conn, here, USER).unwrap().is_empty());
}

/// One that ended, was paused or ran out does not fire, whatever price had
/// met it: also after a long sleep, before anything has ended it.
#[tokio::test]
async fn only_one_that_is_on_and_in_time_fires() {
    let t = app();
    let conn = t.ctx.sqlite.conn().unwrap();
    let here = chat(&conn);
    let fire = |id, now| store::fire(&conn, id, &saw(24_452.3), now).unwrap();
    let paused = add(&conn, here, &above(24_450.0));
    store::set_paused(&conn, paused, USER, true).unwrap();
    assert_eq!(fire(paused, nine()), None);
    let dropped = add(&conn, here, &above(24_450.0));
    store::cancel(&conn, dropped, here, USER, nine()).unwrap();
    assert_eq!(fire(dropped, nine()), None);
    let old = add(&conn, here, &above(24_450.0));
    let after = nine() + Duration::days(7);
    assert_eq!(fire(old, after), None, "its time is over");
    assert!(check_backs::due(&conn, USER, after, 10).unwrap().is_empty());
    assert_eq!(store::expire(&conn, USER, after).unwrap(), [here]);
    assert!(store::expire(&conn, USER, after).unwrap().is_empty());
    let left = store::of_chat(&conn, here, USER).unwrap();
    let left: Vec<_> = left.iter().map(|w| (w.id, w.status.as_str())).collect();
    assert_eq!(left, [(paused, "expired"), (old, "expired")]);
    assert!(store::cancel(&conn, old, here, USER, after).unwrap());
    assert!(!store::cancel(&conn, old, here, USER, after).unwrap());
}

/// A note made after outside text, and a broker's own words, mark the chat
/// for good: in the same transaction as the row that holds them.
#[tokio::test]
async fn a_chat_is_marked_by_an_outside_note_and_by_a_brokers_words() {
    let t = app();
    let conn = t.ctx.sqlite.conn().unwrap();
    let marked = |chat| has_read_outside(&conn, chat).unwrap();
    for (by_note, by_words) in [(false, false), (true, false), (false, true)] {
        let here = chat(&conn);
        let id = try_add(&conn, here, &above(24_450.0), by_note).unwrap();
        assert_eq!(marked(here), by_note);
        let saw = Saw {
            outside: by_words,
            ..saw(24_452.3)
        };
        store::fire(&conn, id, &saw, nine()).unwrap().unwrap();
        assert_eq!(marked(here), by_note || by_words);
    }
    // Nothing of it stays where the row was not stored.
    let full = chat(&conn);
    for _ in 0..10 {
        add(&conn, full, &above(24_450.0));
    }
    try_add(&conn, full, &above(24_450.0), true).unwrap_err();
    assert!(!marked(full));
}

#[tokio::test]
async fn what_is_watched_is_read_by_kind_and_goes_with_its_chat() {
    let t = app();
    let conn = t.ctx.sqlite.conn().unwrap();
    let here = chat(&conn);
    let price = add(&conn, here, &above(24_450.0));
    let order = add(&conn, here, &of_order("2504", false, Some("one")));
    let ids = |rows: Vec<Watch>| rows.iter().map(|w| w.id).collect::<Vec<_>>();
    let prices = || ids(store::prices(&conn, USER, nine()).unwrap());
    let orders = || ids(store::orders(&conn, USER, nine()).unwrap());
    assert_eq!((prices(), orders()), (vec![price], vec![order]));
    conn.execute("UPDATE ag_builtin_bot SET automations_on = 0", [])
        .unwrap();
    // An order ends once, so it is still watched.
    assert_eq!((prices(), orders()), (vec![], vec![order]));
    conn.execute("UPDATE ag_builtin_bot SET automations_on = 1", [])
        .unwrap();
    switches::set_all_paused(&conn, true, nine()).unwrap();
    assert_eq!((prices(), orders()), (vec![], vec![order]));
    switches::set_all_paused(&conn, false, nine()).unwrap();
    assert_eq!((prices(), orders()), (vec![price], vec![order]));
    assert_eq!(
        ids(store::on(&conn, USER, Bots::Every).unwrap()),
        [price, order]
    );
    assert!(store::on(&conn, USER, Bots::One(Some(5)))
        .unwrap()
        .is_empty());
    assert!(store::prices(&conn, "other", nine()).unwrap().is_empty());
    assert_eq!(
        store::record_prices(&conn, &[(price, 24_401.0)], nine()).unwrap(),
        [here]
    );
    assert_eq!(get(&conn, price).last_price, Some(24_401.0));
    assert!(delete_conversation(&conn, here, USER).unwrap());
    let left: i64 = conn
        .query_row("SELECT COUNT(*) FROM ag_watch", [], |r| r.get(0))
        .unwrap();
    assert_eq!(left, 0);
}

/// The web's `watches.section`, and the sentence at quit.
#[tokio::test]
async fn the_bot_is_told_what_it_watches() {
    let t = app();
    let conn = t.ctx.sqlite.conn().unwrap();
    let here = chat(&conn);
    assert!(section(&conn, here, USER).unwrap().is_none());
    assert!(at_quit(&conn).unwrap().is_none());
    let price = add(&conn, here, &above(24_450.0));
    let order = add(&conn, here, &of_order("2504", true, None));
    store::set_paused(&conn, order, USER, true).unwrap();
    let told = section(&conn, here, USER).unwrap().unwrap();
    assert_eq!(
        (told.key.as_str(), told.title.as_str(), told.order),
        ("watches", "WATCHES YOU SET IN THIS CHAT", 996)
    );
    let lines: Vec<&str> = told.body.lines().collect();
    assert_eq!(
        lines[0],
        format!("- #{price} NIFTY (NSE_INDEX) at or above 24,450.00, last seen 24,380.00, until 09:00 IST on Tue 15 Dec: Check the straddle")
    );
    assert_eq!(
        lines[1],
        format!("- #{order} order 2504 (NIFTY, NSE_INDEX), until it ends or 09:00 IST on Tue 15 Dec (paused by the trader: not checked until they resume it): Check the straddle")
    );
    assert!(lines[2].contains("A watch places no order."));
    let quit = at_quit(&conn).unwrap().unwrap();
    assert!(quit.contains("watches 1 price"), "{}", quit);
}

/// The web's `watch_to_dict`, key for key.
#[tokio::test]
async fn a_row_reads_as_on_the_web() {
    let t = app();
    let conn = t.ctx.sqlite.conn().unwrap();
    let here = chat(&conn);
    let price = get(&conn, add(&conn, here, &above(24_450.0))).to_json();
    let order = add(&conn, here, &of_order("2504", false, Some("secret mark")));
    let order = get(&conn, order).to_json();
    assert_eq!(
        price,
        json!({
            "id": price["id"], "conversation_id": here, "symbol": "NIFTY",
            "exchange": "NSE_INDEX", "orderid": null, "condition": "above", "level": 24_450.0,
            "note": "Check the straddle", "status": "watching", "bot_id": null,
            "set_price": 24_380.0, "last_price": 24_380.0, "checked_at": null,
            "fired_price": null, "expires_at": "2026-12-15T03:30:00+00:00",
            "created_at": "2026-12-08T03:30:00+00:00", "ended_at": null, "send_to": [],
        })
    );
    assert_eq!(
        (&order["orderid"], &order["condition"], &order["level"]),
        (&json!("2504"), &json!("order"), &json!(0.0))
    );
    assert!(!order.to_string().contains("secret mark"));
}

/// The watches of a book of prices, and what was met.
struct Judged {
    prices: Prices,
    rows: Vec<Watch>,
}

fn judged(targets: &[Target]) -> (TestCtx, Judged) {
    let t = app();
    let rows = {
        let conn = t.ctx.sqlite.conn().unwrap();
        let here = chat(&conn);
        for target in targets {
            add(&conn, here, target);
        }
        store::prices(&conn, USER, nine()).unwrap()
    };
    let prices = Prices::default();
    prices.follow(&rows);
    (t, Judged { prices, rows })
}

impl Judged {
    fn heard(&self, price: f64) {
        self.prices.heard(NIFTY.0, NIFTY.1, price);
    }

    fn met(&self) -> Vec<(i64, Option<f64>)> {
        let met = self.prices.met();
        met.iter().map(|met| (met.watch, met.saw.price)).collect()
    }
}

/// Every price is judged as it comes: one that reached the level and went
/// back at once is the one the watch tells of.
#[tokio::test]
async fn a_price_that_was_there_for_a_moment_meets_the_watch() {
    let below = Target::Price(Level {
        above: false,
        price: 24_300.0,
    });
    let (_t, j) = judged(&[above(24_450.0), below, above(24_500.0)]);
    for price in [24_449.95, 24_452.3, 24_460.0, 24_390.0, 24_299.0, 24_400.0] {
        j.heard(price);
    }
    let (up, down) = (j.rows[0].id, j.rows[1].id);
    assert_eq!(j.met(), [(up, Some(24_452.3)), (down, Some(24_299.0))]);
    assert_eq!(
        j.prices.met()[0].saw.words,
        "NIFTY (NSE_INDEX) is at 24,452.30, at or above 24,450.00 as you watched for"
    );
    // It is not judged again, also where the rows were read before it was
    // stored as met.
    j.prices.follow(&j.rows);
    j.heard(24_480.0);
    assert_eq!(j.met().len(), 2);
    j.prices.settled(&[up]);
    assert_eq!(j.met(), [(down, Some(24_299.0))]);
}

#[tokio::test]
async fn what_is_no_price_or_of_something_else_meets_nothing() {
    let (_t, j) = judged(&[above(24_450.0)]);
    for price in [f64::NAN, f64::INFINITY, 0.0, -1.0] {
        j.heard(price);
    }
    j.prices.heard("NIFTY", "NSE", 99_999.0);
    j.prices.heard("BANKNIFTY", "NSE_INDEX", 99_999.0);
    assert!(j.met().is_empty());
    assert_eq!(
        j.prices.keys(),
        [(NIFTY.0.to_string(), NIFTY.1.to_string())]
    );
    j.prices.clear();
    j.heard(99_999.0);
    assert!(j.met().is_empty() && j.prices.keys().is_empty());
}

/// An instrument the feed says nothing of is asked for every 15 seconds, and
/// an answer older than what the feed said is not judged.
#[tokio::test]
async fn a_quiet_instrument_is_asked_for() {
    let (_t, j) = judged(&[above(24_450.0), above(24_500.0)]);
    tokio::time::pause();
    let key = (NIFTY.0.to_string(), NIFTY.1.to_string());
    assert_eq!(j.prices.quiet(50), std::slice::from_ref(&key), "once");
    assert!(j.prices.quiet(50).is_empty(), "it was just asked for");
    tokio::time::advance(Wait::from_secs(15)).await;
    assert!(j.prices.quiet(0).is_empty());
    assert_eq!(j.prices.quiet(50).len(), 1);
    let asked = Instant::now();
    tokio::time::advance(Wait::from_secs(1)).await;
    j.heard(24_400.0);
    j.prices.answered(&key, 24_452.0, asked);
    assert!(j.met().is_empty(), "the feed said a newer price");
    tokio::time::advance(Wait::from_secs(14)).await;
    assert!(j.prices.quiet(50).is_empty(), "the feed is not quiet");
    tokio::time::advance(Wait::from_secs(1)).await;
    assert_eq!(j.prices.quiet(50).len(), 1);
    j.prices.answered(&key, 24_452.0, Instant::now());
    assert_eq!(j.met().len(), 1);
}

/// Web `test_an_unmet_watch_keeps_watching_and_remembers_the_price`.
#[tokio::test]
async fn a_price_is_kept_only_where_it_is_another() {
    let (_t, j) = judged(&[above(24_450.0), above(24_500.0)]);
    let (one, two) = (j.rows[0].id, j.rows[1].id);
    j.heard(24_380.0);
    assert!(j.prices.moved().is_empty(), "as it was when they were set");
    j.heard(24_401.0);
    j.heard(24_410.5);
    assert_eq!(j.prices.moved(), [(one, 24_410.5), (two, 24_410.5)]);
    assert!(j.prices.moved().is_empty());
    // What is known stays when one of them goes.
    j.prices.follow(&j.rows[1..]);
    j.heard(24_410.5);
    assert!(j.prices.moved().is_empty());
    j.heard(24_420.0);
    assert_eq!(j.prices.moved(), [(two, 24_420.0)]);
}

/// The prices that are watched are read again as soon as a switch over them
/// changes, not at the next quiet look.
#[tokio::test]
async fn a_switch_over_automations_is_told_at_once() {
    let h = harness(vec![]).await;
    // The app's own reader of them would hear it first; it ends with the app.
    h.ctx().shutdown.cancel();
    tokio::time::sleep(Wait::from_millis(50)).await;
    let changed = &h.ctx().agent.watches().changed;
    for (method, path, body) in [
        ("PUT", "automations/pause", json!({"paused": true})),
        ("PATCH", "bots/builtin/automations", json!({"on": false})),
    ] {
        let path = format!("/agent/api/{}", path);
        let _ = tokio::time::timeout(Wait::ZERO, changed.notified()).await;
        let (s, v) = h.json(method, &path, Some(body)).await;
        assert_eq!(s, StatusCode::OK, "{}", v);
        let told = tokio::time::timeout(Wait::from_secs(5), changed.notified()).await;
        assert!(told.is_ok(), "{}", path);
    }
}
