//! A position book the broker did not return, or returned in part, says so
//! beside its rows (`Broker::get_held_positions`), for every broker
//! whose position page shows such an answer as a book without those rows.
//!
//! `/api/v1/positionbook` keeps the web's answer for each of them: the rows
//! there are, or an empty list. The scalping terminal's checks do not read
//! that as "nothing held": Close All and F6 name what was not read and send
//! nothing for it, and a stop there stays.
//!
//! Samco lists the positions carried over from an earlier day apart from the
//! book its page shows; the terminal reads both.

use crate::broker_support::app::App;
use crate::broker_support::{fake, sbin, symbols, Fake};
use axum::body::Body;
use axum::http::Request;
use http_body_util::BodyExt;
use openalgo_desktop_lib::brokers::common::mapping::{Exchange, Product};
use openalgo_desktop_lib::brokers::common::symbols::SymbolResolver;
use openalgo_desktop_lib::brokers::types::AuthToken;
use openalgo_desktop_lib::brokers::Broker;
use serde_json::{json, Value};
use std::sync::Arc;
use tower::ServiceExt;

const INDIAN: &[&str] = &["NSE", "BSE", "NFO", "BFO", "MCX"];

/// How many positions the terminal's checks get, and the exchanges that were
/// not read.
async fn read(b: &dyn Broker, auth: &AuthToken) -> (usize, Vec<String>) {
    let held = b
        .get_held_positions(auth)
        .await
        .unwrap_or_else(|e| panic!("{}", e.client_message()));
    let unread = held.unread.iter().map(|e| e.to_string());
    (held.positions.len(), unread.collect())
}

/// Each answer shows `rows` positions and none of `INDIAN` as read.
async fn nothing_read(b: &dyn Broker, auth: &AuthToken, f: &Fake, answers: &[(&str, usize)]) {
    for (body, rows) in answers {
        f.reply(200, body);
        assert_eq!(b.get_positions(auth).await.unwrap().len(), *rows, "{body}");
        let (shown, unread) = read(b, auth).await;
        assert_eq!(shown, *rows, "{body}");
        for e in INDIAN {
            assert!(unread.iter().any(|u| u == e), "{body}: {e} read as empty");
        }
    }
}

/// Each answer is a book that was read whole, with nothing in it.
async fn read_empty(b: &dyn Broker, auth: &AuthToken, f: &Fake, answers: &[&str]) {
    for body in answers {
        f.reply(200, body);
        assert_eq!(read(b, auth).await, (0, Vec::new()), "{body}");
    }
}

// ------------------------------------------------------------- the adapters

fn aliceblue(s: SymbolResolver, base: &str) -> impl Broker {
    use openalgo_desktop_lib::brokers::aliceblue::{AliceBlueBroker, Endpoints};
    let urls = Endpoints {
        base: base.into(),
        auth: base.into(),
        master: format!("{}/master", base),
        ws: vec!["ws://127.0.0.1:1".into()],
        order_ws: "ws://127.0.0.1:1".into(),
    };
    AliceBlueBroker::with_endpoints(s, urls)
}

fn indmoney(s: SymbolResolver, base: &str) -> impl Broker {
    use openalgo_desktop_lib::brokers::indmoney::{Endpoints, IndmoneyBroker};
    let urls = Endpoints {
        api: base.into(),
        token: base.into(),
        prices_ws: "ws://127.0.0.1:1".into(),
        orders_ws: "ws://127.0.0.1:1".into(),
    };
    IndmoneyBroker::with_endpoints(s, urls)
}

fn samco(s: SymbolResolver, base: &str) -> impl Broker {
    use openalgo_desktop_lib::brokers::samco::SamcoBroker;
    SamcoBroker::with_urls(s, base, base, "ws://127.0.0.1:1")
}

