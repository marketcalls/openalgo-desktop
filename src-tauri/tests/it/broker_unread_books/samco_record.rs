//! What the scalping terminal makes of a size at Samco that is only certain
//! up to a part, or that its two books both leave out: the orders of the leg
//! are counted from it, and a stop is set, kept or removed by that count.
//!
//! The day's trades change both books, so each test says what Samco answers
//! before the order and after it.

use super::*;
use openalgo_desktop_lib::scalping::store::SlUpsert;
use std::time::Duration;

/// The order book with these filled orders of the option: number, side, size.
fn filled(orders: &[(&str, &str, u32)]) -> String {
    let row = |(number, side, quantity): &(&str, &str, u32)| {
        json!({
            "orderNumber": number, "exchange": "NFO", "tradingSymbol": "NIFTY26OCT24600CE",
            "transactionType": side, "productCode": "NRML", "orderType": "L",
            "totalQuanity": quantity.to_string(), "filledQuantity": quantity.to_string(),
            "unfilledQuantity": "0", "averagePrice": "100.00", "orderStatus": "Executed",
        })
    };
    let rows: Vec<Value> = orders.iter().map(row).collect();
    json!({"status": "Success", "orderBookDetails": rows}).to_string()
}

/// The option's row in one book: `quantity` below zero is a short position,
/// and 0 a closed one of which 75 were carried over.
fn row(quantity: i32) -> String {
    match quantity {
        0 => carried_over(&option_row("NRML", "BUY", 0)),
        q => option_row("NRML", if q > 0 { "BUY" } else { "SELL" }, q.unsigned_abs()),
    }
}

/// The app at Samco with the option in both books.
async fn holding(day: i32, net: i32) -> App {
    let app = samco_app((200, &row(net))).await;
    app.fake.route(DAY, 200, &row(day));
    app
}

impl App {
    /// What Samco answers from here on, `secs` later, and one pass of the
    /// order reconciler over it.
    async fn after(&self, secs: i64, (day, net): (i32, i32), orders: &[(&str, &str, u32)]) {
        self.clock.advance(chrono::Duration::seconds(secs));
        self.fake.route(DAY, 200, &row(day));
        self.fake.route(NET, 200, &row(net));
        self.fake.route("/order/orderBook", 200, &filled(orders));
        self.ctx.reconciler.pass().await;
    }

    /// A stop for a long (`BUY`) or short position at `level`, followed.
    pub(super) async fn protects(&self, side: &str, quantity: i64, level: f64) {
        let stop = SlUpsert {
            symbol: CALL.into(),
            exchange: "NFO".into(),
            product: "NRML".into(),
            mode: "live".into(),
            side: Some(side.into()),
            entry_price: Some(100.0),
            quantity: Some(quantity),
            initial_sl: Some(level),
            is_active: Some(true),
            ..SlUpsert::default()
        };
        self.ctx.scalping.store.upsert_sl(&stop).unwrap();
        // The stop is taken first, then its prices are asked for: there is no
        // feed here.
        let monitor = &self.ctx.scalping.monitor;
        let _ = tokio::time::timeout(Duration::from_secs(5), monitor.sync()).await;
        assert_eq!(monitor.leg_count(), 1);
    }

    /// The stops there are: the side each protects, and its level.
    fn stops(&self) -> Vec<(String, f64)> {
        let stops = self.ctx.scalping.store.active_sl(None).unwrap();
        let each = stops.into_iter();
        each.map(|s| (s.side, s.current_sl.or(s.initial_sl).unwrap_or_default()))
            .collect()
    }

    /// The page's Buy or Sell key, with a predefined stop-loss of 5 points
    /// from 100. Samco accepts it as `number`.
    async fn presses(&self, action: &str, quantity: u32, number: &str) {
        let accepted = json!({"status": "Success", "orderNumber": number});
        self.fake.route(self.place, 200, &accepted.to_string());
        let before = self.orders().len();
        let order = json!({"symbol": CALL, "exchange": "NFO", "action": action,
            "product": "NRML", "quantity": quantity,
            "predefined": {"sl": {"value": 5, "unit": "PTS"}, "price": 100}});
        let v = self.page("/scalping/api/order", order).await;
        assert_eq!(v["status"], "success", "{v}");
        assert_eq!(self.orders().len(), before + 1);
    }

    /// A price of the option, and what its stop does with it.
    async fn price(&self, ltp: f64) {
        let monitor = &self.ctx.scalping.monitor;
        monitor.process_tick(CALL, "NFO", ltp).await;
        monitor.wait_idle().await;
    }
}

fn stop(side: &str, level: f64) -> Vec<(String, f64)> {
    vec![(side.to_string(), level)]
}

