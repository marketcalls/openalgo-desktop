//! XTS family adapters against a local fake XTS (ephemeral ports): both
//! logins for every login variant, orders, books, funds, margin, quotes
//! with OI, multiquotes in batches, depth, history windows, the master
//! download, the "Invalid Token" refresh, and the market-data feed end to
//! end (the shared `WebSocketManager` -> loopback relay -> a fake
//! Engine.IO v4 / Socket.IO server, with REST subscriptions).

use axum::body::Bytes;
use axum::extract::{OriginalUri, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::IntoResponse;
use axum::routing::{get, post};
use axum::{Json, Router};
use chrono::NaiveDate;
use futures_util::{SinkExt, StreamExt};
use openalgo_desktop_lib::brokers::common::mapping::{Action, PriceType, Product};
use openalgo_desktop_lib::brokers::common::outcome::placing;
use openalgo_desktop_lib::brokers::common::streaming::{FeedEvent, FeedMode, FeedSubscription};
use openalgo_desktop_lib::brokers::common::symbols::{SymToken, SymbolResolver};
use openalgo_desktop_lib::brokers::families::xts::{
    master_contract, XtsBroker, XtsConfig, XtsHooks,
};
use openalgo_desktop_lib::brokers::types::*;
use openalgo_desktop_lib::brokers::{
    compositedge, fivepaisaxts, ibulls, iifl, jainamxts, rmoney, Broker, BrokerCredentials,
};
use openalgo_desktop_lib::error::AppError;
use openalgo_desktop_lib::websocket::handshake;
use openalgo_desktop_lib::websocket::{FeedConfig, WebSocketManager};
use parking_lot::Mutex;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::net::TcpListener;
use tokio_tungstenite::tungstenite::handshake::server::{Request, Response};
use tokio_tungstenite::tungstenite::Message;

const INTERACTIVE: &str = "eyJhbGciOiJIUzI1NiJ9.interactive.sig";
const MARKET: &str = "eyJhbGciOiJIUzI1NiJ9.market.sig";

fn books() -> Value {
    serde_json::from_str(include_str!("../fixtures/brokers/fivepaisaxts/books.json")).unwrap()
}

fn market() -> Value {
    serde_json::from_str(include_str!("../fixtures/brokers/fivepaisaxts/market.json")).unwrap()
}

fn stream(k: &str) -> String {
    let v: Value =
        serde_json::from_str(include_str!("../fixtures/brokers/fivepaisaxts/stream.json")).unwrap();
    v[k].as_str().unwrap().to_string()
}

fn segment_file(seg: &str) -> &'static str {
    match seg {
        "NSECM" => include_str!("../fixtures/brokers/fivepaisaxts/NSECM.txt"),
        "BSECM" => include_str!("../fixtures/brokers/fivepaisaxts/BSECM.txt"),
        "NSEFO" => include_str!("../fixtures/brokers/fivepaisaxts/NSEFO.txt"),
        "NSECD" => include_str!("../fixtures/brokers/fivepaisaxts/NSECD.txt"),
        "MCXFO" => include_str!("../fixtures/brokers/fivepaisaxts/MCXFO.txt"),
        "BSEFO" => RMONEY_BSEFO,
        _ => "",
    }
}

fn master() -> SymbolResolver {
    let mut rows = Vec::new();
    for seg in ["NSECM", "BSECM", "NSEFO"] {
        rows.extend(master_contract::parse_segment(
            seg,
            segment_file(seg),
            &XtsHooks::default(),
        ));
    }
    rows.extend(master_contract::parse_index_list(
        1,
        &market()["indexlist_1"]["result"],
    ));
    let r = SymbolResolver::new();
    r.load(rows);
    r
}

#[derive(Default)]
struct Fake {
    seen: Mutex<Vec<String>>,
    /// Market-data calls with this token answer "Invalid Token".
    expired_feed: Mutex<Option<String>>,
    /// The position book's answer, when not the fixture's.
    positions: Mutex<Option<Value>>,
    /// The touchline LTP every quote carries, when not the fixture's.
    ltp: Mutex<Option<f64>>,
    /// A quote call for this instrument id answers an XTS error.
    quote_fails_for: Mutex<Option<i64>>,
    /// Margin calls left to answer 429 (RMoney's calculator inside about a
    /// second of the previous call).
    margin_429: Mutex<usize>,
    /// Instrument files that replace the fixtures, by segment.
    segments: Mutex<HashMap<String, String>>,
    /// The index lists answer something that is not JSON.
    index_fails: AtomicBool,
    /// Index list answers that replace the fixtures, by segment code.
    index_answers: Mutex<HashMap<String, Value>>,
}

type S = State<Arc<Fake>>;

impl Fake {
    fn log(&self, s: String) {
        self.seen.lock().push(s);
    }
    fn lines(&self, prefix: &str) -> Vec<String> {
        self.seen
            .lock()
            .iter()
            .filter(|l| l.starts_with(prefix))
            .cloned()
            .collect()
    }
}

fn auth(h: &HeaderMap) -> String {
    h.get("authorization")
        .map(|v| v.to_str().unwrap().to_string())
        .unwrap_or_default()
}

fn quote_for(code: u64, inst: &Value, ltp: Option<f64>) -> String {
    let seg = inst["exchangeSegment"].clone();
    let id = inst["exchangeInstrumentID"].clone();
    if code == 1510 {
        return json!({"MessageCode": 1510, "ExchangeSegment": seg, "ExchangeInstrumentID": id, "OpenInterest": 1234500}).to_string();
    }
    let mut q = market()["quote_payload"].clone();
    q["ExchangeSegment"] = seg;
    q["ExchangeInstrumentID"] = id;
    if let Some(ltp) = ltp {
        q["Touchline"]["LastTradedPrice"] = json!(ltp);
    }
    q.to_string()
}