/// AliceBlue's EC919 is a read that failed. The Positions page shows it as
/// an empty book, as the web's does; EC920 is the empty book, and so is
/// "not found" said of the positions, the data or the records (web
/// `get_positions`).
#[tokio::test]
async fn aliceblue_a_position_book_that_failed_to_load_was_not_read() {
    let f = fake().await;
    let b = aliceblue(symbols(), &f.base);
    let auth = AuthToken::new("header.payload.signature").with_user_id("AB1");
    let failed = [
        (r#"{"status":"Not_Ok","message":"EC919"}"#, 0),
        (
            r#"{"status":"Not_Ok","message":"Failed to retrieve the position book."}"#,
            0,
        ),
    ];
    nothing_read(&b, &auth, &f, &failed).await;
    let empty = [
        r#"{"status":"Not_Ok","message":"EC920"}"#,
        r#"{"status":"Not_Ok","message":"No positions found for this user."}"#,
        r#"{"status":"Not_Ok","message":"Positions not found"}"#,
        r#"{"status":"Not_Ok","message":"Data not found"}"#,
        r#"{"status":"Not_Ok","message":"Record not found"}"#,
        r#"{"status":"Ok","result":[]}"#,
    ];
    read_empty(&b, &auth, &f, &empty).await;
}

/// An answer AliceBlue's server refused (HTTP 404) is no position book, though
/// its text says "not found": a smart order and close all refuse it, as on the
/// web. So is "not found" said of the user or the session, which the web's
/// smart order takes for an empty book: a difference on purpose. The Positions
/// page shows each of them as empty, as the web's does.
#[tokio::test]
async fn aliceblue_not_found_is_an_empty_book_only_about_positions() {
    let f = fake().await;
    let b = aliceblue(symbols(), &f.base);
    let auth = AuthToken::new("header.payload.signature").with_user_id("AB1");
    for (status, message) in [
        (404, "Resource not found"),
        (404, "No positions found for this user."),
        (200, "User not found"),
        (200, "Session not found"),
    ] {
        let body = json!({"status": "Not_Ok", "message": message});
        f.reply(status, &body.to_string());
        let (rows, unread) = read(&b, &auth).await;
        assert_eq!(rows, 0, "{message}");
        assert!(unread.iter().any(|e| e == "NSE"), "{status} {message}");
        let open = b.get_open_position(&auth, "SBIN", Exchange::Nse, Product::Mis);
        assert!(open.await.is_err(), "{status} {message}");
        assert!(b.close_all_positions(&auth).await.is_err(), "{message}");
    }
}

/// mStock marks a read that worked with `status` true. An answer that says
/// it failed shows what it carries, and was not read.
#[tokio::test]
async fn mstock_a_position_book_that_says_it_failed_was_not_read() {
    use openalgo_desktop_lib::brokers::mstock::MstockBroker;
    let f = fake().await;
    let b = MstockBroker::with_urls(symbols(), &f.base, &f.base, "ws://127.0.0.1:1");
    let auth = AuthToken::new("eyJhbGciOiJIUzI1NiJ9.e30.sig:::PRIVATEKEY123");
    let row = r#"{"status":false,"message":"Request timed out","data":[{"symboltoken":"3045","exchange":"NSE","producttype":"INTRADAY","netqty":"5"}]}"#;
    let failed = [
        (
            r#"{"status":false,"message":"Request timed out","data":[]}"#,
            0,
        ),
        (r#"{"message":"","data":[]}"#, 0),
        (r#"{"status":false,"message":"Session not found"}"#, 0),
        (row, 1),
    ];
    nothing_read(&b, &auth, &f, &failed).await;
    let empty = [
        r#"{"status":true,"message":"SUCCESS","data":null}"#,
        r#"{"status":"true","message":"SUCCESS","data":[]}"#,
        r#"{"status":false,"message":"No Data Found"}"#,
    ];
    read_empty(&b, &auth, &f, &empty).await;
}

/// 5 Paisa confirms an empty book with a "Success" head and `Status` 0.
#[tokio::test]
async fn fivepaisa_an_empty_position_list_it_did_not_confirm_was_not_read() {
    use openalgo_desktop_lib::brokers::fivepaisa::{FivepaisaBroker, Session};
    let f = fake().await;
    let b = FivepaisaBroker::with_urls(symbols(), &f.base, format!("{}/master.csv", f.base));
    let session = Session {
        api_key: "APPKEY".into(),
        client_code: "50001234".into(),
        access_token: "eyJhbGciOiJIUzI1NiJ9.e30.sig".into(),
    };
    let auth = AuthToken::new(session.encode());
    let failed = [
        (
            r#"{"head":{"statusDescription":"Failure"},"body":{"Message":"Try again","Status":9,"NetPositionDetail":[]}}"#,
            0,
        ),
        (
            r#"{"head":{"statusDescription":"Success"},"body":{"Message":"Invalid Session","Status":9,"NetPositionDetail":[]}}"#,
            0,
        ),
    ];
    nothing_read(&b, &auth, &f, &failed).await;
    let empty = [
        r#"{"head":{"statusDescription":"Success"},"body":{"Message":"Success","Status":0,"NetPositionDetail":[]}}"#,
        r#"{"head":{"statusDescription":"No Data Found"},"body":{"Message":"","Status":1}}"#,
    ];
    read_empty(&b, &auth, &f, &empty).await;
}

/// Samco says "Failure" for a read that did not work, list or no list.
#[tokio::test]
async fn samco_an_empty_position_list_marked_failure_was_not_read() {
    let f = fake().await;
    let b = samco(symbols(), &f.base);
    let auth = AuthToken::new("<SESSION_TOKEN>");
    let failed = [(
        r#"{"status":"Failure","statusMessage":"Please try again","positionDetails":[]}"#,
        0,
    )];
    nothing_read(&b, &auth, &f, &failed).await;
    let empty = [
        r#"{"status":"Success","statusMessage":"ok","positionDetails":[]}"#,
        r#"{"status":"Failure","statusMessage":"No Positions Found"}"#,
    ];
    read_empty(&b, &auth, &f, &empty).await;
}

/// INDmoney reads equity, F&O and commodity one by one: the exchanges of a
/// segment that failed are named, and the others count as read.
#[tokio::test]
async fn indmoney_names_the_exchanges_of_a_segment_that_failed() {
    let f = fake().await;
    let b = indmoney(symbols(), &f.base);
    let auth = AuthToken::new("ind-tok-123");
    let empty = r#"{"status":"success","data":[]}"#;
    f.reply(200, empty);
    assert_eq!(read(&b, &auth).await, (0, Vec::new()));
    for (segment, exchanges) in [
        ("segment=equity", &["BSE", "NSE"][..]),
        ("segment=derivative", &["BFO", "NFO"]),
        ("segment=commodity", &["MCX"]),
    ] {
        f.route(
            segment,
            500,
            r#"{"status":"error","message":"internal error"}"#,
        );
        let (rows, mut unread) = read(&b, &auth).await;
        unread.sort();
        assert_eq!((rows, unread.as_slice()), (0, &own(exchanges)[..]));
        f.route(segment, 200, empty);
    }
}

fn own(names: &[&str]) -> Vec<String> {
    names.iter().map(|n| n.to_string()).collect()
}

// ------------------------------------------------------ Close All at a broker

impl App {
    async fn page(&self, path: &str, body: Value) -> Value {
        let s = self.ctx.sessions.create(self.ctx.now());
        self.ctx
            .sessions
            .update(&s.id, |x| x.user = Some("trader".into()));
        let mut req = Request::post(path)
            .header("accept", "application/json")
            .header("content-type", "application/json")
            .header("cookie", format!("session={}", s.id))
            .header("x-csrftoken", s.csrf_token)
            .body(Body::from(body.to_string()))
            .unwrap();
        let here = std::net::SocketAddr::from(([127, 0, 0, 1], 40000));
        req.extensions_mut()
            .insert(axum::extract::ConnectInfo(here));
        crate::with_host(&mut req, &self.ctx);
        let router = openalgo_desktop_lib::server::app(self.ctx.clone());
        let bytes = router.oneshot(req).await.unwrap().into_body();
        let bytes = bytes.collect().await.unwrap().to_bytes();
        serde_json::from_slice(&bytes).unwrap_or(Value::Null)
    }

    /// Close All with SBIN on the scalping list: it names SBIN, says the
    /// broker did not return it, and sends nothing. The position book's
    /// public answer stays the web's.
    async fn close_all_says_sbin_was_not_read(&self) {
        let store = &self.ctx.scalping.store;
        store.track("SBIN", "NSE", "MIS", "live").unwrap();
        let v = self.page("/scalping/api/close_all", json!({})).await;
        let said = v["message"].as_str().unwrap_or_default();
        assert_eq!(v["status"], "error", "{v}");
        assert!(
            said.contains("SBIN") && said.contains("did not return"),
            "{v}"
        );
        assert_eq!(self.fake.bodies_to(self.place), Vec::<Value>::new());
        let (_, book) = self.post("/api/v1/positionbook", json!({})).await;
        assert_eq!(book, json!({"status": "success", "data": []}));
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn close_all_at_aliceblue_says_the_position_book_was_not_read() {
    let app = App::open(
        fake().await,
        |s, base| Arc::new(aliceblue(s, base)),
        "header.payload.signature".into(),
        "/orders/placeorder",
    )
    .await;
    let failed = r#"{"status":"Not_Ok","message":"EC919"}"#;
    app.fake.route("/od/v1/positions", 200, failed);
    app.close_all_says_sbin_was_not_read().await;
    app.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn close_all_at_indmoney_says_the_equity_positions_were_not_read() {
    let app = App::open(
        fake().await,
        |s, base| Arc::new(indmoney(s, base)),
        "ind-tok-123".into(),
        "/order",
    )
    .await;
    app.fake.reply(200, r#"{"status":"success","data":[]}"#);
    app.fake
        .route("segment=equity", 500, r#"{"status":"error"}"#);
    app.close_all_says_sbin_was_not_read().await;
    app.shutdown().await;
}

// ----------------------------------- Samco: positions of an earlier day

const CALL: &str = "NIFTY28OCT2624600CE";
const DAY: &str = "positionType=DAY";
const NET: &str = "positionType=NET";
const NO_ORDERS: &str = r#"{"status":"Failure","statusMessage":"No orders found"}"#;

/// Samco's position book with one row of the option.
fn option_row(product: &str, side: &str, quantity: u32) -> String {
    json!({"status": "Success", "positionDetails": [{
        "exchange": "NFO", "tradingSymbol": "NIFTY26OCT24600CE", "productCode": product,
        "transactionType": side, "netQuantity": quantity.to_string(),
        "averageBuyPrice": "100.00", "lastTradedPrice": "98.10",
    }]})
    .to_string()
}

/// The app at Samco with the option on the scalping list since an earlier
/// day: today's book is empty, no order was placed today, and `carried` is
/// the answer for the positions carried over.
async fn samco_app(carried: (u16, &str)) -> App {
    let app = App::open(
        fake().await,
        |s, base| Arc::new(samco(s, base)),
        "<SESSION_TOKEN>".into(),
        "/order/placeOrder",
    )
    .await;
    let mut call = sbin();
    call.symbol = CALL.into();
    call.brsymbol = "NIFTY26OCT24600CE".into();
    call.name = "NIFTY".into();
    call.exchange = "NFO".into();
    call.brexchange = "NFO".into();
    call.token = "41015_NFO".into();
    call.expiry = "28-OCT-26".into();
    call.strike = 24600.0;
    call.lot_size = 75;
    call.instrument_type = "CE".into();
    app.ctx.load_symbol_cache(vec![sbin(), call]);
    let f = &app.fake;
    f.route(DAY, 200, r#"{"status":"Success","positionDetails":[]}"#);
    f.route(NET, carried.0, carried.1);
    f.route("/order/orderBook", 200, NO_ORDERS);
    f.route(
        "/quote/getQuote",
        200,
        r#"{"status":"Success","quoteDetails":{"tradingSymbol":"NIFTY26OCT24600CE","exchange":"NFO","lastTradedPrice":"98.10"}}"#,
    );
    f.route(
        app.place,
        200,
        r#"{"status":"Success","orderNumber":"261003000000201"}"#,
    );
    let store = &app.ctx.scalping.store;
    store.track(CALL, "NFO", "NRML", "live").unwrap();
    app
}

impl App {
    /// Close All's status and message, and the side and size of each order
    /// it sent.
    async fn press_close_all(&self) -> (String, String, Vec<(String, String)>) {
        let v = self.page("/scalping/api/close_all", json!({})).await;
        let text = |v: &Value| v.as_str().unwrap_or_default().to_string();
        (text(&v["status"]), text(&v["message"]), self.orders())
    }

    /// The side and size of each order sent so far.
    fn orders(&self) -> Vec<(String, String)> {
        let text = |v: &Value| v.as_str().unwrap_or_default().to_string();
        let sent = self.fake.bodies_to(self.place);
        let sent = sent
            .iter()
            .map(|o| (text(&o["transactionType"]), text(&o["quantity"])));
        sent.collect()
    }
}

/// Samco lists a position carried over from an earlier day in its NET book
/// and not in the DAY book the Positions page shows (web
/// `_collect_open_positions`). Close All closes it; it used to answer that
/// nothing was open. `/api/v1/positionbook` keeps the web's answer, and asks
/// Samco for nothing more than the web does.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn close_all_at_samco_closes_a_position_of_an_earlier_day() {
    let app = samco_app((200, &option_row("NRML", "BUY", 75))).await;
    let (_, book) = app.post("/api/v1/positionbook", json!({})).await;
    assert_eq!(book, json!({"status": "success", "data": []}));
    assert_eq!(app.fake.sent(NET), 0);
    let (status, said, sent) = app.press_close_all().await;
    assert_eq!(status, "success", "{said}");
    assert_eq!(said, "Closed 1 scalping position(s)");
    assert_eq!(sent, [("SELL".to_string(), "75".to_string())]);
    app.shutdown().await;
}

/// Close All names the position and sends nothing when the positions carried
/// over were not read, and when the option was traded today though the DAY book
/// does not list it yet: what is left of it is not known.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn close_all_at_samco_says_when_an_earlier_days_positions_are_not_known() {
    let held = option_row("NRML", "BUY", 75);
    let sold = r#"{"status":"Success","orderBookDetails":[{"orderNumber":"261003000000102",
        "exchange":"NFO","tradingSymbol":"NIFTY26OCT24600CE","transactionType":"SELL",
        "productCode":"NRML","orderType":"L","totalQuanity":"75","filledQuantity":"75",
        "unfilledQuantity":"0","orderStatus":"Executed"}]}"#;
    let refused = r#"{"status":"Failure","statusMessage":"Please try again","positionDetails":[]}"#;
    for (carried, orders) in [
        ((500, "oops"), NO_ORDERS),
        ((200, refused), NO_ORDERS),
        ((200, held.as_str()), sold),
        (
            (200, held.as_str()),
            r#"{"status":"Failure","statusMessage":"Please try again"}"#,
        ),
    ] {
        let app = samco_app(carried).await;
        app.fake.route("/order/orderBook", 200, orders);
        let (status, said, sent) = app.press_close_all().await;
        assert_eq!(status, "error", "{carried:?} {orders}: {said}");
        let named = said.contains(CALL) && said.contains("did not return");
        assert!(named, "{carried:?} {orders}: {said}");
        assert!(sent.is_empty(), "{carried:?} {orders}: {sent:?}");
        app.shutdown().await;
    }
}

/// A position bought today is as the DAY book says, whether the NET book has
/// it too or lists nothing carried over. Delivery shares of an earlier day are
/// holdings, as at every other broker.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_samco_position_traded_today_is_as_the_day_book_says() {
    let day = option_row("NRML", "BUY", 75);
    for net in [&day, &option_row("NRML", "BUY", 0)] {
        let app = samco_app((200, net)).await;
        app.fake.route(DAY, 200, &day);
        let (_, said, sent) = app.press_close_all().await;
        assert_eq!(sent, [("SELL".to_string(), "75".to_string())], "{said}");
        app.shutdown().await;
    }

    let closed_none = ("success", "Closed 0 scalping position(s)", Vec::new());
    let app = samco_app((200, &option_row("NRML", "BUY", 0))).await;
    app.fake.route(DAY, 200, &option_row("NRML", "BUY", 0));
    let (status, said, sent) = app.press_close_all().await;
    assert_eq!((&*status, &*said, sent), closed_none);
    app.shutdown().await;

    let shares = r#"{"status":"Success","positionDetails":[{"exchange":"NSE",
        "tradingSymbol":"SBIN-EQ","productCode":"CNC","transactionType":"BUY","netQuantity":"10"}]}"#;
    let app = samco_app((200, shares)).await;
    let store = &app.ctx.scalping.store;
    store.track("SBIN", "NSE", "CNC", "live").unwrap();
    let (status, said, sent) = app.press_close_all().await;
    assert_eq!((&*status, &*said, sent), closed_none);
    app.shutdown().await;
}

