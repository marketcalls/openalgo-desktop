//! The Positions page's own routes: who holds which position, and the two
//! closes, which act only in the mode the trader was looking at (web
//! `test/test_position_strategies.py`).

mod orders;
mod pages;
mod terminal;

use super::*;
use crate::brokers::common::symbols::tests::row;
use crate::brokers::mock::MockCall;
use crate::brokers::types::{MasterContract, Position, Quote};
use crate::db::sqlite::symbol::store_master;
use crate::services::master_contract_service::load_cached;
use crate::services::order_service::{self, Route};
use crate::strategy::book::{BookFill, BookOrder};
use crate::strategy::RunMode;

struct Page {
    h: H,
    cookie: String,
    csrf: String,
}

const CLOSE: &str = "/close_position";
const CLOSE_ALL: &str = "/close_all_positions";
const SETTLE: &str = "/positions/strategies/undecided";

fn position(quantity: i32) -> Position {
    Position {
        symbol: "SBIN".into(),
        exchange: "NSE".into(),
        product: "MIS".into(),
        quantity,
        average_price_basis: None,
        overnight_quantity: 0,
        average_price: 500.0,
        ltp: 510.0,
        pnl: 0.0,
        realized_pnl: 0.0,
        unrealized_pnl: 0.0,
        buy_quantity: quantity.max(0),
        buy_value: 0.0,
        sell_quantity: 0,
        sell_value: 0.0,
    }
}

impl Page {
    /// Signed in, with 100 SBIN held at the broker and as many in the
    /// sandbox.
    async fn new() -> Self {
        let h = H::new();
        h.setup();
        h.connect_broker();
        let sbin = row("SBIN", "SBIN-EQ", "NSE", "3045");
        h.mock.symbols.load(vec![sbin.clone()]);
        let master = MasterContract::new(vec![sbin]);
        let mut conn = h.ctx().sqlite.conn().unwrap();
        store_master(&mut conn, "zerodha", h.ctx().now(), &master).unwrap();
        drop(conn);
        load_cached(h.ctx(), "zerodha").await.unwrap();
        let quote = Quote {
            symbol: "SBIN".into(),
            exchange: "NSE".into(),
            ltp: 510.0,
            ..Default::default()
        };
        h.mock.set_quote(quote);
        *h.mock.positions.lock() = Some(Ok(vec![position(100)]));
        let (cookie, csrf) = h.session(true);
        let page = Self { h, cookie, csrf };
        page.go_to(RunMode::Sandbox);
        let order = json!({
            "strategy": "EMA Cross", "symbol": "SBIN", "exchange": "NSE", "action": "BUY",
            "product": "MIS", "pricetype": "MARKET", "quantity": 100, "price": 0.0,
            "trigger_price": 0.0, "disclosed_quantity": 0,
        });
        let bought = order_service::place_order(page.h.ctx(), &order, Route::INTERNAL).await;
        assert_eq!(bought.status, 200, "{}", bought.body);
        page
    }

    fn go_to(&self, mode: RunMode) {
        let sandbox = mode == RunMode::Sandbox;
        self.h.ctx().sqlite.set_analyze_mode(sandbox).unwrap();
    }

    async fn post(&self, path: &str, body: Value) -> (StatusCode, Value) {
        let request = with_session(post_json(path, body), &self.cookie, Some(&self.csrf));
        self.h.json(request).await
    }

    async fn close(&self, path: &str, mode: Option<Value>) -> (StatusCode, Value) {
        let mut body = if path == CLOSE {
            json!({"symbol": "SBIN", "exchange": "NSE", "product": "MIS"})
        } else {
            json!({})
        };
        if let Some(mode) = mode {
            body["mode"] = mode;
        }
        self.post(path, body).await
    }

    async fn held(&self, query: &str) -> (StatusCode, Value) {
        let path = format!("/positions/strategies{query}");
        self.h
            .json(with_session(get(&path), &self.cookie, None))
            .await
    }

    /// Where an exit was sent, by the mode it went to.
    async fn exits(&self) -> Vec<RunMode> {
        let calls = self.h.mock.calls.lock().clone();
        let live = calls
            .iter()
            .any(|call| matches!(call, MockCall::PlaceOrder(_) | MockCall::CloseAll));
        let open = self
            .h
            .ctx()
            .sandbox
            .open_position("SBIN", "NSE", "MIS")
            .await;
        let mut exits = Vec::new();
        if live {
            exits.push(RunMode::Live);
        }
        if open.unwrap().quantity == 0 {
            exits.push(RunMode::Sandbox);
        }
        exits
    }
}

const MODES: [RunMode; 2] = [RunMode::Live, RunMode::Sandbox];