fn md_routes(prefix: &str) -> Router<Arc<Fake>> {
    Router::new()
        .route(
            &format!("{}/auth/login", prefix),
            post(
                |State(s): S, OriginalUri(u): OriginalUri, Json(b): Json<Value>| async move {
                    s.log(format!("mdlogin|{}|{}", u.path(), b));
                    if b["appKey"] == "bad" {
                        return Json(json!({"type": "error", "description": "Invalid appKey"}));
                    }
                    let mut ok = books()["market_login_ok"].clone();
                    if b["appKey"] == "other" {
                        // Market data keys issued to another account.
                        ok["result"]["userID"] = json!("OTHER1");
                    }
                    Json(ok)
                },
            ),
        )
        .route(
            &format!("{}/instruments/quotes", prefix),
            post(
                |State(s): S, h: HeaderMap, Json(b): Json<Value>| async move {
                    let token = auth(&h);
                    let code = b["xtsMessageCode"].as_u64().unwrap();
                    let n = b["instruments"].as_array().unwrap().len();
                    s.log(format!("quotes|{}|{}|{}", token, code, n));
                    if s.expired_feed.lock().as_deref() == Some(token.as_str()) {
                        return Json(books()["invalid_token"].clone());
                    }
                    let failing = *s.quote_fails_for.lock();
                    if b["instruments"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .any(|i| failing.is_some_and(|f| i["exchangeInstrumentID"] == f))
                    {
                        return Json(
                            json!({"type": "error", "description": "Instrument not available"}),
                        );
                    }
                    let ltp = *s.ltp.lock();
                    let list: Vec<Value> = b["instruments"]
                        .as_array()
                        .unwrap()
                        .iter()
                        // Unknown instrument 999: XTS just leaves it out.
                        .filter(|i| i["exchangeInstrumentID"] != 999)
                        .map(|i| Value::String(quote_for(code, i, ltp)))
                        .collect();
                    Json(json!({"type": "success", "result": {"listQuotes": list}}))
                },
            ),
        )
        .route(
            &format!("{}/instruments/ohlc", prefix),
            get(
                |State(s): S, h: HeaderMap, Query(q): Query<HashMap<String, String>>| async move {
                    s.log(format!(
                        "ohlc|{}|{}|{}|{}|{}|{}",
                        auth(&h),
                        q["exchangeSegment"],
                        q["exchangeInstrumentID"],
                        q["startTime"],
                        q["endTime"],
                        q["compressionValue"]
                    ));
                    if q["compressionValue"] == "D" {
                        return Json(market()["ohlc_empty"].clone());
                    }
                    Json(market()["ohlc_minute"].clone())
                },
            ),
        )
        .route(
            &format!("{}/instruments/master", prefix),
            post(
                |State(s): S, h: HeaderMap, Json(b): Json<Value>| async move {
                    let seg = b["exchangeSegmentList"][0].as_str().unwrap().to_string();
                    s.log(format!("master|{}|{}", seg, auth(&h)));
                    let body = s
                        .segments
                        .lock()
                        .get(&seg)
                        .cloned()
                        .unwrap_or_else(|| segment_file(&seg).to_string());
                    Json(json!({"type": "success", "result": body}))
                },
            ),
        )
        .route(
            &format!("{}/instruments/indexlist", prefix),
            get(
                |State(s): S, Query(q): Query<HashMap<String, String>>| async move {
                    let seg = q["exchangeSegment"].clone();
                    s.log(format!("indexlist|{}", seg));
                    if s.index_fails.load(Ordering::SeqCst) {
                        return (StatusCode::BAD_GATEWAY, "upstream down").into_response();
                    }
                    let answer = s.index_answers.lock().get(&seg).cloned();
                    Json(answer.unwrap_or_else(|| market()[format!("indexlist_{}", seg)].clone()))
                        .into_response()
                },
            ),
        )
        .route(
            &format!("{}/instruments/subscription", prefix),
            post(
                |State(s): S, h: HeaderMap, Json(b): Json<Value>| async move {
                    s.log(format!("subscribe|{}|{}", auth(&h), b));
                    Json(market()["subscription_ok"].clone())
                },
            )
            .put(
                |State(s): S, h: HeaderMap, Json(b): Json<Value>| async move {
                    s.log(format!("unsubscribe|{}|{}", auth(&h), b));
                    Json(market()["unsubscription_ok"].clone())
                },
            ),
        )
}

fn app(state: Arc<Fake>) -> Router {
    Router::new()
        .route(
            "/interactive/user/session",
            post(|State(s): S, Json(b): Json<Value>| async move {
                s.log(format!("session|{}", b));
                if b["secretKey"] == "wrong" {
                    return Json(books()["session_refused"].clone());
                }
                Json(books()["session_ok"].clone())
            }),
        )
        .route(
            "/interactive/user/profile",
            get(|State(s): S, h: HeaderMap| async move {
                // The account a session token belongs to, by the token.
                let token = auth(&h);
                s.log(format!("profile|{}", token));
                match token.as_str() {
                    "rm-token" => {
                        Json(json!({"type": "success", "result": {"ClientId": "<USER_ID>"}}))
                    }
                    "rm-other" => {
                        Json(json!({"type": "success", "result": {"ClientID": "OTHER1"}}))
                    }
                    "rm-unnamed" => Json(json!({"type": "success", "result": {}})),
                    _ => Json(books()["invalid_token"].clone()),
                }
            }),
        )
        .route(
            "/interactive/orders",
            get(|State(s): S, h: HeaderMap| async move {
                s.log(format!("orderbook|{}", auth(&h)));
                if auth(&h) == "expired" {
                    return Json(books()["invalid_token"].clone());
                }
                Json(books()["orders"].clone())
            })
            .post(
                |State(s): S, h: HeaderMap, Json(b): Json<Value>| async move {
                    s.log(format!("place|{}|{}", auth(&h), b));
                    if b["orderQuantity"] == 7 {
                        return Json(books()["place_rejected"].clone());
                    }
                    Json(books()["place_ok"].clone())
                },
            )
            .put(|State(s): S, h: HeaderMap, body: Bytes| async move {
                s.log(format!(
                    "modify|{}|{}",
                    auth(&h),
                    String::from_utf8_lossy(&body)
                ));
                Json(books()["modify_ok"].clone())
            })
            .delete(|State(s): S, OriginalUri(u): OriginalUri| async move {
                s.log(format!("cancel|{}", u.query().unwrap_or("")));
                Json(books()["cancel_ok"].clone())
            }),
        )
        .route(
            "/interactive/orders/trades",
            get(|| async { Json(books()["trades"].clone()) }),
        )
        .route(
            "/interactive/portfolio/positions",
            get(|State(s): S, OriginalUri(u): OriginalUri| async move {
                s.log(format!("positions|{}", u.query().unwrap_or("")));
                let answer = s.positions.lock().clone();
                Json(answer.unwrap_or_else(|| books()["positions"].clone()))
            }),
        )
        .route(
            "/interactive/portfolio/holdings",
            get(|| async { Json(books()["holdings"].clone()) }),
        )
        .route(
            "/interactive/user/balance",
            get(|| async { Json(books()["balance"].clone()) }),
        )
        .route(
            "/interactive/orders/margindetails",
            post(|State(s): S, Json(b): Json<Value>| async move {
                s.log(format!("margin|{}", b));
                {
                    let mut left = s.margin_429.lock();
                    if *left > 0 {
                        *left -= 1;
                        return (
                            StatusCode::TOO_MANY_REQUESTS,
                            Json(json!({"type": "error", "description": "Too many requests"})),
                        );
                    }
                }
                (StatusCode::OK, Json(books()["margin_ok"].clone()))
            }),
        )
        .merge(md_routes("/apimarketdata"))
        .merge(md_routes("/apibinarymarketdata"))
        .with_state(state)
}

async fn serve(app: Router) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    format!("http://{}", addr)
}

async fn broker(cfg: &'static XtsConfig) -> (XtsBroker, Arc<Fake>, String) {
    let fake = Arc::new(Fake::default());
    let base = serve(app(fake.clone())).await;
    (XtsBroker::with_base_url(cfg, master(), &base), fake, base)
}

fn creds() -> BrokerCredentials {
    BrokerCredentials {
        api_key: "ikey".into(),
        api_secret: Some("isecret".into()),
        api_key_market: Some("mkey".into()),
        api_secret_market: Some("msecret".into()),
        ..Default::default()
    }
}

fn token() -> AuthToken {
    AuthToken::new(INTERACTIVE)
        .with_feed(Some(MARKET))
        .with_user_id("<USER_ID>")
}

// ---------------------------------------------------------------------------
// Auth
// ---------------------------------------------------------------------------

#[tokio::test]
async fn direct_login_stores_both_sessions() {
    let (b, fake, _) = broker(&fivepaisaxts::CONFIG).await;
    let r = b.authenticate(creds()).await.unwrap();
    assert_eq!(r.auth_token, INTERACTIVE);
    assert_eq!(r.feed_token.as_deref(), Some(MARKET));
    assert_eq!(r.user_id, "<USER_ID>");
    let s: Value =
        serde_json::from_str(fake.lines("session|")[0].trim_start_matches("session|")).unwrap();
    assert_eq!(
        s,
        json!({"appKey": "ikey", "secretKey": "isecret", "source": "WebAPI"})
    );
    let m = &fake.lines("mdlogin|")[0];
    assert!(m.starts_with("mdlogin|/apimarketdata/auth/login|"));
    assert!(m.contains("\"appKey\":\"mkey\"") && m.contains("\"source\":\"WebAPI\""));

    // Without market keys the trading session still stands.
    let mut c = creds();
    c.api_key_market = None;
    let r = b.authenticate(c).await.unwrap();
    assert_eq!(r.feed_token, None);
    // Refused market keys: same.
    let mut c = creds();
    c.api_key_market = Some("bad".into());
    assert_eq!(b.authenticate(c).await.unwrap().feed_token, None);
    // Refused interactive keys: an auth error with the broker's reason.
    let mut c = creds();
    c.api_secret = Some("wrong".into());
    let e = b.authenticate(c).await.unwrap_err();
    assert_eq!(e.code(), "AUTH_ERROR");
    assert_eq!(e.client_message(), "Invalid appKey or secretKey");
    let e = b
        .authenticate(BrokerCredentials::default())
        .await
        .unwrap_err();
    assert_eq!(e.code(), "VALIDATION_ERROR");
}

#[tokio::test]
async fn jainam_sends_access_token_on_binary_market_path() {
    let (b, fake, _) = broker(&jainamxts::CONFIG).await;
    b.authenticate(creds()).await.unwrap();
    let s: Value =
        serde_json::from_str(fake.lines("session|")[0].trim_start_matches("session|")).unwrap();
    assert_eq!(
        s,
        json!({"appKey": "ikey", "secretKey": "isecret", "accessToken": "jainamxts"})
    );
    assert!(fake.lines("mdlogin|")[0].starts_with("mdlogin|/apibinarymarketdata/auth/login|"));
}