/// The row, with the 75 it states as carried over from an earlier day.
fn carried_over(row: &str) -> String {
    let stated = r#""carryForwardQuantity":"75","netQuantity""#;
    row.replace(r#""netQuantity""#, stated)
}

fn sent(side: &str, quantity: u32) -> Vec<(String, String)> {
    vec![(side.to_string(), quantity.to_string())]
}

/// Samco does not say whether the DAY book counts what was carried over. A
/// position of an earlier day that was sold today can be a short one there:
/// Close All must not buy it back. When the two books are on opposite sides,
/// or one has nothing left of a position that was carried over, it names the
/// position and sends nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_samco_position_the_two_books_do_not_settle_is_not_known() {
    let sold = option_row("NRML", "SELL", 75);
    let gone = carried_over(&option_row("NRML", "BUY", 0));
    let half = option_row("NRML", "BUY", 75);
    let none = option_row("NRML", "BUY", 0);
    let sold_carried = carried_over(&sold);
    for (day, (status, net)) in [
        (&sold, (200, &*gone)),
        (&sold, (200, &*half)),
        (&none, (200, &*half)),
        (&sold_carried, (500, "oops")),
    ] {
        let app = samco_app((status, net)).await;
        app.fake.route(DAY, 200, day);
        let (status, said, sent) = app.press_close_all().await;
        assert!(sent.is_empty(), "{day} {net}: {sent:?}");
        assert_eq!(status, "error", "{day} {net}: {said}");
        assert!(said.contains(CALL), "{day} {net}: {said}");
        app.shutdown().await;
    }
}

