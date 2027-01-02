//! Fractions of a coin in the sandbox: exact sums, and nothing on the way
//! that cuts them (web test/test_sandbox_fractional_quantities.py,
//! openalgo#2908).
//!
//! Left out: the web's cases for a database that rounds as it saves (SQLite
//! keeps 15 digits) and for its watch of agent orders, which the desktop does
//! not have. What goes through `/api/v1` is in `sandbox_fractional_orders`, flows
//! are in `flow/nodes/orders/sandbox_tests.rs`, and the readers of a live size
//! are beside their code.

use crate::sandbox_support;

use openalgo_desktop_lib::events::{Event, Lane, OrderUpdate, Subscriber, Topic};
use openalgo_desktop_lib::quantity::Quantity;
use openalgo_desktop_lib::sandbox::replies::SmartOrderReply;
use openalgo_desktop_lib::sandbox::{
    GttRequest, ModifyRequest, OrderRequest, SmartOrderRequest, SymbolMeta, Tick,
};
use openalgo_desktop_lib::services::sandbox_export_service::{export, Export};
use parking_lot::Mutex;
use rust_decimal::Decimal;
use sandbox_support::*;
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::Duration;

const T: &str = "2026-10-12 14:00:00";
const RULE: &str = "Quantity must be a number above zero with at most 15 digits";

/// A size as a request writes it.
fn size(text: &str) -> Quantity {
    Quantity::read(&json!(text)).unwrap()
}

fn order(symbol: &str, action: &str, quantity: Quantity) -> OrderRequest {
    req(symbol, "CRYPTO", action, quantity, "MARKET", "NRML")
}

/// Buy or sell at the market.
async fn trade(env: &Env, symbol: &str, action: &str, (quantity, price): (Quantity, &str)) {
    env.ltp(symbol, "CRYPTO", price);
    let id = place(env, order(symbol, action, quantity)).await;
    assert_eq!(env.status(&id).await, "complete");
}

async fn rest(env: &Env, action: &str, (quantity, price): (Quantity, &str)) -> String {
    env.ltp(HUNDREDTHS, "CRYPTO", "100");
    let mut resting = limit(order(HUNDREDTHS, action, quantity), price);
    resting.price_type = "LIMIT".into();
    place(env, resting).await
}

async fn tick(env: &Env, symbol: &str, ltp: &str) {
    env.sb
        .on_tick(Tick::new(symbol, "CRYPTO", d(ltp)))
        .await
        .unwrap();
}

/// Signed size of a position and the margin it holds.
async fn held(env: &Env, symbol: &str, product: &str) -> (Quantity, Decimal) {
    let row = env.sb.position_row(symbol, "CRYPTO", product).await;
    row.unwrap()
        .map(|p| (p.quantity, p.margin_blocked))
        .unwrap_or_default()
}

fn to(quantity: Quantity) -> ModifyRequest {
    ModifyRequest {
        quantity: Some(quantity),
        ..ModifyRequest::default()
    }
}

const FLAT: (Quantity, Decimal) = (Quantity::ZERO, Decimal::ZERO);

// -- what an order may ask for -----------------------------------------------

#[tokio::test]
async fn a_multiple_of_the_lot_is_ordered_as_given() {
    for (symbol, quantity) in [
        (HUNDREDTHS, "0.01"),
        (HUNDREDTHS, "1"),
        (HUNDREDTHS, "3"),
        (HUNDREDTHS, "0.57"),
        (HUNDREDTHS, "1.15"),
        (THOUSANDTHS, "1"),
        (THOUSANDTHS, "0.007"),
        (COIN, "5"),
        (COIN, "5.0"),
    ] {
        let env = Env::at(T);
        env.ltp(symbol, "CRYPTO", "100");
        let id = place(&env, order(symbol, "BUY", size(quantity))).await;
        let row = env.sb.order_row(&id).await.unwrap().unwrap();
        assert_eq!(row.quantity, size(quantity));
        assert_eq!(row.filled_quantity, size(quantity));
        assert_eq!(held(&env, symbol, "NRML").await.0, size(quantity));
        env.shutdown().await;
    }
}