#[tokio::test]
async fn oauth_variants() {
    let (b, fake, _) = broker(&compositedge::CONFIG).await;
    let mut c = creds();
    c.request_token = Some(r#"{"accessToken":"acc-1","userID":"<USER_ID>"}"#.into());
    let r = b.authenticate(c).await.unwrap();
    assert_eq!(r.auth_token, INTERACTIVE);
    let s: Value =
        serde_json::from_str(fake.lines("session|")[0].trim_start_matches("session|")).unwrap();
    assert_eq!(s["accessToken"], "acc-1");
    assert!(s.get("source").is_none());
    assert!(
        b.authenticate(creds()).await.is_err(),
        "no callback session"
    );
}

const OTHER_ACCOUNT: &str = "This login is for a different account than the market data keys saved for this broker. Log in with that account, or check the keys under Broker Configuration.";

/// Web broker/compositedge/api/auth_api.py `ACCOUNT_MISMATCH` and
/// blueprints/brlogin.py `_refuse_xts_account` (marketcalls/openalgo#2337,
/// eec700046): the interactive session CompositEdge opened names one
/// account and the saved market data keys log in as another, so the
/// session that came back is not the trader's and is not stored.
#[tokio::test]
async fn compositedge_refuses_a_session_of_another_account_than_the_market_keys() {
    let (b, _, _) = broker(&compositedge::CONFIG).await;
    let mut c = creds();
    c.request_token = Some(r#"{"accessToken":"acc-1"}"#.into());
    c.api_key_market = Some("other".into());
    let e = b.authenticate(c).await.unwrap_err();
    assert_eq!(e.code(), "AUTH_ERROR");
    assert_eq!(e.client_message(), OTHER_ACCOUNT);
    // The same account on both sides signs in.
    let mut c = creds();
    c.request_token = Some(r#"{"accessToken":"acc-1"}"#.into());
    assert_eq!(b.authenticate(c).await.unwrap().user_id, "<USER_ID>");
    // A direct login is made with the trader's own interactive keys: not
    // compared (fivepaisaxts).
    let (d, _, _) = broker(&fivepaisaxts::CONFIG).await;
    let mut c = creds();
    c.api_key_market = Some("other".into());
    assert!(d.authenticate(c).await.is_ok());
}

/// Web broker/rmoney/api/auth_api.py `authenticate_broker` and
/// test/test_rmoney_auth.py (openalgo#2849): RMoney signs in with the saved
/// Interactive key and secret (no third-party redirect) and logs in to
/// market data where quotes and history do; Market Data keys of another
/// account are refused with the web's words.
#[tokio::test]
async fn rmoney_signs_in_with_its_interactive_keys() {
    let (b, fake, _) = broker(&rmoney::CONFIG).await;
    let r = b.authenticate(creds()).await.unwrap();
    assert_eq!(r.auth_token, INTERACTIVE);
    assert_eq!(r.feed_token.as_deref(), Some(MARKET));
    assert_eq!(r.user_id, "<USER_ID>");
    let s: Value =
        serde_json::from_str(fake.lines("session|")[0].trim_start_matches("session|")).unwrap();
    assert_eq!(
        s,
        json!({"appKey": "ikey", "secretKey": "isecret", "source": "WebAPI"})
    );
    let m = &fake.lines("mdlogin|")[0];
    assert!(m.starts_with("mdlogin|/apibinarymarketdata/auth/login|"));
    assert!(m.contains("\"source\":\"WebAPI\""));
    assert!(
        fake.lines("profile|").is_empty(),
        "the session names the account"
    );

    let mut c = creds();
    c.api_key_market = Some("other".into());
    let e = b.authenticate(c).await.unwrap_err();
    assert_eq!(e.code(), "AUTH_ERROR");
    assert_eq!(
        e.client_message(),
        "The Market Data keys belong to a different RMoney account than the Interactive keys. Check the keys under Broker Configuration."
    );
    // Without Market Data keys the trading session still stands.
    let mut c = creds();
    c.api_key_market = None;
    assert_eq!(b.authenticate(c).await.unwrap().feed_token, None);
}

// ---------------------------------------------------------------------------
// Orders and books
// ---------------------------------------------------------------------------

fn order(symbol: &str, exchange: &str, qty: i32, pt: &str) -> ResolvedOrder {
    ResolvedOrder::resolve(
        &OrderRequest {
            symbol: symbol.into(),
            exchange: exchange.into(),
            side: "SELL".into(),
            quantity: qty,
            price: 0.0,
            order_type: pt.into(),
            product: "MIS".into(),
            validity: "DAY".into(),
            trigger_price: None,
            disclosed_quantity: None,
            amo: false,
        },
        &master(),
    )
    .unwrap()
}

#[tokio::test]
async fn place_modify_cancel() {
    let (b, fake, _) = broker(&fivepaisaxts::CONFIG).await;
    let t = token();
    let r = b
        .place_order(&t, &order("SBIN", "NSE", 5, "MARKET"))
        .await
        .unwrap();
    assert_eq!(r.order_id, "1200010");
    let line = &fake.lines("place|")[0];
    assert!(line.starts_with(&format!("place|{}|", INTERACTIVE)));
    let body: Value = serde_json::from_str(line.splitn(3, '|').nth(2).unwrap()).unwrap();
    assert_eq!(body["exchangeSegment"], "NSECM");
    assert_eq!(body["exchangeInstrumentID"], 3045);
    assert_eq!(body["orderSide"], "SELL");
    assert_eq!(body["orderType"], "MARKET");
    assert_eq!(body["orderQuantity"], 5);
    // The order's own tag, not the web's constant (broker_xts_recovery).
    let tag = body["orderUniqueIdentifier"].as_str().unwrap();
    assert!(tag.starts_with("oa") && tag.len() == 18, "{tag}");

    // XTS's own "no" is a refusal, never an order to look for by its tag.
    let e = placing(b.place_order(&t, &order("SBIN", "NSE", 7, "MARKET")))
        .await
        .unwrap_err();
    assert!(matches!(e, AppError::Refused(_)), "{e:?}");
    assert_eq!(
        e.client_message(),
        "Order quantity should be multiple of lot size"
    );

    let m = ResolvedModify::resolve(
        "1200001",
        &ModifyOrderRequest {
            symbol: "RELIANCE".into(),
            exchange: "NSE".into(),
            action: "BUY".into(),
            product: "MIS".into(),
            pricetype: "LIMIT".into(),
            quantity: 10,
            price: 2501.0,
            trigger_price: 0.0,
            disclosed_quantity: 0,
        },
        &master(),
    )
    .unwrap();
    let r = b.modify_order(&t, &m).await.unwrap();
    assert_eq!(r.order_id, "1200001");
    assert!(fake.lines("modify|")[0].contains("\"modifiedLimitPrice\":2501.0"));

    let r = b.cancel_order(&t, "1200001").await.unwrap();
    assert_eq!(r.order_id, "1200001");
    assert_eq!(fake.lines("cancel|"), ["cancel|appOrderID=1200001"]);
    assert_eq!(
        b.cancel_order(&t, "12&x=1").await.unwrap_err().code(),
        "VALIDATION_ERROR"
    );
}

/// The template's cancel-all (what the book reads as open or trigger
/// pending), on iifl: 5paisa XTS cancels by XTS's own statuses since web
/// #2504 (`broker_fivepaisaxts_docs`).
#[tokio::test]
async fn cancel_all_and_close_all() {
    let (b, fake, _) = broker(&iifl::CONFIG).await;
    let t = token();
    let r = b.cancel_all_orders(&t).await.unwrap();
    assert_eq!(r.cancelled, ["1200001", "1200003", "1200005"]);
    assert!(r.failed.is_empty());
    let r = b.close_all_positions(&t).await.unwrap();
    assert_eq!(r.placed.len(), 2, "flat position skipped");
    let places = fake.lines("place|");
    assert!(places[0].contains("\"exchangeInstrumentID\":\"2885\""));
    assert!(places[0].contains("\"orderSide\":\"SELL\""));
    assert!(places[1].contains("\"exchangeSegment\":\"NSEFO\""));
    assert!(
        places[1].contains("\"orderSide\":\"BUY\"") && places[1].contains("\"orderQuantity\":50")
    );
    assert_eq!(fake.lines("positions|")[0], "positions|dayOrNet=NetWise");
    let q = b
        .get_open_position(
            &t,
            "NIFTY25APR2422500CE",
            "NFO".parse().unwrap(),
            Product::Nrml,
        )
        .await
        .unwrap();
    assert_eq!(q, -50);
}

// ---------------------------------------------------------------------------
// iBulls price protection (web test/test_ibulls_market_protection.py,
// marketcalls/openalgo#2466): MARKET as a LIMIT off the LTP, SL-M as a
// STOPLIMIT off its trigger, on every order path.
// ---------------------------------------------------------------------------

fn ibulls_order(side: &str, pt: &str, trigger: Option<f64>) -> ResolvedOrder {
    ResolvedOrder::resolve(
        &OrderRequest {
            symbol: "SBIN".into(),
            exchange: "NSE".into(),
            side: side.into(),
            quantity: 1,
            price: 0.0,
            order_type: pt.into(),
            product: "MIS".into(),
            validity: "DAY".into(),
            trigger_price: trigger,
            disclosed_quantity: None,
            amo: false,
        },
        &master(),
    )
    .unwrap()
}

/// The JSON body of a `place|<auth>|<body>` or `modify|...` line.
fn sent_body(line: &str) -> Value {
    serde_json::from_str(line.splitn(3, '|').nth(2).unwrap()).unwrap()
}

fn type_and_limit(body: &Value, prefix: &str) -> (String, f64) {
    let (t, p) = if prefix == "modify" {
        ("modifiedOrderType", "modifiedLimitPrice")
    } else {
        ("orderType", "limitPrice")
    };
    (
        body[t].as_str().unwrap().to_string(),
        body[p].as_f64().unwrap(),
    )
}

/// Web `test_place_order_sends_a_market_order_as_a_protected_limit` and
/// `test_the_ltp_comes_from_the_stored_ibulls_session`: the LTP is one
/// touchline read (1502, no open-interest call) with the session's
/// market-data token, whoever places the order.
#[tokio::test]
async fn ibulls_sends_a_market_order_as_a_protected_limit() {
    let (b, fake, _) = broker(&ibulls::CONFIG).await;
    *fake.ltp.lock() = Some(800.5);
    let r = b
        .place_order(&token(), &ibulls_order("BUY", "MARKET", None))
        .await
        .unwrap();
    assert_eq!(r.order_id, "1200010");
    let body = sent_body(&fake.lines("place|")[0]);
    assert_eq!(
        type_and_limit(&body, "place"),
        ("LIMIT".to_string(), 804.55)
    );
    assert_eq!(fake.lines("quotes|"), [format!("quotes|{}|1502|1", MARKET)]);
}

/// Web `test_a_market_order_without_a_tick_size_goes_out_as_market_without_a_quote`
/// and `test_a_market_order_without_an_ltp_goes_out_as_market` (here the
/// quote fails, which the desktop reads before sending and never counts
/// against the order).
#[tokio::test]
async fn ibulls_sends_market_unpriced_without_a_tick_size_or_an_ltp() {
    let (b, fake, _) = broker(&ibulls::CONFIG).await;
    let mut no_tick = ibulls_order("BUY", "MARKET", None);
    no_tick.instrument.tick_size = 0.0;
    b.place_order(&token(), &no_tick).await.unwrap();
    assert!(fake.lines("quotes|").is_empty(), "no quote without a tick");
    *fake.quote_fails_for.lock() = Some(3045);
    b.place_order(&token(), &ibulls_order("BUY", "MARKET", None))
        .await
        .unwrap();
    let places = fake.lines("place|");
    assert_eq!(places.len(), 2);
    for line in places {
        assert_eq!(
            type_and_limit(&sent_body(&line), "place"),
            ("MARKET".to_string(), 0.0)
        );
    }
}

/// Web `test_an_sl_m_order_goes_out_as_a_stop_limit_beyond_its_trigger`
/// (no quote is read) and
/// `test_place_order_refuses_an_sl_m_it_cannot_price_before_sending`.
#[tokio::test]
async fn ibulls_prices_an_sl_m_off_its_trigger_and_refuses_one_it_cannot_price() {
    let (b, fake, _) = broker(&ibulls::CONFIG).await;
    *fake.ltp.lock() = Some(1.0);
    b.place_order(&token(), &ibulls_order("SELL", "SL-M", Some(800.0)))
        .await
        .unwrap();
    let body = sent_body(&fake.lines("place|")[0]);
    assert_eq!(
        type_and_limit(&body, "place"),
        ("STOPLIMIT".to_string(), 796.0)
    );
    assert_eq!(body["stopPrice"], 800.0);
    assert!(fake.lines("quotes|").is_empty());

    let mut no_tick = ibulls_order("SELL", "SL-M", Some(100.0));
    no_tick.instrument.tick_size = 0.0;
    let e = b.place_order(&token(), &no_tick).await.unwrap_err();
    assert_eq!(e.code(), "VALIDATION_ERROR");
    assert!(e.client_message().contains("tick size"));
    assert_eq!(fake.lines("place|").len(), 1, "nothing sent");
}

fn ibulls_modify(pricetype: &str, trigger: f64) -> ResolvedModify {
    ResolvedModify::resolve(
        "1200001",
        &ModifyOrderRequest {
            symbol: "SBIN".into(),
            exchange: "NSE".into(),
            action: "BUY".into(),
            product: "MIS".into(),
            pricetype: pricetype.into(),
            quantity: 1,
            price: 0.0,
            trigger_price: trigger,
            disclosed_quantity: 0,
        },
        &master(),
    )
    .unwrap()
}

/// Web `test_a_modify_to_market_is_priced_by_the_openalgo_symbol` and
/// `test_a_modify_to_an_sl_m_it_cannot_price_is_refused`.
#[tokio::test]
async fn ibulls_prices_a_modify_like_a_new_order() {
    let (b, fake, _) = broker(&ibulls::CONFIG).await;
    *fake.ltp.lock() = Some(800.5);
    b.modify_order(&token(), &ibulls_modify("MARKET", 0.0))
        .await
        .unwrap();
    let body = sent_body(&fake.lines("modify|")[0]);
    assert_eq!(
        type_and_limit(&body, "modify"),
        ("LIMIT".to_string(), 804.55)
    );

    let mut no_tick = ibulls_modify("SL-M", 100.0);
    no_tick.instrument.tick_size = 0.0;
    let e = b.modify_order(&token(), &no_tick).await.unwrap_err();
    assert!(e.client_message().contains("tick size"));
    assert_eq!(fake.lines("modify|").len(), 1, "nothing sent");
}

/// Web `test_close_all_squares_off_with_protected_limits` and
/// `test_a_square_off_that_cannot_be_priced_still_goes_out_and_the_rest_follow`.
#[tokio::test]
async fn ibulls_squares_off_with_protected_limits() {
    let position = |id: i64, qty: &str| {
        json!({"TradingSymbol": "X", "ExchangeSegment": "NSECM",
               "ExchangeInstrumentId": id, "ProductType": "MIS", "Quantity": qty})
    };
    let squared = |fake: &Fake| -> Vec<(String, String, f64)> {
        fake.lines("place|")
            .iter()
            .map(|l| {
                let b = sent_body(l);
                let (t, p) = type_and_limit(&b, "place");
                (b["orderSide"].as_str().unwrap().to_string(), t, p)
            })
            .collect()
    };
    let (b, fake, _) = broker(&ibulls::CONFIG).await;
    *fake.ltp.lock() = Some(800.5);
    *fake.positions.lock() = Some(json!({"type": "success", "result": {"positionList": [
        position(3045, "10"), position(9999, "-5"), position(3045, "0")]}}));
    let r = b.close_all_positions(&token()).await.unwrap();
    assert_eq!(r.placed.len(), 2);
    // A position whose instrument is not in the master still goes out, as
    // MARKET.
    assert_eq!(
        squared(&fake),
        [
            ("SELL".to_string(), "LIMIT".to_string(), 796.45),
            ("BUY".to_string(), "MARKET".to_string(), 0.0)
        ]
    );

    let (b, fake, _) = broker(&ibulls::CONFIG).await;
    *fake.ltp.lock() = Some(800.5);
    *fake.quote_fails_for.lock() = Some(2885);
    *fake.positions.lock() = Some(json!({"type": "success", "result": {"positionList": [
        position(2885, "10"), position(3045, "10")]}}));
    b.close_all_positions(&token()).await.unwrap();
    assert_eq!(
        squared(&fake),
        [
            ("SELL".to_string(), "MARKET".to_string(), 0.0),
            ("SELL".to_string(), "LIMIT".to_string(), 796.45)
        ]
    );
}

/// Web test/test_rmoney_open_position.py (openalgo#2292): XTS names a
/// position its own way ("NIFTY 25APR 22500 CE") while the master's broker
/// symbol is "NIFTY24APR22500CE", so the open position is found by its
/// instrument, and by its name only when it carries no instrument id.
#[tokio::test]
async fn rmoney_finds_the_open_position_by_its_instrument() {
    use openalgo_desktop_lib::services::order_service::{smart_decision, SmartDecision};
    let (b, fake, _) = broker(&rmoney::CONFIG).await;
    let t = token();
    let option = "NIFTY25APR2422500CE";
    let position = |fields: Value| {
        let mut p = json!({
            "TradingSymbol": "NIFTY 25APR2024 CE 22500",
            "ExchangeSegment": "NSEFO",
            "ExchangeInstrumentID": 43210,
            "ProductType": "NRML",
            "Quantity": "65",
        });
        for (k, v) in fields.as_object().unwrap() {
            if v.is_null() {
                p.as_object_mut().unwrap().remove(k);
            } else {
                p[k] = v.clone();
            }
        }
        p
    };
    let held = |p: Value| {
        *fake.positions.lock() = Some(json!({"type": "success", "result": {"positionList": [p]}}));
        let b = &b;
        let t = &t;
        async move {
            b.get_open_position(t, option, "NFO".parse().unwrap(), Product::Nrml)
                .await
                .unwrap()
        }
    };
    // test_an_option_position_is_found_by_its_instrument_whatever_xts_calls_it
    assert_eq!(held(position(json!({}))).await, 65);
    // test_the_instrument_id_matches_however_xts_types_it
    assert_eq!(
        held(position(json!({"ExchangeInstrumentID": "43210"}))).await,
        65
    );
    // test_another_product_of_the_same_option_is_not_this_position
    assert_eq!(held(position(json!({"ProductType": "MIS"}))).await, 0);
    // test_another_instrument_is_not_this_position
    assert_eq!(
        held(position(json!({
            "ExchangeInstrumentID": 43211,
            "TradingSymbol": "NIFTY 25APR2024 CE 22550"
        })))
        .await,
        0
    );
    // test_a_position_with_no_instrument_id_is_matched_by_name: the name is
    // the master's broker symbol.
    assert_eq!(
        held(position(json!({
            "ExchangeInstrumentID": null,
            "TradingSymbol": "NIFTY24APR22500CE"
        })))
        .await,
        65
    );
    // The desktop also reads such a row by its OpenAlgo symbol, as its
    // position book does.
    assert_eq!(
        held(position(json!({
            "ExchangeInstrumentID": null,
            "TradingSymbol": option
        })))
        .await,
        65
    );
    // test_a_smart_exit_sells_the_whole_position: quantity 0, position
    // size 0 against the 65 found sells 65.
    let current = held(position(json!({}))).await;
    match smart_decision(current, 0, 0, "SELL") {
        SmartDecision::Place { action, quantity } => {
            assert_eq!((action.as_str(), quantity), ("SELL", 65));
        }
        SmartDecision::NoAction(m) => panic!("{}", m),
    }
}

/// Web test/test_xts_order_data.py
/// `test_a_position_error_is_reported_not_read_as_an_empty_book` and
/// `test_an_empty_book_is_still_empty` (marketcalls/openalgo#2468, issue
/// #633): an XTS error answer to the position read is an error the trader
/// reads, never an empty book. The desktop already answered so (the
/// envelope check in `XtsBroker::check`, BR-03); its words are its own:
/// "Invalid Token" is the session-expired sentence every XTS read gives,
/// and any other error is XTS's own reason, where the web wraps both in
/// "<broker> did not return your positions".
#[tokio::test]
async fn a_position_error_is_reported_not_read_as_an_empty_book() {
    let (b, fake, _) = broker(&rmoney::CONFIG).await;
    *fake.positions.lock() = Some(json!({"type": "error", "code": "e-session-0007",
        "description": "Invalid Token", "result": {}}));
    let e = b.get_positions(&token()).await.unwrap_err();
    assert_eq!(e.code(), "AUTH_ERROR");
    assert!(e.client_message().contains("session has expired"));

    *fake.positions.lock() = Some(json!({"type": "error", "code": "e-portfolio-0001",
        "description": "Positions are not available right now", "result": []}));
    let e = b.get_positions(&token()).await.unwrap_err();
    assert_eq!(e.client_message(), "Positions are not available right now");

    *fake.positions.lock() = Some(json!({"type": "success", "result": {"positionList": []}}));
    assert!(b.get_positions(&token()).await.unwrap().is_empty());
}

/// The template's books and funds, on iifl: 5paisa XTS reads trade fills
/// and the consolidated funds entry since web #2504
/// (`broker_fivepaisaxts_docs`).
#[tokio::test]
async fn books_and_funds() {
    let (b, _, _) = broker(&iifl::CONFIG).await;
    let t = token();
    let o = b.get_order_book(&t).await.unwrap();
    assert_eq!(o.len(), 6);
    assert_eq!(o[1].symbol, "NIFTY25APR2422500CE");
    assert_eq!(o[2].status, "trigger pending");
    let tr = b.get_trade_book(&t).await.unwrap();
    assert_eq!(tr[0].symbol, "NIFTY25APR2422500CE");
    let p = b.get_positions(&t).await.unwrap();
    assert_eq!(p[0].symbol, "RELIANCE");
    let h = b.get_holdings(&t).await.unwrap();
    assert!(h.iter().any(|x| x.symbol == "RELIANCE"));
    let f = b.get_funds(&t).await.unwrap();
    assert_eq!(f.available_cash, 0.0, "the template reads BalanceList[0]");
    let e = b
        .get_order_book(&AuthToken::new("expired"))
        .await
        .unwrap_err();
    assert_eq!(e.code(), "AUTH_ERROR");
    assert!(b.get_funds(&AuthToken::new("")).await.is_err());
    assert_eq!(
        b.calculate_margin(&t, &[]).await.unwrap_err().code(),
        "UNSUPPORTED"
    );
}

#[tokio::test]
async fn rmoney_funds_header_and_margin() {
    let (b, fake, _) = broker(&rmoney::CONFIG).await;
    let t = token();
    let f = b.get_funds(&t).await.unwrap();
    assert_eq!(f.available_cash, 85001.0);
    let leg = MarginLeg {
        key: QuoteKey::new("NFO", "NIFTY25APR2422500CE"),
        action: Action::Sell,
        quantity: 50,
        product: Product::Nrml,
        pricetype: PriceType::Market,
        price: 0.0,
        trigger_price: 0.0,
    };
    let unknown = MarginLeg {
        key: QuoteKey::new("NFO", "NOPE"),
        ..leg.clone()
    };
    let m = b
        .calculate_margin(&t, &[leg, unknown.clone()])
        .await
        .unwrap();
    assert_eq!(m.total_margin_required, 150.75);
    let sent: Value =
        serde_json::from_str(fake.lines("margin|")[0].trim_start_matches("margin|")).unwrap();
    assert_eq!(sent["portfolio"].as_array().unwrap().len(), 1);
    assert_eq!(sent["portfolio"][0]["exchange"], 2);
    assert_eq!(sent["portfolio"][0]["exchangeInstrumentId"], 43210);
    assert_eq!(sent["portfolio"][0]["orderSessionType"], 1);
    assert_eq!(
        b.calculate_margin(&t, &[unknown]).await.unwrap_err().code(),
        "VALIDATION_ERROR"
    );
}

// ---------------------------------------------------------------------------
// Market data
// ---------------------------------------------------------------------------

#[tokio::test]
async fn quotes_depth_and_multiquotes() {
    let (b, fake, _) = broker(&fivepaisaxts::CONFIG).await;
    let t = token();
    let q = b
        .get_quote(&t, &QuoteKey::new("NFO", "NIFTY25APR2422500CE"))
        .await
        .unwrap();
    assert_eq!(q.ltp, 2500.25);
    assert_eq!(q.oi, 1234500);
    let lines = fake.lines("quotes|");
    assert_eq!(lines[0], format!("quotes|{}|1502|1", MARKET));
    assert_eq!(lines[1], format!("quotes|{}|1510|1", MARKET));
    let d = b
        .get_market_depth(&t, &QuoteKey::new("NSE", "RELIANCE"))
        .await
        .unwrap();
    assert_eq!(d.bids.len(), 5);
    assert_eq!(d.bids[0].quantity, 120);
    let idx = b
        .get_quote(&t, &QuoteKey::new("NSE_INDEX", "NIFTY"))
        .await
        .unwrap();
    assert_eq!(idx.ltp, 2500.25);

    // 60 keys -> two quote calls (50 + 10); unknown symbols are reported
    // per key and request order is kept.
    let mut keys = vec![QuoteKey::new("NSE", "NOPE")];
    for _ in 0..59 {
        keys.push(QuoteKey::new("NSE", "SBIN"));
    }
    keys.push(QuoteKey::new("NSE", "RELIANCE"));
    fake.seen.lock().clear();
    let r = b.get_multiquotes(&t, &keys).await.unwrap();
    assert_eq!(r.len(), 61);
    assert!(r[0].error.is_some() && r[0].data.is_none());
    assert_eq!(r[60].symbol, "RELIANCE");
    assert_eq!(r[60].data.as_ref().unwrap().bid_qty, 120);
    assert_eq!(
        fake.lines("quotes|"),
        [
            format!("quotes|{}|1502|50", MARKET),
            format!("quotes|{}|1502|10", MARKET)
        ]
    );
}

#[tokio::test]
async fn rmoney_multiquotes_merge_open_interest() {
    let (b, fake, _) = broker(&rmoney::CONFIG).await;
    let r = b
        .get_multiquotes(&token(), &[QuoteKey::new("NFO", "NIFTY25APR2422500CE")])
        .await
        .unwrap();
    assert_eq!(r[0].data.as_ref().unwrap().oi, 1234500);
    assert_eq!(fake.lines("quotes|").len(), 2);
}

#[tokio::test]
async fn invalid_feed_token_is_renewed_once() {
    let (b, fake, _) = broker(&fivepaisaxts::CONFIG).await;
    b.authenticate(creds()).await.unwrap();
    *fake.expired_feed.lock() = Some("old-feed".into());
    let t = AuthToken::new(INTERACTIVE).with_feed(Some("old-feed"));
    let q = b
        .get_quote(&t, &QuoteKey::new("NSE", "SBIN"))
        .await
        .unwrap();
    assert_eq!(q.ltp, 2500.25);
    let lines = fake.lines("quotes|");
    assert_eq!(lines[0], "quotes|old-feed|1502|1");
    assert_eq!(lines[1], format!("quotes|{}|1502|1", MARKET));
    assert_eq!(fake.lines("mdlogin|").len(), 2, "login + one renewal");

    // Without market keys in memory the trader is told to log in again.
    let (b, fake, _) = broker(&fivepaisaxts::CONFIG).await;
    *fake.expired_feed.lock() = Some("old-feed".into());
    let e = b
        .get_quote(&t, &QuoteKey::new("NSE", "SBIN"))
        .await
        .unwrap_err();
    assert_eq!(e.code(), "AUTH_ERROR");
}

/// The template's six-day history windows, on iifl: 5paisa XTS asks 365
/// days at a time since web #2490 (`broker_fivepaisaxts_docs`).
#[tokio::test]
async fn history_windows_and_today_candle() {
    let (b, fake, _) = broker(&iifl::CONFIG).await;
    let t = token();
    let req = HistoryRequest {
        key: QuoteKey::new("NSE", "RELIANCE"),
        interval: "1m".into(),
        start: NaiveDate::from_ymd_opt(2024, 1, 1).unwrap(),
        end: NaiveDate::from_ymd_opt(2024, 1, 10).unwrap(),
    };
    let c = b.get_history(&t, &req).await.unwrap();
    assert_eq!(c.len(), 2);
    assert_eq!(c[0].timestamp, 1704273300 - 19800);
    assert_eq!(
        fake.lines("ohlc|"),
        [
            format!(
                "ohlc|{}|NSECM|2885|Jan 01 2024 000000|Jan 06 2024 235959|60",
                MARKET
            ),
            format!(
                "ohlc|{}|NSECM|2885|Jan 07 2024 000000|Jan 10 2024 235959|60",
                MARKET
            ),
        ]
    );
    let idx = HistoryRequest {
        key: QuoteKey::new("NSE_INDEX", "NIFTY"),
        interval: "5m".into(),
        ..req.clone()
    };
    b.get_history(&t, &idx).await.unwrap();
    assert!(fake.lines("ohlc|")[2].contains("|NSECM|26000|"));
    let bad = HistoryRequest {
        interval: "7m".into(),
        ..req.clone()
    };
    assert_eq!(
        b.get_history(&t, &bad).await.unwrap_err().code(),
        "VALIDATION_ERROR"
    );
    // Daily with nothing returned up to today: one candle from a quote.
    let today = (chrono::Utc::now() + chrono::Duration::minutes(330)).date_naive();
    let day = HistoryRequest {
        interval: "D".into(),
        start: today,
        end: today,
        ..req
    };
    let c = b.get_history(&t, &day).await.unwrap();
    assert_eq!(c.len(), 1);
    assert_eq!(c[0].close, 2500.25);
    assert_eq!(c[0].timestamp % 86400, 0);
}

#[tokio::test]
async fn master_download_per_segment_and_indices() {
    let (b, fake, _) = broker(&compositedge::CONFIG).await;
    let rows = b.download_master_contract(&token()).await.unwrap();
    let segs: Vec<String> = fake.lines("master|");
    assert_eq!(
        segs,
        [
            "master|NSECM|",
            "master|NSECD|",
            "master|NSEFO|",
            "master|BSECM|",
            "master|BSEFO|",
            "master|MCXFO|"
        ]
    );
    assert_eq!(fake.lines("indexlist|"), ["indexlist|1", "indexlist|11"]);
    for (ex, sym) in [
        ("NSE", "RELIANCE"),
        ("NFO", "NIFTY25APR2422500CE"),
        ("CDS", "USDINR24MAY2483.25CE"),
        ("MCX", "CRUDEOIL20MAY24FUT"),
        ("NSE_INDEX", "NIFTY"),
        ("BSE_INDEX", "SENSEX"),
    ] {
        assert!(
            rows.iter().any(|r| r.exchange == ex && r.symbol == sym),
            "{} {}",
            ex,
            sym
        );
    }
    assert!(rows
        .iter()
        .all(|r| r.expiry.is_empty() || r.expiry.len() == 9));
}

// ---------------------------------------------------------------------------
// Feed end to end
// ---------------------------------------------------------------------------

/// A fake XTS market-data socket: Engine.IO open, waits for `40`, acks,
/// pings, then streams a 1512 event every 50 ms.
async fn socket_server(log: Arc<Mutex<Vec<String>>>, refuse: bool) -> String {
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", l.local_addr().unwrap());
    tokio::spawn(async move {
        while let Ok((tcp, _)) = l.accept().await {
            let log = log.clone();
            tokio::spawn(async move {
                let seen = log.clone();
                let cb = handshake::check(move |req: &Request, resp: Response| {
                    seen.lock().push(format!(
                        "ws|{}|{}",
                        req.uri().path(),
                        req.uri().query().unwrap_or("")
                    ));
                    Ok(resp)
                });
                let Ok(mut ws) = tokio_tungstenite::accept_hdr_async(tcp, cb).await else {
                    return;
                };
                let _ = ws.send(Message::Text(stream("open"))).await;
                loop {
                    match ws.next().await {
                        Some(Ok(Message::Text(t))) if t == "40" => break,
                        Some(Ok(_)) => continue,
                        _ => return,
                    }
                }
                if refuse {
                    let _ = ws.send(Message::Text(stream("connect_error"))).await;
                    return;
                }
                let _ = ws.send(Message::Text(stream("connect_ack"))).await;
                let _ = ws.send(Message::Text(stream("joined"))).await;
                let _ = ws.send(Message::Text("2".into())).await;
                for _ in 0..200 {
                    tokio::select! {
                        m = ws.next() => match m {
                            Some(Ok(Message::Text(t))) => log.lock().push(format!("eio|{}", t)),
                            Some(Ok(_)) => {}
                            _ => return,
                        },
                        _ = tokio::time::sleep(Duration::from_millis(50)) => {
                            if ws.send(Message::Text(stream("ltp_1512"))).await.is_err() {
                                return;
                            }
                        }
                    }
                }
            });
        }
    });
    url
}

fn sbin() -> FeedSubscription {
    FeedSubscription {
        symbol: "SBIN".into(),
        exchange: "NSE".into(),
        token: "3045".into(),
        brsymbol: "SBIN".into(),
        brexchange: "NSECM".into(),
        mode: FeedMode::Ltp,
        depth: 5,
    }
}

fn manager() -> WebSocketManager {
    WebSocketManager::with_config(FeedConfig {
        backoff_base: Duration::from_millis(10),
        backoff_max: Duration::from_millis(50),
        ..FeedConfig::default()
    })
}

/// The template's feed, which logs in at every connect, on iifl: 5paisa
/// XTS connects with the stored session since web #2484
/// (`broker_fivepaisaxts_docs`).
#[tokio::test]
async fn feed_end_to_end_through_the_relay() {
    let ws_log = Arc::new(Mutex::new(Vec::new()));
    let sock = socket_server(ws_log.clone(), false).await;
    let (b, fake, _) = broker(&iifl::CONFIG).await;
    b.authenticate(creds()).await.unwrap();
    let b = b.with_socket_base(&sock);
    let feed = b.create_feed(&token()).unwrap();
    let m = manager();
    let mut ticks = m.subscribe_ticks();
    m.subscribe(vec![sbin()]).await.unwrap();
    m.connect(feed).await.unwrap();
    let tick = tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            match ticks.recv().await {
                Ok(ev) => {
                    if let FeedEvent::Tick(t) = ev.as_ref() {
                        return t.clone();
                    }
                }
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                Err(e) => panic!("{}", e),
            }
        }
    })
    .await
    .expect("no tick within 10 s");
    assert_eq!((tick.symbol.as_str(), tick.mode), ("SBIN", 1));
    assert_eq!(tick.ltp, 781.35);

    // The socket login (binary path, with source) preceded the connect.
    assert!(fake
        .lines("mdlogin|/apibinarymarketdata/auth/login|")
        .iter()
        .any(|l| l.contains("\"source\":\"WebAPI\"")));
    let ws = ws_log.lock().clone();
    let connect = ws.iter().find(|l| l.starts_with("ws|")).unwrap();
    assert!(connect.starts_with("ws|/apimarketdata/socket.io/|token="));
    assert!(connect.contains("userID=%3CUSER_ID%3E"));
    assert!(connect.contains("publishFormat=JSON&broadcastMode=FULL&EIO=4&transport=websocket"));
    // REST subscription with the socket token.
    tokio::time::sleep(Duration::from_millis(200)).await;
    let subs = fake.lines("subscribe|");
    assert_eq!(subs.len(), 1);
    assert!(subs[0].starts_with(&format!("subscribe|{}|", MARKET)));
    assert!(subs[0].contains("\"xtsMessageCode\":1512"));
    assert!(subs[0].contains("\"exchangeInstrumentID\":3045"));
    // The server ping was answered.
    assert!(ws_log.lock().iter().any(|l| l == "eio|3"));

    m.unsubscribe(vec![sbin()]).await.unwrap();
    // Subscription calls are paced 0.5 s apart.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while fake.lines("unsubscribe|").is_empty() && tokio::time::Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(fake.lines("unsubscribe|").len(), 1);
    assert!(fake.lines("unsubscribe|")[0].contains("\"xtsMessageCode\":1512"));
    m.disconnect().await.unwrap();
}