/// A position of an earlier day that was sold today, and that the NET book
/// does not list any more: nothing is held, though the DAY book has a short
/// one. Close All bought it back.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn close_all_at_samco_does_not_buy_back_what_the_net_book_dropped() {
    let another = option_row("NRML", "BUY", 75).replace("24600CE", "24600PE");
    let sold = carried_over(&option_row("NRML", "SELL", 75));
    let mut wrong = Vec::new();
    for net in [
        r#"{"status":"Success","positionDetails":[]}"#,
        r#"{"status":"Failure","statusMessage":"No Positions Found"}"#,
        &*another,
    ] {
        let app = samco_app((200, net)).await;
        app.fake.route(DAY, 200, &sold);
        let (status, said, sent) = app.press_close_all().await;
        if !(sent.is_empty() && status == "error" && said.contains(CALL)) {
            wrong.push(format!("{net}: {status}, {said}, sent {sent:?}"));
        }
        app.shutdown().await;
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// Both books have the position on one side, in two sizes: the smaller one is
/// held for certain, and Close All sends that. It does not say that the
/// position is closed, as more of it may be open.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn close_all_at_samco_sends_the_smaller_of_two_sizes_and_says_so() {
    let mut wrong = Vec::new();
    for (side, exit) in [("BUY", "SELL"), ("SELL", "BUY")] {
        for (day, net) in [(75, 150), (150, 75)] {
            let app = samco_app((200, &option_row("NRML", side, net))).await;
            app.fake.route(DAY, 200, &option_row("NRML", side, day));
            let (status, said, orders) = app.press_close_all().await;
            let told = ["Closed 0 ", CALL, "75 was sent", "Samco's app"];
            let told = status == "error" && told.iter().all(|part| said.contains(part));
            if !(told && orders == sent(exit, 75)) {
                wrong.push(format!(
                    "DAY {side} {day}, NET {side} {net}: {status}, {said}, sent {orders:?}"
                ));
            }
            app.shutdown().await;
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// A stop does the same: what is held for certain is sold when its price is
/// reached, and the stop stays. It sent nothing while the two books differed.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_stop_at_samco_sends_the_smaller_of_two_sizes() {
    use openalgo_desktop_lib::scalping::store::SlUpsert;
    let app = samco_app((200, &option_row("NRML", "BUY", 150))).await;
    app.fake.route(DAY, 200, &option_row("NRML", "BUY", 75));
    let stop = SlUpsert {
        symbol: CALL.into(),
        exchange: "NFO".into(),
        product: "NRML".into(),
        mode: "live".into(),
        side: Some("BUY".into()),
        entry_price: Some(100.0),
        quantity: Some(150),
        initial_sl: Some(95.0),
        is_active: Some(true),
        ..SlUpsert::default()
    };
    app.ctx.scalping.store.upsert_sl(&stop).unwrap();
    let monitor = app.ctx.scalping.monitor.clone();
    // The stop is taken first, then its prices are asked for: there is no
    // feed here.
    let asked = std::time::Duration::from_secs(5);
    let _ = tokio::time::timeout(asked, monitor.sync()).await;
    assert_eq!(monitor.leg_count(), 1);
    monitor.process_tick(CALL, "NFO", 90.0).await;
    monitor.wait_idle().await;
    assert_eq!(app.orders(), sent("SELL", 75));
    assert_eq!(monitor.leg_count(), 1, "the stop stays");
    app.shutdown().await;
}

/// A position whose size the books do not settle is the only one named: the
/// other contracts of its exchange were read, and none of them is held.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn close_all_at_samco_names_only_the_position_that_is_not_known() {
    const PUT: &str = "NIFTY28OCT2624600PE";
    let app = samco_app((200, &option_row("NRML", "BUY", 75))).await;
    app.fake.route(DAY, 200, &option_row("NRML", "SELL", 75));
    let store = &app.ctx.scalping.store;
    store.track(PUT, "NFO", "NRML", "live").unwrap();
    let (status, said, sent) = app.press_close_all().await;
    assert!(sent.is_empty(), "{sent:?}");
    assert_eq!(status, "error", "{said}");
    assert!(said.contains(CALL) && !said.contains(PUT), "{said}");
    app.shutdown().await;
}

/// An order of the page needs to know what was held before it. The position
/// book of `/api/v1` and the pages leaves an earlier day's positions out, so
/// what it read is not taken for all there is: the order reads on its own.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_order_at_samco_does_not_take_the_shown_book_for_all_there_is() {
    let app = samco_app((200, &option_row("NRML", "BUY", 75))).await;
    app.post("/api/v1/positionbook", json!({})).await;
    let order = json!({"symbol": CALL, "exchange": "NFO", "action": "BUY",
        "product": "NRML", "quantity": 75, "lots": 1});
    app.page("/scalping/api/order", order).await;
    assert_eq!(app.fake.bodies_to(app.place).len(), 1);
    let calls = app.fake.calls.lock().clone();
    let first = |key: &str| calls.iter().position(|c| c.contains(key));
    let read = first(NET).expect("the order went out without that read");
    assert!(Some(read) < first(app.place), "{calls:?}");
    app.shutdown().await;
}