#[tokio::test]
async fn any_other_quantity_is_refused() {
    let env = Env::at(T);
    for (symbol, quantity, reason) in [
        (
            HUNDREDTHS,
            "0.015",
            "Quantity must be in multiples of lot size 0.01",
        ),
        (
            THOUSANDTHS,
            "0.0005",
            "Quantity must be in multiples of lot size 0.001",
        ),
        (COIN, "0.5", "Quantity must be in multiples of lot size 1"),
        (HUNDREDTHS, "0", "Missing required field: quantity"),
        (HUNDREDTHS, "-0.01", "Quantity must be positive"),
    ] {
        env.ltp(symbol, "CRYPTO", "100");
        let refused = env
            .sb
            .place_order(order(symbol, "BUY", size(quantity)))
            .await;
        let refused = refused.unwrap_err();
        assert_eq!((refused.http_status, &*refused.message), (400, reason));
    }
    assert_eq!(env.used().await, Decimal::ZERO);
    env.shutdown().await;
}

/// Web test_lots_multiplied_out_by_a_chart_are_the_lots_it_meant
#[tokio::test]
async fn lots_multiplied_out_by_a_chart_are_the_lots_it_meant() {
    for lots in [3, 35, 57, 1131] {
        let env = Env::at(T);
        let quantity = Quantity::read(&json!(f64::from(lots) * 0.01)).unwrap();
        trade(&env, HUNDREDTHS, "BUY", (quantity, "100")).await;
        let meant = Decimal::from(lots) * d("0.01");
        assert_eq!(Decimal::from(held(&env, HUNDREDTHS, "NRML").await.0), meant);
        env.shutdown().await;
    }
}

/// Web test_a_modify_to_such_a_quantity_is_refused_and_changes_nothing
#[tokio::test]
async fn a_modify_to_such_a_quantity_is_refused_and_changes_nothing() {
    let env = Env::at(T);
    let resting = rest(&env, "BUY", (size("0.05"), "90")).await;
    let before = (env.sb.order_row(&resting).await.unwrap(), env.used().await);
    for (quantity, reason) in [
        ("0.015", "Quantity must be in multiples of lot size 0.01"),
        ("0", RULE),
        ("-1", RULE),
    ] {
        let refused = env.sb.modify_order(&resting, to(size(quantity))).await;
        let refused = refused.unwrap_err();
        assert_eq!((refused.http_status, &*refused.message), (400, reason));
    }
    let after = (env.sb.order_row(&resting).await.unwrap(), env.used().await);
    assert_eq!(after, before);
    env.shutdown().await;
}

// -- sums --------------------------------------------------------------------

#[tokio::test]
async fn what_is_bought_and_sold_in_parts_ends_at_zero() {
    let env = Env::at(T);
    trade(&env, HUNDREDTHS, "BUY", (size("0.06"), "100")).await;
    let left = held(&env, HUNDREDTHS, "NRML").await;
    assert_eq!(left, (size("0.06"), d("0.60")));
    assert_eq!(env.used().await, d("0.60"));
    trade(&env, HUNDREDTHS, "SELL", (size("0.05"), "100")).await;
    let left = held(&env, HUNDREDTHS, "NRML").await;
    assert_eq!(left, (size("0.01"), d("0.10")));
    trade(&env, HUNDREDTHS, "SELL", (size("0.01"), "110")).await;
    assert_eq!(held(&env, HUNDREDTHS, "NRML").await, FLAT);
    assert_eq!(env.used().await, Decimal::ZERO);
    let funds = env.sb.funds_row().await.unwrap().unwrap();
    assert_eq!(funds.realized_pnl, d("0.10"));
    env.shutdown().await;
}

/// The next number below `below` of a fixed sequence.
fn pick(state: &mut u64, below: u64) -> u64 {
    *state = state
        .wrapping_mul(6_364_136_223_846_793_005)
        .wrapping_add(1_442_695_040_888_963_407);
    (*state >> 33) % below
}