#[tokio::test]
async fn feed_refusal_stops_the_manager() {
    let ws_log = Arc::new(Mutex::new(Vec::new()));
    let sock = socket_server(ws_log, true).await;
    let (b, _, _) = broker(&fivepaisaxts::CONFIG).await;
    let b = b.with_socket_base(&sock);
    let feed = b.create_feed(&token()).unwrap();
    let m = manager();
    let mut status = m.watch_status();
    m.connect(feed).await.unwrap();
    let failed = Arc::new(AtomicBool::new(false));
    let f = failed.clone();
    let _ = tokio::time::timeout(Duration::from_secs(10), async move {
        loop {
            if format!("{:?}", *status.borrow()).contains("AuthFailed") {
                f.store(true, Ordering::SeqCst);
                return;
            }
            if status.changed().await.is_err() {
                return;
            }
        }
    })
    .await;
    assert!(failed.load(Ordering::SeqCst));
    m.disconnect().await.unwrap();
}

#[tokio::test]
async fn feed_without_market_session_reports_why() {
    let (b, _, _) = broker(&fivepaisaxts::CONFIG).await;
    let feed = b.create_feed(&AuthToken::new(INTERACTIVE)).unwrap();
    let m = manager();
    let mut status = m.watch_status();
    m.connect(feed).await.unwrap();
    let msg = tokio::time::timeout(Duration::from_secs(10), async move {
        loop {
            let s = format!("{:?}", *status.borrow());
            if s.contains("AuthFailed") {
                return s;
            }
            status.changed().await.unwrap();
        }
    })
    .await
    .unwrap();
    assert!(msg.contains("market data API key"));
    m.disconnect().await.unwrap();
}