/// 75 carried over, sold, and bought again: both books can have nothing of it
/// while 75 are held. Close All names the position. One that was only sold is
/// closed, and is not named for the rest of the day.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn close_all_at_samco_names_what_was_sold_and_bought_again() {
    const SOLD: (&str, &str, u32) = ("261003000000101", "SELL", 75);
    const BOUGHT: (&str, &str, u32) = ("261003000000102", "BUY", 75);
    let not_listed = r#"{"status":"Success","positionDetails":[]}"#;
    let mut wrong = Vec::new();
    for net in [&*row(0), not_listed] {
        for (orders, held) in [(&[SOLD, BOUGHT][..], true), (&[SOLD], false)] {
            let app = holding(0, 0).await;
            app.fake.route(NET, 200, net);
            app.fake.route("/order/orderBook", 200, &filled(orders));
            let (status, said, sent) = app.press_close_all().await;
            let right = if held {
                status == "error" && said.contains(CALL)
            } else {
                status == "success" && said == "Closed 0 scalping position(s)"
            };
            if !(right && sent.is_empty()) {
                wrong.push(format!("{orders:?}, NET {net}: {status}, {said}, {sent:?}"));
            }
            app.shutdown().await;
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// The stop of such a position stays when its price is reached: half a minute
/// of zeros removed it, with 75 held.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_stop_at_samco_stays_when_its_position_was_sold_and_bought_again() {
    let app = holding(0, 0).await;
    let both = [
        ("261003000000101", "SELL", 75),
        ("261003000000102", "BUY", 75),
    ];
    app.fake.route("/order/orderBook", 200, &filled(&both));
    app.protects("BUY", 75, 95.0).await;
    for _ in 0..3 {
        app.price(90.0).await;
        app.clock.advance(chrono::Duration::seconds(31));
    }
    assert_eq!(app.stops(), stop("BUY", 95.0));
    assert!(app.orders().is_empty());
    app.shutdown().await;
}

/// 225 short, 75 of them carried over: 75 is certain. The Buy key takes back
/// 150, so 75 stay short. Counted from the certain 75, they were 75 long, and
/// the predefined stop for a long took the place of the short's.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_buy_at_samco_leaves_the_stop_of_the_short_that_is_left() {
    for books in [(-75, -75), (0, -75)] {
        let app = holding(-225, -75).await;
        app.protects("SELL", 225, 105.0).await;
        app.presses("BUY", 150, "261003000000201").await;
        let orders = [
            ("261003000000101", "SELL", 150),
            ("261003000000201", "BUY", 150),
        ];
        for secs in [1, 31] {
            app.after(secs, books, &orders).await;
            assert_eq!(app.stops(), stop("SELL", 105.0), "{books:?}, {secs} s");
        }
        app.shutdown().await;
    }
}

/// 150 long, 75 of them carried over, and all of it sold with the Sell key:
/// nothing is held, and no stop for a short is set.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_sell_of_everything_at_samco_sets_no_stop() {
    let app = holding(150, 75).await;
    app.presses("SELL", 150, "261003000000201").await;
    let orders = [
        ("261003000000101", "BUY", 75),
        ("261003000000201", "SELL", 150),
    ];
    for secs in [1, 31] {
        app.after(secs, (0, 0), &orders).await;
        assert_eq!(app.stops(), Vec::new(), "{secs} s");
    }
    app.shutdown().await;
}

/// 150 long, 75 of them certain: F6 sells 75, and the page says that more may
/// be open. The trader sets the stop of what is left, and it is saved.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_stop_set_after_f6_at_samco_is_saved() {
    let app = after_f6().await;
    let body = json!({"symbol": CALL, "exchange": "NFO", "product": "NRML", "side": "BUY",
        "quantity": 75, "entry_price": 100, "initial_sl": 96});
    let v = app.page("/scalping/api/sl", body).await;
    assert_eq!(v["status"], "success", "{v}");
    assert_eq!(app.stops(), stop("BUY", 96.0));
    app.shutdown().await;
}

/// The Sell key after that takes from what is left. Counted from the certain
/// 75, which F6 has sold, it opened a short, and that one's stop took the
/// place of the long's.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_sell_after_f6_at_samco_leaves_the_stop_of_what_is_left() {
    let app = after_f6().await;
    app.presses("SELL", 75, "261003000000202").await;
    assert_eq!(app.stops(), stop("BUY", 95.0));
    app.shutdown().await;
}

/// 150 long with a stop at 95, 75 of them carried over, and what F6 has sold
/// of it: 75, filled a second ago.
async fn after_f6() -> App {
    let app = holding(75, 150).await;
    app.protects("BUY", 150, 95.0).await;
    let (_, said, sent) = app.press_close_all().await;
    assert_eq!(sent, super::sent("SELL", 75), "{said}");
    let orders = [
        ("261003000000101", "BUY", 75),
        ("261003000000201", "SELL", 75),
    ];
    app.after(1, (0, 75), &orders).await;
    app
}