/// Web test_random_trading_adds_up_and_ends_flat
#[tokio::test]
async fn random_trading_adds_up_and_ends_flat() {
    for (symbol, lot) in [(HUNDREDTHS, "0.01"), (THOUSANDTHS, "0.001"), (COIN, "1")] {
        for seed in 1..=4 {
            random_trading(symbol, d(lot), seed).await;
        }
    }
}

async fn random_trading(symbol: &str, lot: Decimal, seed: u64) {
    let env = Env::at(T);
    let mut state = seed;
    let lots = |state: &mut u64| {
        let count = Decimal::from(pick(state, 400) + 1);
        size(&(count * lot).to_string())
    };
    let mut net = Quantity::ZERO;
    for _ in 0..25 {
        let buys = pick(&mut state, 2) == 0;
        let action = if buys { "BUY" } else { "SELL" };
        let mut quantity = lots(&mut state);
        let price = ["99", "100", "101.5", "100.0371"][pick(&mut state, 4) as usize];
        if pick(&mut state, 10) < 4 {
            let away = if buys {
                d(price) - d("5")
            } else {
                d(price) + d("5")
            };
            env.ltp(symbol, "CRYPTO", price);
            let mut resting = limit(order(symbol, action, quantity), &away.to_string());
            resting.price_type = "LIMIT".into();
            let id = place(&env, resting).await;
            quantity = lots(&mut state);
            env.sb.modify_order(&id, to(quantity)).await.unwrap();
            if pick(&mut state, 10) < 3 {
                env.sb.cancel_order(&id).await.unwrap();
                continue;
            }
            tick(&env, symbol, &away.to_string()).await;
            assert_eq!(env.status(&id).await, "complete", "{symbol} {seed}");
        } else {
            trade(&env, symbol, action, (quantity, price)).await;
        }
        net += if buys { quantity } else { -quantity };
        let (quantity, margin) = held(&env, symbol, "NRML").await;
        assert_eq!(
            (quantity, margin),
            (net, env.used().await),
            "{symbol} {seed}"
        );
        env.assert_margin_consistent().await;
    }
    if net != 0 {
        let action = if net > 0 { "SELL" } else { "BUY" };
        trade(&env, symbol, action, (net.abs(), "100")).await;
    }
    assert_eq!(held(&env, symbol, "NRML").await, FLAT);
    assert_eq!(env.used().await, Decimal::ZERO, "{symbol} {seed}");
    env.shutdown().await;
}

/// Web test_profit_on_a_fraction_is_marked_and_booked_on_the_fraction
#[tokio::test]
async fn profit_on_a_fraction_is_marked_and_booked_on_the_fraction() {
    let env = Env::at(T);
    trade(&env, HUNDREDTHS, "BUY", (size("0.5"), "100")).await;
    env.ltp(HUNDREDTHS, "CRYPTO", "110");
    let book = env.sb.positionbook().await.unwrap();
    assert_eq!(book.data[0].pnl, 5.0);
    trade(&env, HUNDREDTHS, "SELL", (size("0.5"), "110")).await;
    let funds = env.sb.funds_row().await.unwrap().unwrap();
    assert_eq!(funds.realized_pnl, d("5"));
    env.shutdown().await;
}

// -- smart orders ------------------------------------------------------------