// ---------------------------------------------------------------------------
// RMoney (web #2849)
// ---------------------------------------------------------------------------

fn nifty_option_leg() -> MarginLeg {
    MarginLeg {
        key: QuoteKey::new("NFO", "NIFTY25APR2422500CE"),
        action: Action::Sell,
        quantity: 50,
        product: Product::Nrml,
        pricetype: PriceType::Market,
        price: 0.0,
        trigger_price: 0.0,
    }
}

/// Web test/test_rmoney_margin_api.py: RMoney's calculator answers 429
/// inside about a second of the previous call. Calls go about 1.1 s
/// apart, one 429 is sent again, and one that persists is told as the
/// rate limit it is.
#[tokio::test]
async fn rmoney_paces_the_margin_calculator_and_retries_one_429() {
    let (b, fake, _) = broker(&rmoney::CONFIG).await;
    let t = token();
    *fake.margin_429.lock() = 1;
    let started = std::time::Instant::now();
    let m = b.calculate_margin(&t, &[nifty_option_leg()]).await.unwrap();
    assert_eq!(m.total_margin_required, 150.75);
    assert_eq!(fake.lines("margin|").len(), 2, "one 429, sent once more");
    assert!(
        started.elapsed() >= Duration::from_millis(1000),
        "the retry waited its turn: {:?}",
        started.elapsed()
    );
    *fake.margin_429.lock() = 2;
    let e = b
        .calculate_margin(&t, &[nifty_option_leg()])
        .await
        .unwrap_err();
    assert_eq!(e.code(), "BROKER_BUSY");
    assert!(
        e.client_message().contains("rate limited"),
        "{}",
        e.client_message()
    );
    assert_eq!(fake.lines("margin|").len(), 4);
}

