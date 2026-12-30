//! Which strategy sent each order, as the Order Book and the Trade Book ask
//! for it (web `test/test_order_strategies.py`).

use super::*;
use crate::events::{ClosingOrder, Event, Mode};
use crate::strategy::book::{NO_STRATEGY, SCALPING_EXIT};

const SENDERS: &str = "/orders/strategies";
const LIVE: RunMode = RunMode::Live;
const SANDBOX: RunMode = RunMode::Sandbox;

/// OpenAlgo's record of an order it sent in Live.
fn tag(page: &Page, orderid: &str, strategy: &str) {
    let order = BookOrder {
        orderid,
        mode: LIVE,
        user_id: USER,
        strategy,
        symbol: "SBIN",
        exchange: "NSE",
        product: "CNC",
    };
    page.h.ctx().strategy.book.record_order(&order).unwrap();
}

/// An order of the sandbox's own book.
fn sandbox_order(page: &Page, orderid: &str, strategy: Option<&str>, status: &str) {
    let sandbox = &page.h.ctx().sandbox;
    let user = sandbox.user_id().to_string();
    let added = sandbox.db().with_conn(|conn| {
        conn.execute(
            "INSERT INTO sandbox_orders (orderid, user_id, strategy, symbol, exchange, action, \
             quantity, price_type, product, order_status, pending_quantity, order_timestamp, \
             update_timestamp) VALUES (?1, ?2, ?3, 'SBIN', 'NSE', 'BUY', 1, 'MARKET', 'CNC', ?4, \
             0, '2026-10-05 04:30:00', '2026-10-05 04:30:00')",
            rusqlite::params![orderid, user, strategy, status],
        )
    });
    added.unwrap();
}

async fn ask(page: &Page, mode: RunMode, orderids: &[&str]) -> Value {
    let body = json!({"mode": mode.as_str(), "orderids": orderids});
    let (status, answer) = page.post(SENDERS, body).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    assert_eq!(answer["matched"], true, "{answer}");
    answer
}

/// The order ids that have a name, with the names.
async fn names(page: &Page, mode: RunMode, orderids: &[&str]) -> Vec<(String, String)> {
    let answer = ask(page, mode, orderids).await;
    let orders = answer["orders"].as_array().unwrap();
    let text = |order: &Value, key: &str| order[key].as_str().unwrap().to_string();
    orders
        .iter()
        .map(|order| (text(order, "orderid"), text(order, "name")))
        .collect()
}

fn pairs(wanted: &[(&str, &str)]) -> Vec<(String, String)> {
    let own = |(id, name): &(&str, &str)| (id.to_string(), name.to_string());
    wanted.iter().map(own).collect()
}