/// Web test_a_smart_order_trades_exactly_the_difference
#[tokio::test]
async fn a_smart_order_trades_exactly_the_difference() {
    for (before, target, trades) in [
        ("0", "0.5", Some("0.5")),
        ("0", "-0.5", Some("-0.5")),
        ("1", "0.5", Some("-0.5")),
        ("0.3", "0.1", Some("-0.2")),
        ("0.1", "0.3", Some("0.2")),
        ("0.5", "0.5", None),
        ("0.5", "0", Some("-0.5")),
        ("-0.5", "0", Some("0.5")),
        ("0.5", "-0.25", Some("-0.75")),
    ] {
        let env = Env::at(T);
        env.ltp(HUNDREDTHS, "CRYPTO", "100");
        let start = size(before);
        if start != 0 {
            let action = if start > 0 { "BUY" } else { "SELL" };
            trade(&env, HUNDREDTHS, action, (start.abs(), "100")).await;
        }
        let smart = SmartOrderRequest {
            symbol: HUNDREDTHS.into(),
            exchange: "CRYPTO".into(),
            product: "NRML".into(),
            action: "BUY".into(),
            position_size: size(target),
            price_type: "MARKET".into(),
            strategy: "test".into(),
            ..SmartOrderRequest::default()
        };
        let sent = match env.sb.place_smart_order(smart).await.unwrap() {
            SmartOrderReply::Placed(placed) => {
                let row = env.sb.order_row(&placed.orderid).await.unwrap().unwrap();
                let sells = row.action.as_str() == "SELL";
                Some(if sells { -row.quantity } else { row.quantity })
            }
            SmartOrderReply::NoAction(_) => None,
        };
        assert_eq!(sent, trades.map(size), "{before} to {target}");
        assert_eq!(held(&env, HUNDREDTHS, "NRML").await.0, size(target));
        env.shutdown().await;
    }
}

// -- closing -----------------------------------------------------------------

/// Web test_a_fraction_is_closed_by_close_and_by_the_square_off: the
/// desktop's square-off of everything is Close All.
#[tokio::test]
async fn a_fraction_is_closed_by_close_and_by_close_all() {
    let env = Env::at(T);
    trade(&env, HUNDREDTHS, "BUY", (size("0.57"), "100")).await;
    let closed = env.sb.close_position(HUNDREDTHS, "CRYPTO", "NRML").await;
    closed.unwrap();
    assert_eq!(held(&env, HUNDREDTHS, "NRML").await, FLAT);

    env.ltp(THOUSANDTHS, "CRYPTO", "100");
    let mut short = order(THOUSANDTHS, "SELL", size("0.57"));
    short.product = "MIS".into();
    place(&env, short).await;
    env.sb.close_all_positions().await.unwrap();
    assert_eq!(held(&env, THOUSANDTHS, "MIS").await, FLAT);
    assert_eq!(env.used().await, Decimal::ZERO);
    env.shutdown().await;
}

fn gtt(quantity: &str) -> GttRequest {
    GttRequest {
        trigger_type: "SINGLE".into(),
        symbol: HUNDREDTHS.into(),
        exchange: "CRYPTO".into(),
        action: "BUY".into(),
        product: "NRML".into(),
        quantity: size(quantity),
        pricetype: "LIMIT".into(),
        price: Some(d("111")),
        triggerprice_tg: Some(d("110")),
        ..GttRequest::default()
    }
}

/// Web test_the_daily_square_off_and_the_catch_up_leave_a_fraction_as_it_is
#[tokio::test]
async fn the_daily_square_off_and_the_catch_up_leave_a_fraction_as_it_is() {
    let env = Env::at(T);
    trade(&env, HUNDREDTHS, "BUY", (size("0.57"), "100")).await;
    env.ltp(THOUSANDTHS, "CRYPTO", "100");
    let mut short = order(THOUSANDTHS, "SELL", size("0.007"));
    short.product = "MIS".into();
    place(&env, short).await;
    let resting = rest(&env, "BUY", (size("0.05"), "90")).await;
    env.sb.place_gtt(gtt("0.25")).await.unwrap();
    let aged = env.sb.db().with_conn(|c| {
        c.execute(
            "UPDATE sandbox_positions SET created_at = '2026-01-01 00:00:00',
                updated_at = '2026-01-01 00:00:00'",
            [],
        )
    });
    assert_eq!(aged.unwrap(), 2);

    let books = || async {
        let legs = env.sb.gtt_orderbook(None).await.unwrap().data[0]
            .legs
            .clone();
        (
            held(&env, HUNDREDTHS, "NRML").await,
            held(&env, THOUSANDTHS, "MIS").await,
            env.sb.order_row(&resting).await.unwrap(),
            legs,
            (env.used().await, env.available().await),
        )
    };
    let before = books().await;
    assert_eq!((before.0 .0, before.1 .0), (size("0.57"), size("-0.007")));
    env.sb.square_off_now().await.unwrap();
    env.sb.catch_up().await.unwrap();
    assert_eq!(books().await, before);
    env.shutdown().await;
}