/// Web test/test_rmoney_history_slices.py: a daily series in one request
/// (30 years were about 1,500 seven-day requests), intraday in 90-day
/// windows, and a single day's window ending after it starts.
#[tokio::test]
async fn rmoney_history_windows() {
    let (b, fake, _) = broker(&rmoney::CONFIG).await;
    let t = token();
    let req = |interval: &str, start: (i32, u32, u32), end: (i32, u32, u32)| HistoryRequest {
        key: QuoteKey::new("NSE", "RELIANCE"),
        interval: interval.into(),
        start: NaiveDate::from_ymd_opt(start.0, start.1, start.2).unwrap(),
        end: NaiveDate::from_ymd_opt(end.0, end.1, end.2).unwrap(),
    };
    b.get_history(&t, &req("D", (1996, 12, 16), (2026, 12, 16)))
        .await
        .unwrap();
    let lines = fake.lines("ohlc|");
    assert_eq!(lines.len(), 1);
    assert!(
        lines[0].ends_with("|Dec 16 1996 000000|Dec 16 2026 235959|D"),
        "{}",
        lines[0]
    );

    fake.seen.lock().clear();
    let c = b
        .get_history(&t, &req("15m", (2026, 8, 18), (2026, 12, 16)))
        .await
        .unwrap();
    assert_eq!(fake.lines("ohlc|").len(), 2, "120 days in two windows");
    // The fixture's bars, on the 09:15 open's grid.
    assert_eq!(c[0].timestamp, 1704273300 - 19800);

    fake.seen.lock().clear();
    b.get_history(&t, &req("D", (2025, 12, 24), (2025, 12, 24)))
        .await
        .unwrap();
    assert!(fake.lines("ohlc|")[0].ends_with("|Dec 24 2025 000000|Dec 24 2025 235959|D"));
}