/// Web `test_a_close_goes_to_the_mode_openalgo_is_in`.
#[tokio::test]
async fn a_close_goes_to_the_mode_openalgo_is_in() {
    for path in [CLOSE, CLOSE_ALL] {
        for mode in MODES {
            for named in [Some(json!(mode.as_str())), None] {
                let page = Page::new().await;
                page.go_to(mode);
                let (status, body) = page.close(path, named.clone()).await;
                let about = format!("{path} {mode:?} {named:?}: {body}");
                assert_eq!(status, StatusCode::OK, "{about}");
                assert_eq!(page.exits().await, [mode], "{about}");
            }
        }
    }
}

/// Web `test_a_close_pressed_in_the_other_mode_closes_nothing`.
#[tokio::test]
async fn a_close_pressed_in_the_other_mode_closes_nothing() {
    for path in [CLOSE, CLOSE_ALL] {
        for (shown, now, label) in [
            (RunMode::Sandbox, RunMode::Live, "Live"),
            (RunMode::Live, RunMode::Sandbox, "Sandbox"),
        ] {
            let page = Page::new().await;
            page.go_to(now);
            let (status, body) = page.close(path, Some(json!(shown.as_str()))).await;
            assert_eq!(status, StatusCode::CONFLICT, "{path}: {body}");
            let refusal = json!({
                "status": "error",
                "code": "mode_changed",
                "mode": now.as_str(),
                "message": format!("OpenAlgo is now in {label} mode. Nothing was closed."),
            });
            assert_eq!(body, refusal);
            assert!(page.exits().await.is_empty(), "{path}");
        }
    }
}

/// Web `test_a_close_that_names_no_known_mode_closes_nothing`.
#[tokio::test]
async fn a_close_that_names_no_known_mode_closes_nothing() {
    let page = Page::new().await;
    page.go_to(RunMode::Live);
    for path in [CLOSE, CLOSE_ALL] {
        for unknown in [
            json!("analyze"),
            json!("undecided"),
            json!(""),
            json!("LIVE"),
            json!(null),
            json!(true),
            json!(["live"]),
        ] {
            let (status, body) = page.close(path, Some(unknown.clone())).await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{path} {unknown}: {body}");
        }
    }
    assert!(page.exits().await.is_empty());
}

/// Web `test_a_close_never_reaches_a_mode_that_was_switched_to_while_it_was_sent`:
/// the mode is read once, and what sends the exit is told the answer.
#[tokio::test]
async fn a_close_never_reaches_a_mode_that_was_switched_to_while_it_was_sent() {
    let sbin = json!({"strategy": "UI Exit Position", "symbol": "SBIN", "exchange": "NSE",
        "product": "MIS"});
    for whole_account in [false, true] {
        for decided in MODES {
            let page = Page::new().await;
            // Read before the switch.
            let sandbox = decided == RunMode::Sandbox;
            let since = if sandbox {
                RunMode::Live
            } else {
                RunMode::Sandbox
            };
            page.go_to(since);
            let ctx = page.h.ctx();
            let reply = if whole_account {
                order_service::close_all_decided(ctx, &json!({}), Route::INTERNAL, sandbox).await
            } else {
                order_service::close_one_decided(ctx, &sbin, sandbox).await
            };
            assert_eq!(reply.status, 200, "{}", reply.body);
            assert_eq!(page.exits().await, [decided], "all: {whole_account}");
        }
    }
}

/// Web `test_close_all_needs_no_body`.
#[tokio::test]
async fn close_all_needs_no_body() {
    let page = Page::new().await;
    page.go_to(RunMode::Live);
    let request = Request::builder()
        .method(Method::POST)
        .uri(CLOSE_ALL)
        .body(Body::empty())
        .unwrap();
    let request = with_session(request, &page.cookie, Some(&page.csrf));
    let (status, body) = page.h.json(request).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(page.exits().await, [RunMode::Live]);
}

fn trade(page: &Page, orderid: &str, strategy: &str, quantity: f64, price: f64) {
    let book = &page.h.ctx().strategy.book;
    let order = BookOrder {
        orderid,
        mode: RunMode::Live,
        user_id: USER,
        strategy,
        symbol: "SBIN",
        exchange: "NSE",
        product: "MIS",
    };
    book.record_order(&order).unwrap();
    let fill = BookFill {
        orderid,
        mode: RunMode::Live,
        filled_quantity: quantity,
        average_price: price,
        action: "BUY",
        completes_order: true,
    };
    book.apply_fill(&fill).unwrap();
}