#[tokio::test]
async fn an_expired_fraction_settles_with_its_own_profit() {
    const FUTURE: &str = "LEDGERCENT12OCT26FUT";
    let mut listed = symbols();
    let hundredths = SymbolMeta {
        lotsize: d("0.01"),
        ..SymbolMeta::default()
    };
    listed.insert(FUTURE, "CRYPTO", hundredths);
    let env = Env::with_symbols(T, Arc::new(listed));
    trade(&env, FUTURE, "BUY", (size("0.25"), "100")).await;
    let marked = env
        .sb
        .db()
        .with_conn(|c| c.execute("UPDATE sandbox_positions SET ltp = '120'", []));
    assert_eq!(marked.unwrap(), 1);
    env.set_time("2026-10-13 10:00:00");
    env.sb.square_off_now().await.unwrap();
    assert_eq!(held(&env, FUTURE, "NRML").await, FLAT);
    let funds = env.sb.funds_row().await.unwrap().unwrap();
    assert_eq!(funds.realized_pnl, d("5"));
    env.shutdown().await;
}

// -- GTT ---------------------------------------------------------------------

#[tokio::test]
async fn a_gtt_keeps_a_fraction_until_its_order_fills() {
    let env = Env::at(T);
    env.ltp(HUNDREDTHS, "CRYPTO", "100");
    let placed = env.sb.place_gtt(gtt("0.5")).await.unwrap();
    let changed = env.sb.modify_gtt(&placed.trigger_id, gtt("0.25")).await;
    changed.unwrap();
    let book = serde_json::to_value(env.sb.gtt_orderbook(None).await.unwrap()).unwrap();
    assert_eq!(book["data"][0]["legs"][0]["quantity"], json!(0.25));
    tick(&env, HUNDREDTHS, "110").await;
    assert_eq!(held(&env, HUNDREDTHS, "NRML").await.0, size("0.25"));
    env.shutdown().await;
}

#[tokio::test]
async fn a_crypto_gtt_that_could_not_fire_is_refused() {
    let env = Env::at(T);
    env.ltp(HUNDREDTHS, "CRYPTO", "100");
    let placed = env.sb.place_gtt(gtt("0.5")).await.unwrap();
    for quantity in ["0.015", "0"] {
        for refused in [
            env.sb.place_gtt(gtt(quantity)).await,
            env.sb.modify_gtt(&placed.trigger_id, gtt(quantity)).await,
        ] {
            let refused = refused.unwrap_err();
            assert_eq!(
                (refused.http_status, &*refused.message),
                (400, "Quantity must be in multiples of lot size 0.01")
            );
        }
    }
    env.shutdown().await;
}

// -- everything that reads a quantity ----------------------------------------

fn field(reply: impl serde::Serialize, path: &str) -> Value {
    let reply = serde_json::to_value(reply).unwrap();
    reply
        .pointer(path)
        .unwrap_or_else(|| panic!("{path} in {reply}"))
        .clone()
}

/// The `Quantity` column of an export's first row.
async fn exported(env: &Env, which: Export) -> String {
    let csv = export(&env.sb, which).await.unwrap().unwrap();
    let mut rows = csv.lines().map(|line| line.split(',').collect::<Vec<_>>());
    let column = rows.next().unwrap().iter().position(|c| *c == "Quantity");
    rows.next().unwrap()[column.unwrap()].to_string()
}

