//! What the scalping terminal makes of a size at Samco that is only certain
//! up to a part, or that its two books both leave out: the orders of the leg
//! are counted from it, and a stop is set, kept or removed by that count.
//!
//! The day's trades change both books, so each test says what Samco answers
//! before the order and after it.

use super::*;
use crate::scalping::strategy_shares::{a_workflow_bought, reports, shares_in};
use openalgo_desktop_lib::events::{Event, Lane, StopNotice, Subscriber, Topic};
use openalgo_desktop_lib::scalping::store::SlUpsert;
use openalgo_desktop_lib::strategy::RunMode;
use std::sync::Mutex;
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
        self.after_lists(secs, (&row(day), &row(net)), orders).await;
    }

    /// The same with the two lists as Samco writes them.
    async fn after_lists(&self, secs: i64, (day, net): (&str, &str), orders: &[(&str, &str, u32)]) {
        self.clock.advance(chrono::Duration::seconds(secs));
        self.fake.route(DAY, 200, day);
        self.fake.route(NET, 200, net);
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

    /// The trader closes the option in one of `CLOSES`: the answer's status
    /// and message.
    async fn closes_by(&self, way: &str, quantity: u32) -> (String, String) {
        let contract = json!({"symbol": CALL, "exchange": "NFO", "product": "NRML",
            "action": "SELL", "quantity": quantity});
        let v = match way {
            "F6" => self.page("/scalping/api/close_all", json!({})).await,
            "the row" => self.page("/scalping/api/close_leg", contract).await,
            _ => self.page("/close_position", contract).await,
        };
        let text = |v: &Value| v.as_str().unwrap_or_default().to_string();
        (text(&v["status"]), text(&v["message"]))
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

/// The ways to close it: Close All, its row, and the Positions page.
const CLOSES: [&str; 3] = ["F6", "the row", "the Positions page"];

/// What the trader is told of the stops, in its order.
#[derive(Default)]
struct Told(Mutex<Vec<String>>);

#[async_trait::async_trait]
impl Subscriber for Told {
    fn name(&self) -> &'static str {
        "test_told"
    }

    fn topics(&self) -> Vec<Topic> {
        vec![Topic::ScalpingStopExit]
    }

    async fn handle(&self, event: Arc<Event>) {
        if let Event::ScalpingStop(notice) = &*event {
            self.0.lock().unwrap().push(notice.text.clone());
        }
    }
}

impl Told {
    /// How many messages so far have all of `words` in them. Each subscriber
    /// gets the events in their order, so the last one is sent here.
    async fn count(&self, app: &App, words: &[&str]) -> usize {
        const LAST: &str = "that is all";
        app.ctx.bus.publish(Event::ScalpingStop(StopNotice {
            text: LAST.into(),
            ..StopNotice::default()
        }));
        for _ in 0..200 {
            let told = self.0.lock().unwrap().clone();
            if told.last().is_some_and(|t| t == LAST) {
                let named = told.iter().filter(|t| words.iter().all(|w| t.contains(w)));
                return named.count();
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        panic!("the events did not come");
    }
}

/// A list without the option.
const NOT_LISTED: &str = r#"{"status":"Success","positionDetails":[]}"#;

/// 75 carried over, sold, and bought again: both books can have nothing of it
/// while 75 are held. Close All names the position. One that was only sold is
/// closed, and is not named for the rest of the day.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn close_all_at_samco_names_what_was_sold_and_bought_again() {
    const SOLD: (&str, &str, u32) = ("261003000000101", "SELL", 75);
    const BOUGHT: (&str, &str, u32) = ("261003000000102", "BUY", 75);
    let mut wrong = Vec::new();
    for net in [&*row(0), NOT_LISTED] {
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

/// 225 bought today and sold with two presses of the Sell key, while the DAY
/// list still shows all of it: the NET list shows 150, and then nothing. The
/// smaller of two sizes was what the first Sell had left, so it was taken for
/// proof, and the next exit began on a list that was behind. Neither F6 nor the
/// stop sends anything, and F6 does not say that it has closed something.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_two_sells_at_samco_have_closed_is_not_sold_again() {
    const FIRST: (&str, &str, u32) = ("261003000000201", "SELL", 75);
    const SECOND: (&str, &str, u32) = ("261003000000202", "SELL", 150);
    let mut wrong = Vec::new();
    for by in ["F6", "the row", "the stop"] {
        let app = holding(225, 225).await;
        app.protects("BUY", 225, 95.0).await;
        app.presses("SELL", 75, FIRST.0).await;
        app.after(1, (225, 150), &[FIRST]).await;
        app.clock.advance(chrono::Duration::seconds(1));
        app.presses("SELL", 150, SECOND.0).await;
        let lists = (&*row(225), NOT_LISTED);
        app.after_lists(1, lists, &[FIRST, SECOND]).await;
        let said = if by == "the stop" {
            app.price(90.0).await;
            app.clock.advance(chrono::Duration::seconds(3));
            app.price(90.0).await;
            String::new()
        } else {
            let (status, said) = app.closes_by(by, 225).await;
            format!("{status}, {said}")
        };
        if app.orders().len() != 2 || said.starts_with("success") {
            wrong.push(format!("{by}: {said}, sent {:?}", app.orders()));
        }
        app.shutdown().await;
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// The same with one press: the stop sells the other 150 once, and nothing at
/// its next try three seconds later.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_stop_after_one_sell_at_samco_sells_the_rest_once() {
    let app = holding(225, 225).await;
    app.protects("BUY", 225, 95.0).await;
    let sold = ("261003000000201", "SELL", 75);
    app.presses("SELL", 75, sold.0).await;
    app.after(1, (225, 150), &[sold]).await;
    let exit = json!({"status": "Success", "orderNumber": "261003000000202"});
    app.fake.route(app.place, 200, &exit.to_string());
    app.price(90.0).await;
    let sales = [sent("SELL", 75), sent("SELL", 150)].concat();
    assert_eq!(app.orders(), sales);
    let orders = [sold, ("261003000000202", "SELL", 150)];
    let lists = (&*row(225), NOT_LISTED);
    app.after_lists(1, lists, &orders).await;
    for secs in [2, 3, 3] {
        app.clock.advance(chrono::Duration::seconds(secs));
        app.price(90.0).await;
    }
    assert_eq!(app.orders(), sales);
    app.shutdown().await;
}

/// 150 carried over and 75 bought today, and the Sell key has sold 75: both
/// lists show the 150 that are left. What was held before the Sell is not
/// known, so for half a minute an exit counts it off once more and sends 75.
/// None of the ways to close says that the position is closed.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_close_at_samco_says_what_it_did_not_send() {
    let mut wrong = Vec::new();
    for way in CLOSES {
        let app = holding(225, 150).await;
        app.presses("SELL", 75, "261003000000202").await;
        let orders = [
            ("261003000000201", "BUY", 75),
            ("261003000000202", "SELL", 75),
        ];
        app.after(4, (150, 150), &orders).await;
        let (status, said) = app.closes_by(way, 150).await;
        let told = ["75 was sent", "75 more may still be open"];
        let told = status == "error" && told.iter().all(|part| said.contains(part));
        let sales = [sent("SELL", 75), sent("SELL", 75)].concat();
        if !told || app.orders() != sales {
            wrong.push(format!("{way}: {status}, {said}, sent {:?}", app.orders()));
        }
        app.shutdown().await;
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// The smaller of the two sizes is sent: every way to close says that more may
/// be open, as Close All does, and none of them that it is closed.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn every_close_at_samco_says_when_more_may_be_open() {
    let mut wrong = Vec::new();
    for way in CLOSES {
        let app = holding(75, 150).await;
        app.protects("BUY", 150, 95.0).await;
        let (status, said) = app.closes_by(way, 75).await;
        let told = ["75 was sent", "may still be open", "Samco's app"];
        let told = status == "error" && told.iter().all(|part| said.contains(part));
        if !told || app.orders() != sent("SELL", 75) {
            wrong.push(format!("{way}: {status}, {said}, sent {:?}", app.orders()));
        }
        app.shutdown().await;
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// 150 held, 75 sold with the Sell key and bought again. The row is right again,
/// as the page read it before the Sell. Both lists have the Sell and neither
/// the Buy, or the list of today is behind the other one: Close sends the 75
/// that are certain and says that the 75 of the Buy were not closed.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_row_at_samco_says_what_was_bought_again_and_not_closed() {
    const SOLD: (&str, &str, u32) = ("261003000000201", "SELL", 75);
    const BOUGHT: (&str, &str, u32) = ("261003000000202", "BUY", 75);
    let not_shown = "75 more from your last order is not in the position book yet";
    let mut wrong = Vec::new();
    for lists in [(75, 75), (75, 150)] {
        let app = holding(150, 150).await;
        app.protects("BUY", 150, 95.0).await;
        app.presses("SELL", 75, SOLD.0).await;
        app.after(1, (150, 150), &[SOLD]).await;
        app.clock.advance(chrono::Duration::seconds(1));
        app.presses("BUY", 75, BOUGHT.0).await;
        app.after(1, lists, &[SOLD, BOUGHT]).await;
        let exit = json!({"status": "Success", "orderNumber": "261003000000203"});
        app.fake.route(app.place, 200, &exit.to_string());
        let (status, said) = app.closes_by("the row", 150).await;
        let told = ["75 was sent", not_shown];
        let told = status == "error" && told.iter().all(|part| said.contains(part));
        let orders = [sent("SELL", 75), sent("BUY", 75), sent("SELL", 75)].concat();
        if !told || app.orders() != orders {
            let sent = app.orders();
            wrong.push(format!("{lists:?}: {status}, {said}, sent {sent:?}"));
        }
        app.shutdown().await;
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// The stop does the same, with nobody at the page: the trader is told once
/// that more may be open and where to close it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_stop_at_samco_says_once_that_more_may_be_open() {
    let app = holding(75, 150).await;
    let told = Arc::new(Told::default());
    app.ctx.bus.subscribe(told.clone(), Lane::Critical);
    app.protects("BUY", 150, 95.0).await;
    app.price(90.0).await;
    assert_eq!(app.orders(), sent("SELL", 75));
    for _ in 0..3 {
        app.clock.advance(chrono::Duration::seconds(4));
        app.price(90.0).await;
    }
    assert_eq!(app.orders(), sent("SELL", 75));
    let said = [CALL, "75 was sent", "may still be open", "Samco's app"];
    assert_eq!(told.count(&app, &said).await, 1);
    app.shutdown().await;
}

/// A workflow holds 150 of which 75 are certain. Whoever sends an exit of the
/// 75, more may be open: it is a trade of the terminal's own, and the workflow
/// keeps its share.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_exit_of_what_is_certain_at_samco_leaves_the_share_open() {
    for way in ["F6", "the row", "the Positions page", "the stop"] {
        let app = holding(75, 150).await;
        let book = app.ctx.strategy.book.clone();
        a_workflow_bought(&book, (CALL, "NRML"), 150);
        app.protects("BUY", 150, 95.0).await;
        if way == "the stop" {
            app.price(90.0).await;
        } else {
            app.closes_by(way, 75).await;
        }
        assert_eq!(app.orders(), sent("SELL", 75), "{way}");
        reports(&book, "261003000000201", "SELL", 75);
        let both = [("RSI", 150.0), ("Scalping", -75.0)];
        shares_in(&book, RunMode::Live, &both).await;
        app.shutdown().await;
    }
}

/// 150 held, 75 sold with the Sell key, and 75 bought again in Samco's app,
/// which only one of its lists shows. The Sell key for 75 is not the end of the
/// position, though the orders placed here left just that much.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_sell_at_samco_ends_no_share_while_more_may_be_held() {
    const FIRST: (&str, &str, u32) = ("261003000000201", "SELL", 75);
    let app = holding(150, 150).await;
    let book = app.ctx.strategy.book.clone();
    a_workflow_bought(&book, (CALL, "NRML"), 150);
    app.presses("SELL", 75, FIRST.0).await;
    reports(&book, FIRST.0, "SELL", 75);
    app.after(1, (150, 75), &[FIRST]).await;
    app.presses("SELL", 75, "261003000000202").await;
    reports(&book, "261003000000202", "SELL", 75);
    let both = [("RSI", 150.0), ("Scalping", -150.0)];
    shares_in(&book, RunMode::Live, &both).await;
    app.shutdown().await;
}
