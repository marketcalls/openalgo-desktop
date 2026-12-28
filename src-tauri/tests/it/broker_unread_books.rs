//! A position book the broker did not return, or returned in part, says so
//! beside its rows (`Broker::get_positions_and_unread`), for every broker
//! whose position page shows such an answer as a book without those rows.
//!
//! `/api/v1/positionbook` keeps the web's answer for each of them: the rows
//! there are, or an empty list. The scalping terminal's checks do not read
//! that as "nothing held": Close All and F6 name what was not read and send
//! nothing for it, and a stop there stays.

use crate::broker_support::app::App;
use crate::broker_support::{fake, symbols, Fake};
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

/// How many rows the position book has, and the exchanges it says were not
/// read.
async fn read(b: &dyn Broker, auth: &AuthToken) -> (usize, Vec<String>) {
    let (rows, unread) = b
        .get_positions_and_unread(auth)
        .await
        .unwrap_or_else(|e| panic!("{}", e.client_message()));
    (rows.len(), unread.iter().map(|e| e.to_string()).collect())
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

/// AliceBlue's EC919 is a read that failed. The Positions page shows it as
/// an empty book, as the web's does; EC920 is the empty book.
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
        r#"{"status":"Ok","result":[]}"#,
    ];
    read_empty(&b, &auth, &f, &empty).await;
}

/// An answer AliceBlue's server refused (HTTP 404), or one about something
/// other than positions, is no position book, though its text says "not
/// found": a smart order and close all refuse it, as on the web. The
/// Positions page shows it as empty, as the web's does.
#[tokio::test]
async fn aliceblue_not_found_is_an_empty_book_only_about_positions() {
    let f = fake().await;
    let b = aliceblue(symbols(), &f.base);
    let auth = AuthToken::new("header.payload.signature").with_user_id("AB1");
    for (status, message) in [
        (404, "Resource not found"),
        (404, "No positions found for this user."),
        (200, "User not found"),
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
    use openalgo_desktop_lib::brokers::samco::SamcoBroker;
    let f = fake().await;
    let b = SamcoBroker::with_urls(symbols(), &f.base, &f.base, "ws://127.0.0.1:1");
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