#[tokio::test]
async fn every_book_and_export_shows_the_fraction_as_a_number() {
    let env = Env::at(T);
    env.ltp(HUNDREDTHS, "CRYPTO", "100");
    let filled = place(&env, order(HUNDREDTHS, "BUY", size("0.5"))).await;
    env.advance(1);
    rest(&env, "BUY", (size("0.25"), "90")).await;

    let book = env.sb.orderbook().await.unwrap();
    for (row, name, shown) in [
        (0, "quantity", 0.25),
        (0, "pending_quantity", 0.25),
        (1, "quantity", 0.5),
        (1, "filled_quantity", 0.5),
    ] {
        let path = format!("/data/orders/{row}/{name}");
        assert_eq!(field(&book, &path), json!(shown), "{path}");
    }
    let status = env.sb.order_status(&filled).await.unwrap();
    assert_eq!(field(&status, "/data/quantity"), json!(0.5));
    assert_eq!(field(&status, "/data/filled_quantity"), json!(0.5));
    let trades = env.sb.tradebook().await.unwrap();
    assert_eq!(field(&trades, "/data/0/quantity"), json!(0.5));
    assert_eq!(field(&trades, "/data/0/trade_value"), json!(50.0));
    let positions = env.sb.positionbook().await.unwrap();
    assert_eq!(field(&positions, "/data/0/quantity"), json!(0.5));
    let one = env.sb.open_position(HUNDREDTHS, "CRYPTO", "NRML").await;
    assert_eq!(field(one.unwrap(), "/quantity"), json!(0.5));
    let range = env.sb.report_range(None, None).unwrap();
    let costs = env.sb.cost_report(range).await.unwrap();
    assert_eq!(field(&costs, "/trades/0/quantity"), json!(0.5));
    assert_eq!(field(&costs, "/trades/0/turnover"), json!(50.0));
    let pnl = env.sb.mypnl().await.unwrap();
    assert_eq!(field(&pnl, "/data/positions/0/quantity"), json!(0.5));
    assert_eq!(field(&pnl, "/data/trades/0/quantity"), json!(0.5));
    assert_eq!(exported(&env, Export::Positions).await, "0.5");
    assert_eq!(exported(&env, Export::Trades).await, "0.5");
    env.shutdown().await;
}

/// Keeps the order updates announced.
#[derive(Default)]
struct Updates(Mutex<Vec<OrderUpdate>>);

#[async_trait::async_trait]
impl Subscriber for Updates {
    fn name(&self) -> &'static str {
        "fractional-updates"
    }

    fn topics(&self) -> Vec<Topic> {
        vec![Topic::OrderUpdate]
    }

    async fn handle(&self, event: Arc<Event>) {
        if let Event::OrderUpdate(update) = &*event {
            self.0.lock().push(update.clone());
        }
    }
}

impl Updates {
    /// Status, size and filled size of the first `count` updates of an order.
    async fn of(&self, orderid: &str, count: usize) -> Vec<(String, Quantity, Quantity)> {
        for _ in 0..200 {
            let seen: Vec<_> = self
                .0
                .lock()
                .iter()
                .filter(|u| u.orderid == orderid)
                .map(|u| (u.order_status.clone(), u.quantity, u.filled_quantity))
                .collect();
            if seen.len() >= count {
                return seen;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        panic!("{count} updates of {orderid} were not announced");
    }
}

/// Web test_a_touched_stop_and_a_fill_are_announced_with_their_fraction
#[tokio::test]
async fn a_touched_stop_and_a_fill_are_announced_with_their_fraction() {
    let env = Env::at(T);
    let updates = Arc::new(Updates::default());
    env.bus.subscribe(updates.clone(), Lane::Critical);
    env.ltp(HUNDREDTHS, "CRYPTO", "100");
    let mut stop = trigger(limit(order(HUNDREDTHS, "BUY", size("0.25")), "110"), "110");
    stop.price_type = "SL".into();
    let stop = place(&env, stop).await;
    tick(&env, HUNDREDTHS, "112").await;
    let quarter = size("0.25");
    assert_eq!(
        updates.of(&stop, 2).await,
        [
            ("trigger pending".to_string(), quarter, Quantity::ZERO),
            ("open".to_string(), quarter, Quantity::ZERO)
        ]
    );
    let bought = place(&env, order(HUNDREDTHS, "BUY", size("0.5"))).await;
    let half = size("0.5");
    assert_eq!(
        updates.of(&bought, 2).await,
        [
            ("open".to_string(), half, Quantity::ZERO),
            ("complete".to_string(), half, half)
        ]
    );
    env.shutdown().await;
}