/// Web `test_the_answer_names_each_strategys_part_of_a_position` and
/// `test_pages_are_alone_together_until_a_strategy_has_a_part`.
#[tokio::test]
async fn the_answer_names_who_holds_each_part_of_a_position() {
    let page = Page::new().await;
    trade(&page, "1", "RSI Dip", 40.0, 500.0);
    trade(&page, "2", "chart-trading", 60.0, 505.0);
    let (status, body) = page.held("?mode=live").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let leg = |(strategy, name): (&str, &str), quantity: f64, average_price: f64| {
        let manual = strategy != name;
        json!({
            "symbol": "SBIN", "exchange": "NSE", "product": "MIS", "strategy": strategy,
            "name": name, "manual": manual, "quantity": quantity, "newest": quantity,
            "average_price": average_price, "today_realized_pnl": 0.0, "alone": false,
            "own_figures": manual, "confirmed": true,
        })
    };
    let strategy = leg(("RSI Dip", "RSI Dip"), 40.0, 500.0);
    let own = leg(("chart-trading", "Charts"), 60.0, 505.0);
    let expected = json!({
        "status": "success", "mode": "live", "undecided": [], "legs": [strategy, own],
    });
    assert_eq!(body, expected);
}

/// Web `test_a_read_names_live_or_sandbox`.
#[tokio::test]
async fn a_read_names_live_or_sandbox() {
    let page = Page::new().await;
    for query in ["", "?mode=analyze", "?mode=undecided"] {
        let (status, body) = page.held(query).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{query}: {body}");
    }
}

/// Web `test_a_book_that_cannot_be_read_is_an_error_and_not_an_empty_answer`:
/// an empty one would say that the trader placed every position by hand.
#[tokio::test]
async fn a_book_that_cannot_be_read_is_an_error_and_not_an_empty_answer() {
    let page = Page::new().await;
    let conn = page.h.ctx().sqlite.conn().unwrap();
    conn.execute_batch("ALTER TABLE strategy_positions RENAME TO away")
        .unwrap();
    drop(conn);
    let (status, body) = page.held("?mode=live").await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{body}");
    assert_eq!(body["status"], "error");
    assert_eq!(body.get("legs"), None);
}

fn undecided(page: &Page, strategy: &str, product: &str) {
    let conn = page.h.ctx().sqlite.conn().unwrap();
    conn.execute(
        "INSERT INTO strategy_positions (user_id, strategy, symbol, exchange, product, mode, \
         quantity, average_price, trade_date, updated_at) VALUES (?1, ?2, 'SBIN', 'NSE', ?3, \
         'undecided', 50.0, 400.0, '2026-09-01', '2026-09-01 05:00:00.000000')",
        [USER, strategy, product],
    )
    .unwrap();
}

/// Web `test_a_position_of_an_unknown_mode_is_asked_about_and_not_claimed`
/// and `test_the_trader_settles_their_own_positions_only`.
#[tokio::test]
async fn a_position_of_an_unknown_mode_is_asked_about_until_it_is_settled() {
    let page = Page::new().await;
    undecided(&page, "Old one", "NRML");
    undecided(&page, "UI Exit Position", "");
    let asked = json!([{"strategy": "Old one", "name": "Old one", "symbol": "SBIN",
        "exchange": "NSE", "product": "NRML", "quantity": 50.0}]);
    let (_, live) = page.held("?mode=live").await;
    assert_eq!((&live["legs"], &live["undecided"]), (&json!([]), &asked));

    let answer = json!({"strategy": "Old one", "mode": "live"});
    let (status, body) = page.post(SETTLE, answer).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body, json!({"status": "success", "settled": 1}));
    let (_, live) = page.held("?mode=live").await;
    assert_eq!(live["undecided"], json!([]));
    assert_eq!(live["legs"][0]["strategy"], "Old one");
    let (_, sandbox) = page.held("?mode=sandbox").await;
    assert!(!sandbox.to_string().contains("Old one"), "{sandbox}");
}

/// Web `test_an_answer_that_is_not_one_settles_nothing`.
#[tokio::test]
async fn an_answer_that_is_not_one_settles_nothing() {
    let page = Page::new().await;
    undecided(&page, "Old one", "NRML");
    for body in [
        json!(null),
        json!([]),
        json!({}),
        json!({"strategy": "Old one"}),
        json!({"mode": "live"}),
        json!({"strategy": "", "mode": "live"}),
        json!({"strategy": ["Old one"], "mode": "live"}),
        json!({"strategy": "Old one", "mode": ["live"]}),
        json!({"strategy": "Old one", "mode": "analyze"}),
        json!({"strategy": "Old one", "mode": "undecided"}),
    ] {
        let (status, answer) = page.post(SETTLE, body.clone()).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{body}: {answer}");
    }
    let book = &page.h.ctx().strategy.book;
    let (_, left) = book.counted_legs(RunMode::Live, Some("Old one")).unwrap();
    assert_eq!(left, 1);
}