/// The names once the strategy book has taken in what the bus told it.
async fn once_named(page: &Page, orderids: &[&str], wanted: &[(&str, &str)]) {
    let wanted = pairs(wanted);
    let mut found = Vec::new();
    // Up to ten seconds: a commit has taken two on a busy CI runner.
    for _ in 0..1_000 {
        found = names(page, LIVE, orderids).await;
        if found == wanted {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    assert_eq!(found, wanted);
}

/// Web `test_each_order_is_named_and_one_from_elsewhere_is_left_out`.
#[tokio::test]
async fn each_order_is_named_and_one_from_elsewhere_is_left_out() {
    let page = Page::new().await;
    tag(&page, "1", "EMA Cross");
    tag(&page, "2", "chart-trading");
    tag(&page, "3", NO_STRATEGY);
    let answer = ask(&page, LIVE, &["1", "2", "3", "from-the-brokers-app"]).await;
    let expected = json!({
        "status": "success",
        "mode": "live",
        "matched": true,
        "orders": [
            {"orderid": "1", "strategy": "EMA Cross", "name": "EMA Cross", "manual": false},
            {"orderid": "2", "strategy": "chart-trading", "name": "Charts", "manual": true},
            {"orderid": "3", "strategy": NO_STRATEGY, "name": "OpenAlgo", "manual": true},
        ],
    });
    assert_eq!(answer, expected);
    assert_eq!(names(&page, LIVE, &[]).await, []);
}

/// Web `test_one_order_number_in_live_and_in_sandbox_is_two_orders`.
#[tokio::test]
async fn one_order_number_in_live_and_in_sandbox_is_two_orders() {
    let page = Page::new().await;
    let both = "26123000000001";
    tag(&page, both, "Live one");
    sandbox_order(&page, both, Some("Sandbox one"), "complete");
    tag(&page, "2", "Only live");
    let live = pairs(&[(both, "Live one"), ("2", "Only live")]);
    assert_eq!(names(&page, LIVE, &[both, "2"]).await, live);
    let sandbox = pairs(&[(both, "Sandbox one")]);
    assert_eq!(names(&page, SANDBOX, &[both, "2"]).await, sandbox);
}

/// Web `test_an_order_from_before_the_modes_were_kept_apart_is_named`.
#[tokio::test]
async fn an_order_from_before_the_modes_were_kept_apart_is_named() {
    let page = Page::new().await;
    tag(&page, "1", "Old");
    tag(&page, "2", "Old");
    let conn = page.h.ctx().sqlite.conn().unwrap();
    conn.execute("UPDATE strategy_order_tags SET mode = 'undecided'", [])
        .unwrap();
    drop(conn);
    tag(&page, "2", "Newer");
    let wanted = pairs(&[("1", "Old"), ("2", "Newer")]);
    assert_eq!(names(&page, LIVE, &["1", "2"]).await, wanted);
}

/// Web `test_a_day_of_many_orders_is_read_whole`, as many as may be asked
/// for: the request, the read and the answer.
#[tokio::test]
async fn a_day_of_many_orders_is_read_whole() {
    let page = Page::new().await;
    let many: Vec<String> = (0..20_000).map(|n| format!("2612300000{n:05}")).collect();
    let mut conn = page.h.ctx().sqlite.conn().unwrap();
    let tx = conn.transaction().unwrap();
    for orderid in &many {
        tx.execute(
            "INSERT INTO strategy_order_tags (orderid, mode, user_id, strategy, symbol, \
             exchange, product, created_at) VALUES (?1, 'live', '', 'Scalper', 'SBIN', 'NSE', \
             'MIS', '2026-10-05 04:30:00.000000')",
            [orderid],
        )
        .unwrap();
    }
    tx.commit().unwrap();
    drop(conn);
    let asked: Vec<&str> = many.iter().map(String::as_str).collect();
    let found = names(&page, LIVE, &asked).await;
    assert_eq!(found.len(), many.len());
    assert!(found.iter().all(|(_, name)| name == "Scalper"));
}

/// Web `test_the_sandboxs_own_square_off_is_no_strategy` and
/// `test_no_order_of_the_sandbox_is_left_without_a_name`.
#[tokio::test]
async fn no_order_of_the_sandbox_is_left_without_a_name() {
    let page = Page::new().await;
    let orders = [
        (Some("EMA Cross"), "rejected", "EMA Cross", false),
        (Some("UI Exit Position"), "open", "Positions", true),
        (Some("AUTO_SQUARE_OFF"), "complete", "Square-off", true),
        (
            Some("Square-off"),
            "complete",
            "\"Square-off\" (strategy)",
            false,
        ),
        (Some(SCALPING_EXIT), "complete", "Scalping", true),
        (None, "complete", "OpenAlgo", true),
        (Some(" "), "complete", "OpenAlgo", true),
    ];
    let ids: Vec<String> = (1..=orders.len()).map(|n| n.to_string()).collect();
    for (id, (strategy, status, ..)) in ids.iter().zip(&orders) {
        sandbox_order(&page, id, *strategy, status);
    }
    let asked: Vec<&str> = ids.iter().map(String::as_str).collect();
    let answer = ask(&page, SANDBOX, &asked).await;
    let found: Vec<(&str, bool)> = answer["orders"]
        .as_array()
        .unwrap()
        .iter()
        .map(|order| (order["name"].as_str().unwrap(), order["manual"] == true))
        .collect();
    let wanted: Vec<(&str, bool)> = orders.iter().map(|o| (o.2, o.3)).collect();
    assert_eq!(found, wanted);
}

/// Web `test_trades_that_carry_another_number_than_their_order_are_not_matched`.
#[tokio::test]
async fn trades_that_carry_another_number_than_their_order_are_not_matched() {
    let page = Page::new().await;
    tag(&page, "1", "EMA Cross");
    sandbox_order(&page, "1", Some("EMA Cross"), "complete");
    let ctx = page.h.ctx();
    let mut session = ctx.get_broker_session().unwrap();
    session.broker_id = "fivepaisa".into();
    ctx.set_broker_session(Some(session));
    for (mode, trades, matched) in [
        (LIVE, json!(true), false),
        (LIVE, json!(false), true),
        (LIVE, json!(null), true),
        (SANDBOX, json!(true), true),
    ] {
        let asked = json!({"mode": mode.as_str(), "orderids": ["1"], "trades": trades});
        let (status, answer) = page.post(SENDERS, asked).await;
        assert_eq!(status, StatusCode::OK, "{answer}");
        let named = answer["orders"].as_array().unwrap().len();
        let found = (answer["matched"] == true, named);
        assert_eq!(found, (matched, usize::from(matched)), "{mode:?} {trades}");
    }
}

/// Web `test_a_question_that_makes_no_sense_is_refused`.
#[tokio::test]
async fn a_question_that_makes_no_sense_is_refused() {
    let page = Page::new().await;
    for asked in [
        json!(null),
        json!([]),
        json!({"orderids": ["1"]}),
        json!({"mode": "analyze", "orderids": ["1"]}),
        json!({"mode": "live"}),
        json!({"mode": "live", "orderids": "1"}),
        json!({"mode": "live", "orderids": [1]}),
        json!({"mode": "live", "orderids": [["1"]]}),
        json!({"mode": "live", "orderids": vec!["1"; 20_001]}),
    ] {
        let (status, answer) = page.post(SENDERS, asked).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{answer}");
        assert_eq!(answer["status"], "error");
    }
}

/// Web `test_a_record_that_cannot_be_read_is_not_an_empty_one`: that would
/// call every order Manual.
#[tokio::test]
async fn a_record_that_cannot_be_read_is_not_an_empty_one() {
    let page = Page::new().await;
    let conn = page.h.ctx().sqlite.conn().unwrap();
    conn.execute_batch("ALTER TABLE strategy_order_tags RENAME TO away")
        .unwrap();
    drop(conn);
    let sandbox = page.h.ctx().sandbox.db();
    let renamed =
        sandbox.with_conn(|conn| conn.execute_batch("ALTER TABLE sandbox_orders RENAME TO away"));
    renamed.unwrap();
    for mode in MODES {
        let asked = json!({"mode": mode.as_str(), "orderids": ["1"]});
        let (status, answer) = page.post(SENDERS, asked).await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{answer}");
        assert_eq!(answer.get("orders"), None);
    }
}

/// Web `test_the_order_of_the_close_button_is_named_after_its_page`.
#[tokio::test]
async fn the_order_of_the_close_button_is_named_after_its_page() {
    let page = Page::new().await;
    page.go_to(LIVE);
    let (status, body) = page.close(CLOSE, Some(json!("live"))).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let orderid = body["orderid"].as_str().unwrap();
    once_named(&page, &[orderid], &[(orderid, "Positions")]).await;
}

/// Desktop: whoever closes a whole position, its order is named after them.
/// The book ends the legs of a close, and once remembered every one of them
/// as the Close button's.
#[tokio::test]
async fn an_order_that_closes_a_position_is_named_after_who_sent_it() {
    let page = Page::new().await;
    for (orderid, placed_by) in [("1", SCALPING_EXIT), ("2", "Agent"), ("3", "")] {
        page.h.ctx().bus.publish(Event::PositionClosing {
            mode: Mode::Live,
            placed_by: placed_by.into(),
            symbol: "SBIN".into(),
            exchange: "NSE".into(),
            product: "MIS".into(),
            orders: vec![ClosingOrder {
                orderid: orderid.into(),
                quantity: 10.0,
            }],
        });
    }
    let wanted = [("1", "Scalping"), ("2", "Agent"), ("3", "OpenAlgo")];
    once_named(&page, &["1", "2", "3"], &wanted).await;
}

/// Three positions, and what the broker answers to the order for each.
fn three_positions(page: &Page, answers: [Result<&str, &str>; 3]) {
    let symbols = ["SBIN", "TCS", "INFY"];
    let rows = symbols.map(|symbol| row(symbol, &format!("{symbol}-EQ"), "NSE", symbol));
    page.h.mock.symbols.load(rows.to_vec());
    let held = symbols.map(|symbol| Position {
        symbol: symbol.into(),
        ..position(10)
    });
    *page.h.mock.positions.lock() = Some(Ok(held.to_vec()));
    let owned = answers.map(|a| a.map(str::to_string).map_err(str::to_string));
    *page.h.mock.order_ids.lock() = owned.into();
}

/// Web `test_the_orders_of_close_all_in_live_are_named_as_in_the_sandbox`
/// and `test_what_close_all_did_place_is_named_when_a_part_of_it_fails`.
#[tokio::test]
async fn the_orders_of_close_all_in_live_are_named_as_in_the_sandbox() {
    let all = ["101", "102", "103"];
    for refused in [None, Some(1)] {
        let page = Page::new().await;
        page.go_to(LIVE);
        let mut answers = all.map(Ok);
        if let Some(n) = refused {
            answers[n] = Err("Insufficient margin");
        }
        three_positions(&page, answers);
        let (status, body) = page.close(CLOSE_ALL, Some(json!("live"))).await;
        assert_eq!(status == StatusCode::OK, refused.is_none(), "{body}");
        let wanted: Vec<(&str, &str)> = answers
            .into_iter()
            .flatten()
            .map(|orderid| (orderid, "Square-off"))
            .collect();
        once_named(&page, &all, &wanted).await;
    }
}

fn sold(orderid: &str) -> BookFill<'_> {
    BookFill {
        orderid,
        mode: LIVE,
        filled_quantity: 10.0,
        average_price: 510.0,
        action: "SELL",
        completes_order: true,
    }
}

/// Web `test_an_order_of_close_all_in_live_changes_nothing_a_strategy_holds`:
/// only the name is recorded, whether its fill comes before or after it.
#[tokio::test]
async fn an_order_of_close_all_in_live_changes_nothing_a_strategy_holds() {
    for fills_first in [true, false] {
        let page = Page::new().await;
        page.go_to(LIVE);
        trade(&page, "1", "EMA Cross", 10.0, 500.0);
        let book = &page.h.ctx().strategy.book;
        let before = book.open_book(LIVE).unwrap();
        assert_eq!(before.legs[0].quantity, 10.0);
        if fills_first {
            book.apply_fill(&sold("101")).unwrap();
        }
        three_positions(&page, ["101", "102", "103"].map(Ok));
        page.close(CLOSE_ALL, Some(json!("live"))).await;
        once_named(&page, &["101"], &[("101", "Square-off")]).await;
        if !fills_first {
            book.apply_fill(&sold("101")).unwrap();
        }
        assert_eq!(
            book.open_book(LIVE).unwrap(),
            before,
            "first: {fills_first}"
        );
        assert_eq!(book.pending_fill_count().unwrap(), 0);
    }
}