/// A BSE F&O file for RMoney's four segments: a future and its calendar
/// spread.
const RMONEY_BSEFO: &str = concat!(
    "BSEFO|1001|1|SENSEX|SENSEX24APRFUT|IF|SENSEX-IF|1|1|1|1|0.05|10|1|1|SENSEX|2024-04-26T14:30:00|SENSEX 26APR FUT|1|1|SENSEX24APRFUT\n",
    "BSEFO|1002|4|SENSEX|SENSEX24APRMAYFUT|IF|SENSEX-IF|1|1|1|1|0.05|10|1|1|SENSEX|2024-04-26T14:30:00|SENSEX SPD|1|1|SENSEXSPD\n",
);

/// marketcalls/openalgo-desktop#251: a segment whose file came back empty
/// was installed as complete, and every order for it was refused for the
/// day. Only the currency segment may be empty: CompositEdge lists none.
#[tokio::test]
async fn an_empty_segment_stops_the_refresh_but_for_currency() {
    let (b, fake, _) = broker(&compositedge::CONFIG).await;
    fake.segments.lock().insert("NSECD".into(), String::new());
    let rows = b.download_master_contract(&token()).await.unwrap();
    assert!(rows.iter().any(|r| r.exchange == "NFO"));
    assert!(!rows.iter().any(|r| r.exchange == "CDS"));

    for (segment, name) in [("NSEFO", "NSE F&O"), ("MCXFO", "MCX")] {
        fake.segments.lock().insert(segment.into(), String::new());
        let e = b.download_master_contract(&token()).await.unwrap_err();
        assert!(
            e.client_message()
                .contains(&format!("{name} symbol file had no usable rows")),
            "{segment}: {}",
            e.client_message()
        );
        fake.segments.lock().remove(segment);
    }
}

