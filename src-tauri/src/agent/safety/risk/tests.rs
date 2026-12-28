//! The guard against the web's own verdicts.
//!
//! `tests/fixtures/agent/risk_vectors.json` was recorded by running the
//! web's `RiskGuard` (`scripts/agent/capture_web_orders.py`): sessions of
//! checks, claims, releases and commits on a fixed clock, with every
//! verdict field the model and the audit trail read. The desktop's pure
//! guard must give the same answer at every step.

use super::book::{Book, Moment};
use super::*;
use crate::agent::safety::limits::RiskLimits;
use chrono::{DateTime, Duration, Utc};
use rust_decimal::Decimal;
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::str::FromStr;

mod repeats;

const VECTORS: &str = include_str!("../../../../tests/fixtures/agent/risk_vectors.json");

fn set(v: &Value) -> BTreeSet<String> {
    v.as_array()
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

fn dec(v: &Value) -> Decimal {
    Decimal::from_str(v.as_str().unwrap_or("0")).unwrap_or_default()
}

fn limits_of(l: &Value) -> RiskLimits {
    RiskLimits {
        trading_enabled: l["trading_enabled"].as_bool().unwrap_or(false),
        require_analyzer_mode: l["require_analyzer_mode"].as_bool().unwrap_or(false),
        max_orders_per_session: l["max_orders_per_session"].as_i64().unwrap_or(0),
        max_order_quantity: l["max_order_quantity"].as_i64().unwrap_or(0),
        max_order_value: dec(&l["max_order_value"]),
        max_price_deviation_pct: dec(&l["max_price_deviation_pct"]),
        duplicate_order_window_seconds: l["duplicate_order_window_seconds"].as_i64().unwrap_or(0),
        allowed_exchanges: set(&l["allowed_exchanges"]),
        allowed_products: set(&l["allowed_products"]),
        symbol_allowlist: set(&l["symbol_allowlist"]),
        symbol_blocklist: set(&l["symbol_blocklist"]),
        max_funds_utilization_pct: dec(&l["max_funds_utilization_pct"]),
        allow_bulk_destructive: l["allow_bulk_destructive"].as_bool().unwrap_or(false),
        kill_switch_engaged: l["kill_switch"].as_bool().unwrap_or(false),
        kill_switch_file: "<kill_switch_file>".into(),
        kill_switch_path: PathBuf::from("<kill_switch_file>"),
    }
}

fn answer(v: &Verdict) -> Value {
    let mut d = v.as_dict();
    if let Some(details) = d["details"].as_object_mut() {
        if details.contains_key("claim_token") {
            details.insert("claim_token".into(), json!("<claim_token>"));
        }
    }
    d["message"] = json!(v.as_message());
    d
}

fn at(start: DateTime<Utc>, step: &Value) -> DateTime<Utc> {
    let seconds = step["at"].as_f64().unwrap_or(0.0);
    start + Duration::microseconds((seconds * 1_000_000.0).round() as i64)
}

fn obj(v: &Value) -> Map<String, Value> {
    v.as_object().cloned().unwrap_or_default()
}

/// An order approved and checked at the same moment.
fn at_once(now: DateTime<Utc>) -> Moment {
    Moment { approved: now, now }
}

/// One step of a recorded session, run on the desktop's guard.
fn run_step(
    limits: &RiskLimits,
    file: bool,
    book: &mut Book,
    verdicts: &mut Vec<Option<Verdict>>,
    step: &Value,
    now: DateTime<Utc>,
) -> Value {
    let gate = Gate {
        kill_switch_file_present: file,
        analyzer_mode: step["analyzer_mode"].as_bool(),
    };
    let token = format!("token-{}", verdicts.len());
    let token = step["claim"]
        .as_bool()
        .unwrap_or(true)
        .then_some(token.as_str());
    let v = match step["call"].as_str().unwrap_or("") {
        "check_order" => check_order(
            limits,
            &gate,
            book,
            &obj(&step["args"]),
            at_once(now),
            token,
        ),
        "check_basket" => {
            let legs = step["legs"].as_array().cloned().unwrap_or_default();
            check_basket(
                limits,
                &gate,
                book,
                &legs,
                &step["available_funds"],
                at_once(now),
                token,
            )
        }
        "check_destructive" => {
            check_destructive(limits, &gate, &step["operation"], obj(&step["details"]))
        }
        call => {
            let of = step["of"].as_u64().unwrap_or(0) as usize;
            let target = verdicts[of].clone().expect("a verdict to settle");
            let done = if call == "release" {
                release(book, &target)
            } else {
                settle(book, &target, now, true)
            };
            verdicts.push(None);
            return json!(done);
        }
    };
    let out = answer(&v);
    verdicts.push(Some(v));
    out
}

/// The web's recordings leave most orders without an outcome, which its guard
/// does not look at. Here an order without one is still on its way, so what a
/// recording never settles was answered at once.
fn answered_at_once(book: &mut Book, steps: &[Value], i: usize, v: &Verdict, now: DateTime<Utc>) {
    let settled = steps[i..]
        .iter()
        .any(|s| s["of"].as_u64() == Some(i as u64));
    if !settled {
        settle(book, v, now, true);
    }
}

#[test]
fn every_verdict_matches_the_webs() {
    let vectors: Value = serde_json::from_str(VECTORS).unwrap();
    let start: DateTime<Utc> = vectors["start"].as_str().unwrap().parse().unwrap();
    let mut steps_run = 0;
    for case in vectors["cases"].as_array().unwrap() {
        let name = case["name"].as_str().unwrap();
        let limits = limits_of(&case["limits"]);
        let file = case["limits"]["kill_switch_file_present"]
            .as_bool()
            .unwrap();
        let mut book = Book::default();
        let mut verdicts = Vec::new();
        let steps = case["steps"].as_array().unwrap();
        for (i, step) in steps.iter().enumerate() {
            let now = at(start, step);
            let got = run_step(&limits, file, &mut book, &mut verdicts, step, now);
            if let Some(Some(v)) = verdicts.last() {
                answered_at_once(&mut book, steps, i, v, now);
            }
            assert_eq!(got, step["expect"], "case '{}' step {}", name, i);
            assert_eq!(
                json!(book.orders_claimed),
                step["orders_claimed"],
                "case '{}' step {} count",
                name,
                i
            );
            steps_run += 1;
        }
    }
    assert!(steps_run > 100, "{} steps", steps_run);
}

/// The 24 codes, as the web's `RiskCode` lists them, and every one of them
/// reached by a recorded verdict.
#[test]
fn the_refusal_codes_are_the_webs_twenty_four() {
    let web = [
        "ok",
        "kill_switch",
        "trading_disabled",
        "analyzer_required",
        "analyzer_unknown",
        "invalid_arguments",
        "invalid_symbol",
        "symbol_blocked",
        "symbol_not_allowed",
        "exchange_not_allowed",
        "product_not_allowed",
        "invalid_action",
        "invalid_price_type",
        "invalid_price",
        "invalid_quantity",
        "quantity_exceeded",
        "session_cap_reached",
        "duplicate_order",
        "notional_exceeded",
        "price_deviation",
        "insufficient_funds",
        "empty_basket",
        "unknown_operation",
        "bulk_operation_not_allowed",
    ];
    let ours: Vec<&str> = RiskCode::ALL.iter().map(|c| c.as_str()).collect();
    assert_eq!(ours, web);
    let vectors: Value = serde_json::from_str(VECTORS).unwrap();
    let reached: BTreeSet<String> = vectors["cases"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|c| c["steps"].as_array().unwrap().iter())
        .filter_map(|s| s["expect"]["code"].as_str().map(str::to_string))
        .collect();
    for code in web {
        assert!(
            reached.contains(code),
            "no recorded verdict reaches {}",
            code
        );
    }
}

/// The eleven rules run in the web's order: with every rule failing at
/// once, each refusal appears only when every earlier rule passes.
#[test]
fn the_eleven_rules_run_in_order() {
    let base = |trading| {
        let mut l = RiskLimits::defaults(std::path::Path::new("/data"));
        l.trading_enabled = trading;
        l
    };
    let mut l = base(true);
    l.kill_switch_engaged = true;
    l.require_analyzer_mode = true;
    l.symbol_blocklist.insert("SBIN".into());
    l.allowed_exchanges.remove("NSE");
    l.allowed_products.remove("MIS");
    l.max_order_quantity = 1;
    l.max_orders_per_session = 0;
    l.max_order_value = Decimal::from(1);
    l.max_funds_utilization_pct = Decimal::ZERO;
    let order = json!({"symbol": "SBIN", "exchange": "NSE", "action": "BUY", "quantity": 10,
        "product": "MIS", "price_type": "LIMIT", "price": 200, "ltp": 100, "available_funds": 1});
    let order = obj(&order);
    let gate = |file, analyzer| Gate {
        kill_switch_file_present: file,
        analyzer_mode: analyzer,
    };
    let now = Utc::now();
    let mut seen = Vec::new();
    fn lift(l: &mut RiskLimits, step: usize) {
        match step {
            0 => l.kill_switch_engaged = false,
            1 => {}
            2 => l.require_analyzer_mode = false,
            3 => {
                l.symbol_blocklist.clear();
            }
            4 => {
                l.allowed_exchanges.insert("NSE".into());
            }
            5 => {
                l.allowed_products.insert("MIS".into());
            }
            6 => l.max_order_quantity = 100,
            7 => l.max_orders_per_session = 20,
            8 => l.max_order_value = Decimal::from(10_000_000),
            9 => l.max_price_deviation_pct = Decimal::ONE_HUNDRED,
            _ => {}
        }
    }
    for step in 0..11 {
        let file = step < 2;
        let v = check_order(
            &l,
            &gate(file, Some(false)),
            &mut Book::default(),
            &order,
            at_once(now),
            Some("t"),
        );
        seen.push(v.code.as_str());
        lift(&mut l, step);
    }
    assert_eq!(
        seen,
        [
            "kill_switch",
            "kill_switch",
            "analyzer_required",
            "symbol_blocked",
            "exchange_not_allowed",
            "product_not_allowed",
            "quantity_exceeded",
            "session_cap_reached",
            "notional_exceeded",
            "price_deviation",
            "insufficient_funds"
        ]
    );
    let trading_off = base(false);
    assert_eq!(
        check_order(
            &trading_off,
            &gate(false, None),
            &mut Book::default(),
            &order,
            at_once(now),
            None
        )
        .code,
        RiskCode::TradingDisabled
    );
}

fn modify_limits() -> RiskLimits {
    let mut l = RiskLimits::defaults(std::path::Path::new("/data"));
    l.trading_enabled = true;
    l.max_order_quantity = 100;
    l
}

fn modified(quantity: i64, price: f64, ltp: Option<f64>) -> Map<String, Value> {
    let order = json!({"orderid": "A1", "symbol": "SBIN", "exchange": "NSE", "action": "BUY",
        "quantity": quantity, "product": "MIS", "pricetype": "LIMIT", "price": price,
        "trigger_price": 0.0});
    modify_args(&obj(&order), ltp.map(Value::from).as_ref())
}

/// The order being modified, as the order book reports it.
fn held() -> ExistingOrder {
    ExistingOrder {
        orderid: "A1".into(),
        symbol: "SBIN".into(),
        exchange: "NSE".into(),
        action: "BUY".into(),
        product: "MIS".into(),
    }
}

fn open() -> Gate {
    Gate {
        kill_switch_file_present: false,
        analyzer_mode: Some(false),
    }
}

/// D-007: the web let a modify raise a quantity or move a price past every
/// limit, because it ran only the gate. The desktop checks the modified
/// order's exchange, product, quantity, notional and price deviation.
#[test]
fn a_modified_order_meets_the_quantity_price_and_notional_rules() {
    let l = modify_limits();
    let details = |q: i64| obj(&json!({"orderid": "A1", "quantity": q}));
    let v = check_modify(
        &l,
        &open(),
        &modified(101, 100.0, Some(100.0)),
        &held(),
        details(101),
    );
    assert_eq!(v.code, RiskCode::QuantityExceeded, "{:?}", v);
    let v = check_modify(
        &l,
        &open(),
        &modified(10, 120.0, Some(100.0)),
        &held(),
        details(10),
    );
    assert_eq!(v.code, RiskCode::PriceDeviation, "{:?}", v);
    assert_eq!(
        v.reason,
        "The order price 120.0 is 20.00% away from the last traded price 100.0, beyond the 5% limit."
    );
    let v = check_modify(
        &l,
        &open(),
        &modified(100, 6000.0, Some(6000.0)),
        &held(),
        details(100),
    );
    assert_eq!(v.code, RiskCode::NotionalExceeded, "{:?}", v);
    let v = check_modify(
        &l,
        &open(),
        &modified(10, 101.0, None),
        &held(),
        details(10),
    );
    assert!(v.allowed, "{:?}", v);
    assert_eq!(v.reason, "modify_order passed every risk check.");
    assert_eq!(v.details["operation"], "modify_order");
    assert_eq!(v.details["orderid"], "A1");
    assert_eq!(
        v.details["warnings"],
        json!(["No last traded price for SBIN, so the price-deviation check was skipped."])
    );
    // The web's check (the gate alone) let the first one through.
    assert!(check_destructive(&l, &open(), &json!("modify_order"), details(101)).allowed);
}

/// Security review (2026-10-27): the checks run on the order being
/// modified, not on what the model says it is. A change naming another
/// symbol, exchange, side or product is refused, and the order's own
/// symbol meets the blocklist.
#[test]
fn a_modify_is_checked_against_the_order_it_changes() {
    let l = modify_limits();
    let mut other = held();
    other.symbol = "TCS".into();
    other.product = "cnc".into();
    let v = check_modify(
        &l,
        &open(),
        &modified(10, 100.0, Some(100.0)),
        &other,
        Map::new(),
    );
    assert_eq!(v.code, RiskCode::InvalidArguments, "{:?}", v);
    assert_eq!(
        v.reason,
        "Order A1 is BUY TCS on NSE under CNC, but this change names symbol SBIN (the order has TCS), product MIS (the order has CNC). A modification keeps the order's own symbol, exchange, side and product; restate the change with the order's values."
    );
    assert_eq!(v.details["fields"], json!(["symbol", "product"]));
    let mut blocked = modify_limits();
    blocked.symbol_blocklist.insert("SBIN".into());
    let v = check_modify(
        &blocked,
        &open(),
        &modified(10, 100.0, Some(100.0)),
        &held(),
        Map::new(),
    );
    assert_eq!(v.code, RiskCode::SymbolBlocked, "{:?}", v);
}

#[test]
fn a_modify_never_claims_and_still_meets_the_gate() {
    let mut l = modify_limits();
    l.max_orders_per_session = 0;
    assert!(
        check_modify(
            &l,
            &open(),
            &modified(10, 100.0, Some(100.0)),
            &held(),
            Map::new()
        )
        .allowed
    );
    let killed = Gate {
        kill_switch_file_present: true,
        analyzer_mode: None,
    };
    assert_eq!(
        check_modify(
            &l,
            &killed,
            &modified(10, 100.0, Some(100.0)),
            &held(),
            Map::new()
        )
        .code,
        RiskCode::KillSwitch
    );
}

/// Security review (2026-10-27): the same order restated with a price
/// written another way, or a price its type ignores, is still the same
/// order to the duplicate window. The web's fingerprint let each of these
/// through as new.
#[test]
fn a_restated_order_is_still_a_duplicate() {
    let mut l = RiskLimits::defaults(std::path::Path::new("/data"));
    l.trading_enabled = true;
    let open = Gate {
        kill_switch_file_present: false,
        analyzer_mode: Some(true),
    };
    let now = Utc::now();
    let order = |extra: Value| {
        let mut o = json!({"symbol": "SBIN", "exchange": "NSE", "action": "BUY", "quantity": 10,
            "product": "MIS", "ltp": 100});
        if let (Some(o), Some(e)) = (o.as_object_mut(), extra.as_object()) {
            o.extend(e.clone());
        }
        obj(&o)
    };
    let pairs = [
        (
            json!({"price_type": "LIMIT", "price": 100}),
            json!({"price_type": "LIMIT", "price": "100.0"}),
        ),
        (
            json!({"price_type": "LIMIT", "price": 100.5}),
            json!({"price_type": "limit", "price": "100.50", "trigger_price": 9}),
        ),
        (
            json!({"price_type": "MARKET", "price": 5}),
            json!({"price_type": "MARKET", "price": 7, "trigger_price": 3}),
        ),
        (
            json!({"price_type": "SL-M", "trigger_price": 99, "price": 5}),
            json!({"price_type": "SLM", "trigger_price": "99.00"}),
        ),
        (
            json!({"price_type": "SL", "price": 101, "trigger_price": 100}),
            json!({"price_type": "SL", "price": "101.000", "trigger_price": 100.0}),
        ),
        (
            json!({"quantity": 10}),
            json!({"quantity": "10", "symbol": " sbin ", "exchange": "nse", "action": "buy", "product": "mis"}),
        ),
    ];
    for (first, second) in pairs {
        let mut book = Book::default();
        let a = check_order(
            &l,
            &open,
            &mut book,
            &order(first.clone()),
            at_once(now),
            Some("a"),
        );
        assert!(a.allowed, "{:?}", a);
        let b = check_order(
            &l,
            &open,
            &mut book,
            &order(second.clone()),
            at_once(now),
            Some("b"),
        );
        assert_eq!(
            b.code,
            RiskCode::DuplicateOrder,
            "{} then {}",
            first,
            second
        );
    }
    // A price the type does use still tells two orders apart.
    let mut book = Book::default();
    let limit = |p: f64| order(json!({"price_type": "LIMIT", "price": p}));
    assert!(check_order(&l, &open, &mut book, &limit(100.0), at_once(now), Some("a")).allowed);
    assert!(check_order(&l, &open, &mut book, &limit(100.5), at_once(now), Some("b")).allowed);
}

/// openalgo#2621: an order another chat was just allowed is refused here
/// when both go the same way, or when where either went is not known; the
/// smallest age is the one told.
#[test]
fn another_chats_order_counts_unless_it_went_the_other_way() {
    let mut l = RiskLimits::defaults(std::path::Path::new("/data"));
    l.trading_enabled = true;
    l.require_analyzer_mode = false;
    let now = Utc::now();
    let args = obj(
        &json!({"symbol": "SBIN", "exchange": "NSE", "action": "BUY", "quantity": 1, "product": "MIS"}),
    );
    let gate = |analyzer_mode| Gate {
        kill_switch_file_present: false,
        analyzer_mode,
    };
    for (theirs, mine, refused) in [
        (Some(false), Some(false), true),
        (Some(true), Some(true), true),
        (Some(true), Some(false), false),
        (Some(false), Some(true), false),
        (None, Some(false), true),
        (Some(true), None, true),
    ] {
        let mut other = Book::default();
        let sent = now - Duration::seconds(4);
        let v = check_order(
            &l,
            &gate(theirs),
            &mut other,
            &args,
            at_once(sent),
            Some("a"),
        );
        assert!(v.allowed, "{:?}", v);
        let mut book = Book {
            other_chats: vec![other],
            ..Book::default()
        };
        let v = check_order(&l, &gate(mine), &mut book, &args, at_once(now), Some("b"));
        assert_eq!(!v.allowed, refused, "{:?} then {:?}: {:?}", theirs, mine, v);
        if refused {
            assert_eq!(v.code, RiskCode::DuplicateOrder);
            assert_eq!(v.details["seconds_ago"], 4.0);
            assert_eq!(v.details["other_chat"], true);
        }
    }
}

/// A check reads the time, then waits for the database. The order that went
/// ahead of it meanwhile carries the later time, and is the same order.
#[test]
fn an_order_allowed_while_the_check_waited_is_a_duplicate() {
    let mut l = RiskLimits::defaults(std::path::Path::new("/data"));
    l.trading_enabled = true;
    l.require_analyzer_mode = false;
    let window = l.duplicate_order_window_seconds;
    let now = Utc::now();
    let args = obj(
        &json!({"symbol": "SBIN", "exchange": "NSE", "action": "BUY", "quantity": 1, "product": "MIS"}),
    );
    let live = Gate {
        kill_switch_file_present: false,
        analyzer_mode: Some(false),
    };
    for (later, refused) in [
        (Duration::milliseconds(40), true),
        (Duration::seconds(window) - Duration::milliseconds(1), true),
        // The clock was set back: not this order's wait.
        (Duration::seconds(window), false),
    ] {
        let mut theirs = Book::default();
        let v = check_order(
            &l,
            &live,
            &mut theirs,
            &args,
            at_once(now + later),
            Some("a"),
        );
        assert!(v.allowed, "{:?}", v);
        assert!(settle(&mut theirs, &v, now + later, true));
        let own = theirs.clone();
        let in_another_chat = Book {
            other_chats: vec![theirs],
            ..Book::default()
        };
        for mut book in [own, in_another_chat] {
            let v = check_order(&l, &live, &mut book, &args, at_once(now), Some("b"));
            assert_eq!(!v.allowed, refused, "{:?}: {:?}", later, v);
            if refused {
                assert_eq!(v.code, RiskCode::DuplicateOrder);
                assert_eq!(v.details["seconds_ago"], 0.0);
            }
        }
    }
}