/// marketcalls/openalgo-desktop#251: an index list that answers an error
/// dropped its index rows, and with them every strike worked out from the
/// index's price. The stored rows of that list stay; the other list's are
/// today's.
#[tokio::test]
async fn a_refused_index_list_keeps_its_stored_rows() {
    let (b, fake, _) = broker(&compositedge::CONFIG).await;
    assert_eq!(b.carries_stored(), Some("INDEX"));
    let first = b
        .download_master_carrying(&token(), Vec::new())
        .await
        .unwrap();
    let mut stored: Vec<_> = first
        .rows
        .iter()
        .filter(|r| r.instrument_type == "INDEX")
        .cloned()
        .collect();
    let symbols = |rows: &[SymToken], exchange: &str| {
        let mut out: Vec<String> = rows
            .iter()
            .filter(|r| r.exchange == exchange)
            .map(|r| r.symbol.clone())
            .collect();
        out.sort();
        out.dedup();
        out
    };
    // An index the exchange dropped since: today's NSE list wins over it.
    stored.push(SymToken {
        symbol: "OLDNSEINDEX".into(),
        token: "999".into(),
        ..stored
            .iter()
            .find(|r| r.exchange == "NSE_INDEX")
            .unwrap()
            .clone()
    });
    for answer in [
        json!({"type": "error", "code": "e-apirl-0004", "description": "Rate limit", "result": {}}),
        json!({"type": "success", "result": {}}),
    ] {
        fake.index_answers.lock().insert("11".into(), answer);
        let again = b
            .download_master_carrying(&token(), stored.clone())
            .await
            .unwrap();
        for exchange in ["NSE_INDEX", "BSE_INDEX"] {
            assert!(!symbols(&first.rows, exchange).is_empty());
            assert_eq!(
                symbols(&again.rows, exchange),
                symbols(&first.rows, exchange)
            );
        }
    }
}

/// Web test/test_rmoney_master_contract.py, through the download: spreads
/// left out, cash and index rows typed EQ, and the stored index rows
/// carried when an index list fails.
#[tokio::test]
async fn rmoney_master_drops_spreads_and_carries_stored_indices() {
    let (b, fake, _) = broker(&rmoney::CONFIG).await;
    assert_eq!(b.carries_stored(), Some("EQ"));
    let m = b
        .download_master_carrying(&token(), Vec::new())
        .await
        .unwrap();
    let sensex_fut: Vec<_> = m
        .rows
        .iter()
        .filter(|r| r.exchange == "BFO" && r.instrument_type == "FUT")
        .map(|r| r.token.as_str())
        .collect();
    assert_eq!(sensex_fut, ["1001"], "the spread is left out");
    let nifty = m
        .rows
        .iter()
        .find(|r| r.exchange == "NSE_INDEX" && r.symbol == "NIFTY")
        .unwrap();
    assert_eq!(nifty.instrument_type, "EQ");
    assert!(m
        .rows
        .iter()
        .filter(|r| r.exchange == "NSE")
        .all(|r| r.instrument_type == "EQ"));

    // The index list fails: the stored index rows are kept.
    fake.index_fails.store(true, Ordering::SeqCst);
    let stored: Vec<_> = m
        .rows
        .iter()
        .filter(|r| r.instrument_type == "EQ")
        .cloned()
        .collect();
    let again = b.download_master_carrying(&token(), stored).await.unwrap();
    assert!(again
        .rows
        .iter()
        .any(|r| r.exchange == "NSE_INDEX" && r.symbol == "NIFTY"));
    // A segment with no usable rows stops the refresh.
    fake.segments.lock().insert("BSEFO".into(), String::new());
    let e = b
        .download_master_carrying(&token(), Vec::new())
        .await
        .unwrap_err();
    assert!(e
        .client_message()
        .contains("BSE F&O symbol file had no usable rows"));
}

/// Web test/test_rmoney_feed_session.py: RMoney allows one market-data
/// session per key. A refused token is renewed once for every caller
/// waiting on it, not once each, and the renewal is what the next calls
/// use.
#[tokio::test]
async fn rmoney_renews_a_refused_market_session_once() {
    let (b, fake, _) = broker(&rmoney::CONFIG).await;
    b.authenticate(creds()).await.unwrap();
    *fake.expired_feed.lock() = Some("old-feed".into());
    let t = AuthToken::new(INTERACTIVE).with_feed(Some("old-feed"));
    let sbin = QuoteKey::new("NSE", "SBIN");
    let reliance = QuoteKey::new("NSE", "RELIANCE");
    let (a, c) = tokio::join!(b.get_quote(&t, &sbin), b.get_quote(&t, &reliance));
    assert_eq!(a.unwrap().ltp, 2500.25);
    assert_eq!(c.unwrap().ltp, 2500.25);
    assert_eq!(
        fake.lines("mdlogin|").len(),
        2,
        "the sign-in and one renewal"
    );
    let before = fake.lines("quotes|").len();
    b.get_quote(&t, &sbin).await.unwrap();
    assert_eq!(fake.lines("mdlogin|").len(), 2);
    // The quote and its open interest, both on the renewed session.
    assert_eq!(
        fake.lines("quotes|")[before..],
        [
            format!("quotes|{}|1502|1", MARKET),
            format!("quotes|{}|1510|1", MARKET)
        ]
    );
}

/// A server that refuses every WebSocket upgrade with `400`, as XTS does
/// for a token it no longer knows.
async fn upgrade_refuser(log: Arc<Mutex<Vec<String>>>) -> String {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        while let Ok((mut s, _)) = listener.accept().await {
            let _ = s.read(&mut [0u8; 4096]).await;
            log.lock().push("ws|refused".to_string());
            let _ = s
                .write_all(
                    b"HTTP/1.1 400 Bad Request\r\ncontent-length: 0\r\nconnection: close\r\n\r\n",
                )
                .await;
        }
    });
    base
}

/// A refused connect on the shared session renews it once and connects
/// again; a token refused right after its own login needs the trader.
#[tokio::test]
async fn rmoney_feed_renews_a_refused_session_before_giving_up() {
    let ws_log = Arc::new(Mutex::new(Vec::new()));
    let sock = socket_server(ws_log.clone(), true).await;
    renews_once_then_asks_the_trader(sock, ws_log).await;
}

/// The same when XTS refuses the token at the WebSocket upgrade: the feed
/// asked the trader to log in without renewing it.
#[tokio::test]
async fn rmoney_feed_renews_a_session_refused_at_the_upgrade() {
    let ws_log = Arc::new(Mutex::new(Vec::new()));
    let sock = upgrade_refuser(ws_log.clone()).await;
    renews_once_then_asks_the_trader(sock, ws_log).await;
}

async fn renews_once_then_asks_the_trader(sock: String, ws_log: Arc<Mutex<Vec<String>>>) {
    let (b, fake, _) = broker(&rmoney::CONFIG).await;
    b.authenticate(creds()).await.unwrap();
    let b = b.with_socket_base(&sock);
    let feed = b.create_feed(&token()).unwrap();
    let m = manager();
    let mut status = m.watch_status();
    m.connect(feed).await.unwrap();
    let failed = tokio::time::timeout(Duration::from_secs(10), async move {
        loop {
            if format!("{:?}", *status.borrow()).contains("AuthFailed") {
                return true;
            }
            if status.changed().await.is_err() {
                return false;
            }
        }
    })
    .await
    .unwrap_or(false);
    assert!(failed);
    let connects = ws_log
        .lock()
        .iter()
        .filter(|l| l.starts_with("ws|"))
        .count();
    assert_eq!(connects, 2, "the stored session, then the renewed one");
    assert_eq!(
        fake.lines("mdlogin|").len(),
        2,
        "the sign-in and one renewal"
    );
    m.disconnect().await.unwrap();
}
