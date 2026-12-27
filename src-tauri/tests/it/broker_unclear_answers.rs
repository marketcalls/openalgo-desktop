//! An error answer that may belong to a placed order (scalping review
//! A:A1; web `utils/order_outcome.py`, openalgo#2909), per adapter. Brokers
//! have answered an error for an order that they had taken: Angel One
//! AB1004, IIFL Capital and Alice Blue EC003, Upstox "Something went
//! wrong", IndMoney "no order number". Read as a refusal, a stop-loss exit
//! was sent a second time.
//!
//! Each adapter's `place_order` runs inside a placement against a local
//! fake broker, both ways: an answer that says only that something broke,
//! or that the order may exist, is uncertain; a stated reason (margin,
//! price band, product, too many requests) is a refusal.

use crate::broker_support::{fake, symbols, Fake};
use openalgo_desktop_lib::brokers::common::outcome::{classify, placing, PlaceOutcome};
use openalgo_desktop_lib::brokers::types::*;
use openalgo_desktop_lib::brokers::Broker;

/// What a broker may say about an order that it holds.
const UNCLEAR: &[&str] = &[
    "Something went wrong, please try later",
    "Gateway timed out",
    "Order status not known, please check the order book",
];

/// What a broker says about an order that it did not take.
const REFUSED: &[&str] = &[
    "RMS:Margin Exceeds, Insufficient Funds",
    "Order price is outside the daily price band",
    "Invalid product type for this contract",
    "Too many requests",
];

/// One adapter, and how its broker words an error (`{}`: the reason).
struct Case<'a> {
    name: &'static str,
    broker: &'a dyn Broker,
    auth: AuthToken,
    fake: &'a Fake,
    order: ResolvedOrder,
    envelope: &'static str,
    /// The HTTP statuses the broker puts that error on.
    statuses: &'static [u16],
}

fn order() -> ResolvedOrder {
    let request = OrderRequest {
        symbol: "SBIN".into(),
        exchange: "NSE".into(),
        side: "SELL".into(),
        quantity: 1,
        price: 800.0,
        order_type: "LIMIT".into(),
        product: "MIS".into(),
        validity: "DAY".into(),
        trigger_price: None,
        disclosed_quantity: None,
        amo: false,
    };
    ResolvedOrder::resolve(&request, &symbols()).unwrap()
}

impl Case<'_> {
    async fn place(&self, status: u16, body: &str) -> PlaceOutcome {
        self.fake.reply(status, body);
        classify(&placing(self.broker.place_order(&self.auth, &self.order)).await)
    }

    /// Every reason both ways, and `own`: answers as this broker has sent
    /// them, each with whether it leaves the order unknown. The failures
    /// are reported together.
    async fn check(&self, own: &[(u16, &str, bool)]) {
        let mut wrong = Vec::new();
        let mut answers: Vec<(u16, String, bool)> = Vec::new();
        for status in self.statuses {
            for (reasons, unknown) in [(UNCLEAR, true), (REFUSED, false)] {
                for said in reasons {
                    answers.push((*status, self.envelope.replace("{}", said), unknown));
                }
            }
        }
        // A timeout status is no answer, whatever comes with it.
        answers.push((408, self.envelope.replace("{}", "Insufficient Funds"), true));
        answers.extend(own.iter().map(|(s, b, u)| (*s, b.to_string(), *u)));
        for (status, body, unknown) in answers {
            let got = self.place(status, &body).await;
            let right = match got {
                PlaceOutcome::Uncertain { .. } => unknown,
                PlaceOutcome::Refused { .. } => !unknown,
                PlaceOutcome::Accepted { .. } => false,
            };
            if !right {
                let want = if unknown { "uncertain" } else { "refused" };
                wrong.push(format!("{status} {body}: must be {want}, was {got:?}"));
            }
        }
        assert!(wrong.is_empty(), "{}: {:#?}", self.name, wrong);
    }
}

const BOTH: &[u16] = &[200, 400];

#[tokio::test]
async fn angel() {
    use openalgo_desktop_lib::brokers::angel::AngelBroker;
    let f = fake().await;
    let c = Case {
        name: "angel",
        broker: &AngelBroker::with_base_url(symbols(), &f.base),
        auth: AuthToken::new("myapikey:jwt.token.sig"),
        fake: &f,
        order: order(),
        envelope: r#"{"status":false,"message":"{}","errorcode":"AB4000","data":null}"#,
        statuses: BOTH,
    };
    c.check(&[
        (
            200,
            r#"{"status":false,"message":"Something Went Wrong, Please Try After Sometime","errorcode":"AB1004","data":null}"#,
            true,
        ),
        (
            200,
            r#"{"status":false,"message":"Error not specified","errorcode":"AB2000","data":null}"#,
            true,
        ),
        (
            200,
            r#"{"status":false,"message":"Invalid Product Type","errorcode":"AB1012","data":null}"#,
            false,
        ),
        (
            200,
            r#"{"status":false,"message":"The order cannot be processed as the token is categorized under cautionary listings by the exchange.","errorcode":"AB4036","data":null}"#,
            false,
        ),
        // Angel's rate limit: a plain text on a 403.
        (403, "Access denied because of exceeding access rate", false),
        (429, r#"{"status":"error","message":"Try again later"}"#, false),
    ])
    .await;
}

/// The unclear order is looked up by its tag: found in the order book, it
/// is accepted under the broker's number; not found, it keeps the tag for
/// the order reconciler, and Angel's own words for the API.
#[tokio::test]
async fn angel_looks_up_an_order_it_answered_an_unclear_error_for() {
    use openalgo_desktop_lib::brokers::angel::AngelBroker;
    let f = fake().await;
    let b = AngelBroker::with_base_url(symbols(), &f.base);
    let auth = AuthToken::new("myapikey:jwt.token.sig");
    f.reply(
        200,
        r#"{"status":false,"message":"Something Went Wrong, Please Try After Sometime","errorcode":"AB1004","data":null}"#,
    );
    let empty_book = r#"{"status":true,"message":"SUCCESS","errorcode":"","data":null}"#;
    f.route("getOrderBook", 200, empty_book);
    match classify(&placing(b.place_order(&auth, &order())).await) {
        PlaceOutcome::Uncertain {
            client_tag, reason, ..
        } => {
            assert!(client_tag.is_some_and(|t| t.starts_with("oa")));
            assert_eq!(reason, "Something Went Wrong, Please Try After Sometime");
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(f.sent("getOrderBook"), 1);
    // A plain refusal looks nothing up.
    f.reply(
        200,
        r#"{"status":false,"message":"Invalid Product Type","errorcode":"AB1012","data":null}"#,
    );
    let r = classify(&placing(b.place_order(&auth, &order())).await);
    assert!(matches!(r, PlaceOutcome::Refused { .. }), "{r:?}");
    assert_eq!(f.sent("getOrderBook"), 1);
}

#[tokio::test]
async fn zerodha() {
    use openalgo_desktop_lib::brokers::zerodha::ZerodhaBroker;
    let f = fake().await;
    let c = Case {
        name: "zerodha",
        broker: &ZerodhaBroker::with_base_url(symbols(), &f.base),
        auth: AuthToken::new("kitekey:accesstok"),
        fake: &f,
        order: order(),
        envelope: r#"{"status":"error","error_type":"OrderException","message":"{}"}"#,
        statuses: &[400],
    };
    c.check(&[
        (
            400,
            r#"{"status":"error","error_type":"NetworkException","message":"Gateway timed out"}"#,
            true,
        ),
        (
            400,
            r#"{"status":"error","error_type":"MarginException","message":"Insufficient funds. Required margin is 228365.92 but available margin is 228358.50."}"#,
            false,
        ),
        (
            429,
            r#"{"status":"error","error_type":"NetworkException","message":"Too many requests"}"#,
            false,
        ),
    ])
    .await;
}

#[tokio::test]
async fn upstox() {
    use openalgo_desktop_lib::brokers::upstox::{UpstoxBroker, Urls};
    let f = fake().await;
    // Upstox names an instrument by its key.
    let mut keyed = order();
    keyed.instrument.token = "NSE_EQ|INE062A01020".into();
    let c = Case {
        name: "upstox",
        broker: &UpstoxBroker::with_urls(symbols(), Urls::local(&f.base)),
        auth: AuthToken::new("upstox-token"),
        fake: &f,
        order: keyed,
        envelope: r#"{"status":"error","errors":[{"errorCode":"UDAPI100500","message":"{}"}]}"#,
        statuses: &[400],
    };
    c.check(&[
        (
            400,
            r#"{"status":"error","errors":[{"errorCode":"UDAPI100500","message":"Something went wrong... please contact us"}]}"#,
            true,
        ),
        (
            400,
            r#"{"status":"error","errors":[{"errorCode":"UDAPI100500","message":"Market orders are not allowed on stock options. Place a limit order instead.","propertyPath":null,"invalidValue":null}]}"#,
            false,
        ),
        (
            400,
            r#"{"status":"error","errors":[{"errorCode":"UDAPI100074","message":"The Place order API is accessible from 5:30 AM to 12:00 AM IST daily"}]}"#,
            false,
        ),
    ])
    .await;
}

#[tokio::test]
async fn fyers() {
    use openalgo_desktop_lib::brokers::fyers::{FyersBroker, FyersUrls};
    let f = fake().await;
    let urls = FyersUrls {
        api: f.base.clone(),
        public: format!("{}/sym_details", f.base),
        ..FyersUrls::default()
    };
    let c = Case {
        name: "fyers",
        broker: &FyersBroker::with_urls(symbols(), urls)
            .with_retry_base(std::time::Duration::from_millis(1)),
        auth: AuthToken::new("APPID-100:access-token"),
        fake: &f,
        order: order(),
        envelope: r#"{"s":"error","code":-50,"message":"{}"}"#,
        statuses: BOTH,
    };
    // Code -99 alone says nothing: Fyers sends it for a margin shortfall
    // too. Only without a reason is it unclear.
    c.check(&[
        (
            200,
            r#"{"s":"error","code":-99,"message":" ","id":"25012000002697"}"#,
            true,
        ),
        (
            200,
            r#"{"s":"error","code":-99,"message":"RED:Margin Shortfall:INR 19867.68 Available:INR 109596.67","id":"25012000002697"}"#,
            false,
        ),
    ])
    .await;
}

#[tokio::test]
async fn dhan() {
    use openalgo_desktop_lib::brokers::dhan::{DhanBroker, Variant};
    let f = fake().await;
    let b = DhanBroker::with_urls(
        Variant::Live,
        symbols(),
        f.base.clone(),
        format!("{}/auth", f.base),
        format!("{}/master.csv", f.base),
    )
    .with_retry_base(std::time::Duration::from_millis(1))
    .with_pacing(std::time::Duration::ZERO, std::time::Duration::ZERO);
    let c = Case {
        name: "dhan",
        broker: &b,
        auth: AuthToken::new("1100012345:::eyJhbGciOiJIUzUxMiJ9.test.sig"),
        fake: &f,
        order: order(),
        envelope: r#"{"errorType":"Order_Error","errorCode":"DH-906","errorMessage":"{}"}"#,
        statuses: &[400],
    };
    c.check(&[
        (
            400,
            r#"{"errorType":"Others","errorCode":"DH-910","errorMessage":"Unknown error"}"#,
            true,
        ),
        (
            400,
            r#"{"errorType":"Internal_Server_Error","errorCode":"DH-908","errorMessage":"Order could not be taken"}"#,
            true,
        ),
        (
            400,
            r#"{"errorType":"Network_Error","errorCode":"DH-909","errorMessage":"Order could not be taken"}"#,
            true,
        ),
        (
            400,
            r#"{"errorType":"Order_Error","errorCode":"DH-906","errorMessage":"Basic Order Validation has Failed"}"#,
            false,
        ),
    ])
    .await;
}

#[tokio::test]
async fn groww() {
    use openalgo_desktop_lib::brokers::groww::GrowwBroker;
    let f = fake().await;
    let c = Case {
        name: "groww",
        broker: &GrowwBroker::with_base_url(symbols(), &f.base),
        auth: AuthToken::new("groww-token"),
        fake: &f,
        order: order(),
        envelope: r#"{"status":"FAILURE","error":{"code":"GA001","message":"{}","metadata":null}}"#,
        statuses: BOTH,
    };
    c.check(&[
        (
            400,
            r#"{"status":"FAILURE","error":{"code":"GA003","message":"Order could not be taken"}}"#,
            true,
        ),
        (
            400,
            r#"{"status":"FAILURE","error":{"code":"GA007","message":"Duplicate order reference id"}}"#,
            true,
        ),
        (
            200,
            r#"{"status":"SUCCESS","payload":{"groww_order_id":"GMK1","order_status":"REJECTED","remark":"Insufficient margin"}}"#,
            false,
        ),
    ])
    .await;
}

#[tokio::test]
async fn aliceblue() {
    use openalgo_desktop_lib::brokers::aliceblue::{AliceBlueBroker, Endpoints};
    let f = fake().await;
    let endpoints = Endpoints {
        base: f.base.clone(),
        auth: f.base.clone(),
        master: format!("{}/master", f.base),
        ws: vec!["ws://127.0.0.1:1".into()],
        order_ws: "ws://127.0.0.1:1".into(),
    };
    let c = Case {
        name: "aliceblue",
        broker: &AliceBlueBroker::with_endpoints(symbols(), endpoints),
        auth: AuthToken::new("header.payload.signature").with_user_id("AB1"),
        fake: &f,
        order: order(),
        envelope: r#"{"status":"Not_Ok","message":"{}"}"#,
        statuses: BOTH,
    };
    c.check(&[
        (200, r#"{"status":"Not_Ok","message":"EC003"}"#, true),
        (
            200,
            r#"{"status":"Ok","result":[{"status":"Not_Ok","message":"EC003"}]}"#,
            true,
        ),
        (200, r#"{"status":"Not_Ok","message":"EC912"}"#, false),
        (
            200,
            r#"{"status":"Ok","result":[{"status":"Not_Ok","message":"EC904"}]}"#,
            false,
        ),
    ])
    .await;
}

/// IIFL Capital puts its error code where others say "error".
#[tokio::test]
async fn iiflcapital() {
    use openalgo_desktop_lib::brokers::iiflcapital::IiflCapitalBroker;
    let f = fake().await;
    let c = Case {
        name: "iiflcapital",
        broker: &IiflCapitalBroker::with_base_url(symbols(), &f.base),
        auth: AuthToken::new("eyJhbGciOiJIUzI1NiJ9.e30.sig"),
        fake: &f,
        order: order(),
        envelope: r#"{"status":"EC920","message":"{}"}"#,
        statuses: &[],
    };
    c.check(&[
        (
            200,
            r#"{"status":"EC003","message":"Something went wrong, please try after some time"}"#,
            true,
        ),
        (
            400,
            r#"{"status":"EC003","message":"Order could not be taken"}"#,
            true,
        ),
        (
            200,
            r#"{"status":"Ok","message":"Success","result":[{"status":"EC003","message":"Order could not be taken"}]}"#,
            true,
        ),
        (
            200,
            r#"{"status":"EC954","message":"Invalid quantity for the lot size"}"#,
            false,
        ),
        (
            200,
            r#"{"status":"Ok","message":"Success","result":[{"status":"EC920","message":"RMS: margin exceeds"}]}"#,
            false,
        ),
        (
            400,
            r#"{"status":"EC920","message":"Order price is outside the daily price band"}"#,
            false,
        ),
    ])
    .await;
}

/// An error code beside an order number: IIFL Capital has the order under
/// that number, whatever the code says of it (a plain error word there is
/// its refusal, as before).
#[tokio::test]
async fn iiflcapital_an_error_code_with_an_order_number_is_an_order() {
    use openalgo_desktop_lib::brokers::iiflcapital::IiflCapitalBroker;
    let f = fake().await;
    let b = IiflCapitalBroker::with_base_url(symbols(), &f.base);
    let auth = AuthToken::new("eyJhbGciOiJIUzI1NiJ9.e30.sig");
    for (status, top, row, placed) in [
        (200, "Ok", "EC954", true),
        (200, "EC954", "EC954", true),
        (400, "EC920", "EC920", true),
        (200, "Ok", "error", false),
    ] {
        let said = format!(
            r#"{{"status":"{top}","message":"Quantity check","result":[{{"brokerOrderId":"BO7","status":"{row}","message":"Quantity check"}}]}}"#
        );
        f.reply(status, &said);
        let r = classify(&placing(b.place_order(&auth, &order())).await);
        let right = match &r {
            PlaceOutcome::Accepted { order_id } => placed && order_id == "BO7",
            PlaceOutcome::Refused { .. } => !placed,
            PlaceOutcome::Uncertain { .. } => false,
        };
        assert!(right, "{status} {said}: {r:?}");
    }
}

#[tokio::test]
async fn kotak() {
    use openalgo_desktop_lib::brokers::kotak::KotakBroker;
    let f = fake().await;
    let c = Case {
        name: "kotak",
        broker: &KotakBroker::with_urls(symbols(), f.base.clone(), format!("{}/5config", f.base))
            .with_retry_base(std::time::Duration::from_millis(2)),
        auth: AuthToken::new(format!(
            "trade-tok:::trade-sid:::{}/:::acc-tok:::E43",
            f.base
        )),
        fake: &f,
        order: order(),
        envelope: r#"{"stat":"Not_Ok","emsg":"{}","stCode":1005}"#,
        statuses: BOTH,
    };
    c.check(&[(
        400,
        r#"{"stCode":32,"errMsg":"error from core","stat":"Put Order Response : PlaceOrderResponse Failed :Client Order Id Error Client OrderID already exists Data: 0"}"#,
        true,
    )])
    .await;
}

#[tokio::test]
async fn noren_family() {
    use openalgo_desktop_lib::brokers::families::noren::{NorenBroker, NorenEndpoints};
    use openalgo_desktop_lib::brokers::{flattrade, shoonya, tradesmart, zebu};
    for (name, cfg) in [
        ("shoonya", &shoonya::CONFIG),
        ("flattrade", &flattrade::CONFIG),
        ("tradesmart", &tradesmart::CONFIG),
        ("zebu", &zebu::CONFIG),
    ] {
        let f = fake().await;
        let endpoints = NorenEndpoints::rebased(cfg, &f.base, "ws://127.0.0.1:1");
        let c = Case {
            name,
            broker: &NorenBroker::with_endpoints(cfg, symbols(), endpoints),
            auth: AuthToken::new("AB1234:::sess-tok"),
            fake: &f,
            order: order(),
            envelope: r#"{"stat":"Not_Ok","emsg":"{}"}"#,
            statuses: BOTH,
        };
        c.check(&[
            (
                200,
                r#"{"stat":"Not_Ok","emsg":"Invalid Input : Order Recieved 11 in a current second exceeds Limit 10 for user"}"#,
                false,
            ),
            (
                200,
                r#"{"stat":"Not_Ok","emsg":"Error Occurred : 2 \"invalid input\""}"#,
                false,
            ),
        ])
        .await;
    }
}

#[tokio::test]
async fn xts_family() {
    use openalgo_desktop_lib::brokers::families::xts::XtsBroker;
    use openalgo_desktop_lib::brokers::{compositedge, fivepaisaxts, iifl};
    for (name, cfg) in [
        ("fivepaisaxts", &fivepaisaxts::CONFIG),
        ("compositedge", &compositedge::CONFIG),
        ("iifl", &iifl::CONFIG),
    ] {
        let f = fake().await;
        let c = Case {
            name,
            broker: &XtsBroker::with_base_url(cfg, symbols(), &f.base),
            auth: AuthToken::new("eyJhbGciOiJIUzI1NiJ9.interactive.sig"),
            fake: &f,
            order: order(),
            envelope: r#"{"type":"error","code":"e-orders-0005","description":"{}"}"#,
            statuses: BOTH,
        };
        c.check(&[]).await;
    }
}

#[tokio::test]
async fn hdfcsky() {
    use openalgo_desktop_lib::brokers::hdfcsky::HdfcSkyBroker;
    let f = fake().await;
    let c = Case {
        name: "hdfcsky",
        broker: &HdfcSkyBroker::with_base_url(
            symbols(),
            &f.base,
            format!("{}/master.zip", f.base),
            "ws://127.0.0.1:1",
        ),
        auth: AuthToken::new("APPKEY:eyJhbGciOiJIUzI1NiJ9.e30.signature"),
        fake: &f,
        order: order(),
        envelope: r#"{"status":"error","message":"{}"}"#,
        statuses: BOTH,
    };
    c.check(&[]).await;
}

#[tokio::test]
async fn hdfcsecurities() {
    use openalgo_desktop_lib::brokers::hdfcsecurities::HdfcSecuritiesBroker;
    let f = fake().await;
    let c = Case {
        name: "hdfcsecurities",
        broker: &HdfcSecuritiesBroker::with_base_url(
            symbols(),
            &f.base,
            format!("{}/master", f.base),
            "ws://127.0.0.1:1",
        ),
        auth: AuthToken::new("APIKEY1:acc-tok"),
        fake: &f,
        order: order(),
        envelope: r#"{"status":"error","message":"{}"}"#,
        statuses: BOTH,
    };
    c.check(&[]).await;
}

#[tokio::test]
async fn fivepaisa() {
    use openalgo_desktop_lib::brokers::fivepaisa::{FivepaisaBroker, Session};
    let f = fake().await;
    let session = Session {
        api_key: "APPKEY".into(),
        client_code: "50001234".into(),
        access_token: "eyJhbGciOiJIUzI1NiJ9.e30.sig".into(),
    };
    let c = Case {
        name: "fivepaisa",
        broker: &FivepaisaBroker::with_urls(symbols(), &f.base, format!("{}/master.csv", f.base)),
        auth: AuthToken::new(session.encode()),
        fake: &f,
        order: order(),
        envelope: r#"{"head":{"status":"0","statusDescription":"Success"},"body":{"BrokerOrderID":0,"Status":1,"Message":"{}"}}"#,
        statuses: &[200],
    };
    c.check(&[]).await;
}

#[tokio::test]
async fn nuvama() {
    use openalgo_desktop_lib::brokers::nuvama::{NuvamaBroker, NuvamaUrls};
    let f = fake().await;
    let c = Case {
        name: "nuvama",
        broker: &NuvamaBroker::with_base_url(symbols(), NuvamaUrls::rebased(&f.base, 1)),
        auth: AuthToken::new("AUTH:::SOURCE:::APPID:::ACC01:::EQ:::KEY01"),
        fake: &f,
        order: order(),
        envelope: r#"{"error":{"actCd":"54","errCd":"ETRD0009","errMsg":"{}"}}"#,
        statuses: BOTH,
    };
    c.check(&[]).await;
}

#[tokio::test]
async fn firstock() {
    use openalgo_desktop_lib::brokers::firstock::FirstockBroker;
    let f = fake().await;
    let c = Case {
        name: "firstock",
        broker: &FirstockBroker::with_urls(symbols(), &f.base, "ws://127.0.0.1:1"),
        auth: AuthToken::new("AB1234:::jkey-1"),
        fake: &f,
        order: order(),
        envelope: r#"{"status":"failed","code":"400","error":{"message":"{}"}}"#,
        statuses: BOTH,
    };
    c.check(&[]).await;
}

/// Firstock writes "too many requests" as plain text. It took nothing then,
/// so the order is a refusal once it was tried again, unless the status is
/// no answer or the text says that the order may be there: then it went out
/// once, and the trader reads that it may have been taken.
#[tokio::test]
async fn firstock_a_plain_text_rate_limit() {
    use openalgo_desktop_lib::brokers::firstock::FirstockBroker;
    const LIMITED: &str = "Rate limit exceeded. Please slow down";
    const MAY_EXIST: &str = "Rate limit exceeded: the order is being processed";
    let f = fake().await;
    let b = FirstockBroker::with_urls(symbols(), &f.base, "ws://127.0.0.1:1");
    let auth = AuthToken::new("AB1234:::jkey-1");
    for (status, said, unknown) in [
        (200, LIMITED, false),
        (400, LIMITED, false),
        (429, LIMITED, false),
        (503, LIMITED, true),
        (408, LIMITED, true),
        (200, MAY_EXIST, true),
    ] {
        f.reply(status, said);
        let sends = if unknown { 1 } else { 2 };
        let before = f.sent("/placeOrder");
        let r = classify(&placing(b.place_order(&auth, &order())).await);
        assert_eq!(f.sent("/placeOrder") - before, sends, "{status} {said}");
        assert_eq!(r.is_uncertain(), unknown, "{status} {said}: {r:?}");
        assert!(!matches!(r, PlaceOutcome::Accepted { .. }), "{r:?}");
        if let PlaceOutcome::Uncertain { reason, .. } = r {
            assert!(reason.contains("Check the order book"), "{reason}");
        }
        // A cancel is a write as well.
        let before = f.sent("/cancelOrder");
        let e = b.cancel_order(&auth, "9001").await.unwrap_err();
        assert_eq!(f.sent("/cancelOrder") - before, sends, "{status} {said}");
        let told = e.client_message().contains("Check the order book");
        assert_eq!(told, unknown, "{status} {said}: {e:?}");
    }
    // A read is still repeated, whatever the status.
    f.reply(503, LIMITED);
    assert!(b.get_order_book(&auth).await.is_err());
    assert_eq!(f.sent("/orderBook"), 2);
}

#[tokio::test]
async fn pocketful() {
    use openalgo_desktop_lib::brokers::pocketful::PocketfulBroker;
    let f = fake().await;
    let c = Case {
        name: "pocketful",
        broker: &PocketfulBroker::with_base_url(
            symbols(),
            &f.base,
            "ws://127.0.0.1:1",
            format!("{}/master", f.base),
        ),
        auth: AuthToken::new("acc-pf-1").with_user_id("AB1234"),
        fake: &f,
        order: order(),
        envelope: r#"{"status":"error","message":"{}","error_code":40000,"data":[]}"#,
        statuses: BOTH,
    };
    c.check(&[]).await;
}

#[tokio::test]
async fn motilal() {
    use openalgo_desktop_lib::brokers::motilal::MotilalBroker;
    let f = fake().await;
    let c = Case {
        name: "motilal",
        broker: &MotilalBroker::with_urls(
            symbols(),
            &f.base,
            "ws://127.0.0.1:1",
            "ws://127.0.0.1:1",
        ),
        auth: AuthToken::new("AT1:::ACC1:::AB1234:::KEY1:::SEC1"),
        fake: &f,
        order: order(),
        envelope: r#"{"status":"FAILURE","message":"{}","errorcode":"MO2016"}"#,
        statuses: BOTH,
    };
    c.check(&[]).await;
}

#[tokio::test]
async fn mstock() {
    use openalgo_desktop_lib::brokers::mstock::MstockBroker;
    let f = fake().await;
    let c = Case {
        name: "mstock",
        broker: &MstockBroker::with_urls(symbols(), &f.base, &f.base, "ws://127.0.0.1:1"),
        auth: AuthToken::new("eyJhbGciOiJIUzI1NiJ9.e30.sig:::PRIVATEKEY123"),
        fake: &f,
        order: order(),
        envelope: r#"{"status":false,"message":"{}","errorcode":"AB4000","data":null}"#,
        statuses: BOTH,
    };
    c.check(&[]).await;
}

#[tokio::test]
async fn definedge() {
    use openalgo_desktop_lib::brokers::definedge::{DefinedgeBroker, Endpoints};
    let f = fake().await;
    let endpoints = Endpoints {
        signin: format!("{}/signin", f.base),
        trade: format!("{}/dart/v1", f.base),
        data: format!("{}/sds", f.base),
        master: format!("{}/public/allmaster.zip", f.base),
        ws: "ws://127.0.0.1:9/NorenWSTRTP/".into(),
    };
    let c = Case {
        name: "definedge",
        broker: &DefinedgeBroker::with_endpoints(symbols(), endpoints).with_fast_timing(),
        auth: AuthToken::new("sess-1:::suser-1:::API-TOKEN-1"),
        fake: &f,
        order: order(),
        envelope: r#"{"status":"ERROR","message":"{}"}"#,
        statuses: BOTH,
    };
    c.check(&[]).await;
}

#[tokio::test]
async fn indmoney() {
    use openalgo_desktop_lib::brokers::indmoney::{Endpoints, IndmoneyBroker};
    let f = fake().await;
    let endpoints = Endpoints {
        api: f.base.clone(),
        token: f.base.clone(),
        prices_ws: "ws://127.0.0.1:1".into(),
        orders_ws: "ws://127.0.0.1:1".into(),
    };
    let c = Case {
        name: "indmoney",
        broker: &IndmoneyBroker::with_endpoints(symbols(), endpoints),
        auth: AuthToken::new("ind-tok-123"),
        fake: &f,
        order: order(),
        envelope: r#"{"status":"failure","error":{"msg":"{}"}}"#,
        statuses: BOTH,
    };
    c.check(&[(
        200,
        r#"{"status":"failure","error":{"msg":"no order number in RS response"}}"#,
        true,
    )])
    .await;
}

#[tokio::test]
async fn samco() {
    use openalgo_desktop_lib::brokers::samco::SamcoBroker;
    let f = fake().await;
    let c = Case {
        name: "samco",
        broker: &SamcoBroker::with_urls(symbols(), &f.base, &f.base, "ws://127.0.0.1:1"),
        auth: AuthToken::new("<SESSION_TOKEN>"),
        fake: &f,
        order: order(),
        envelope: r#"{"status":"Failure","statusMessage":"{}"}"#,
        statuses: BOTH,
    };
    c.check(&[]).await;
}

#[tokio::test]
async fn nubra() {
    use openalgo_desktop_lib::brokers::nubra::NubraBroker;
    let f = fake().await;
    let c = Case {
        name: "nubra",
        broker: &NubraBroker::with_base_url(symbols(), &f.base).with_fast_timings(),
        auth: AuthToken::new("SESS1"),
        fake: &f,
        order: order(),
        envelope: r#"{"error":"{}"}"#,
        statuses: &[400],
    };
    c.check(&[]).await;
}

#[tokio::test]
async fn paytm() {
    use openalgo_desktop_lib::brokers::paytm::PaytmBroker;
    let f = fake().await;
    let c = Case {
        name: "paytm",
        broker: &PaytmBroker::with_base_url(symbols(), &f.base, &f.base, "ws://127.0.0.1:1"),
        auth: AuthToken::new("acc-1"),
        fake: &f,
        order: order(),
        envelope: r#"{"status":"error","message":"{}","data":null}"#,
        statuses: BOTH,
    };
    c.check(&[]).await;
}

#[tokio::test]
async fn tradejini() {
    use openalgo_desktop_lib::brokers::tradejini::TradejiniBroker;
    let f = fake().await;
    let c = Case {
        name: "tradejini",
        broker: &TradejiniBroker::with_urls(symbols(), &f.base, "ws://127.0.0.1:1"),
        auth: AuthToken::new("APPKEY0123456789:access-xyz"),
        fake: &f,
        order: order(),
        envelope: r#"{"s":"error","msg":"{}"}"#,
        statuses: BOTH,
    };
    c.check(&[]).await;
}

#[tokio::test]
async fn arrow() {
    use openalgo_desktop_lib::brokers::arrow::{ArrowBroker, ArrowUrls};
    let f = fake().await;
    let c = Case {
        name: "arrow",
        broker: &ArrowBroker::with_base_url(
            symbols(),
            ArrowUrls::rebased(&f.base, "ws://127.0.0.1:1"),
        ),
        auth: AuthToken::new("APP1:jwt-abc"),
        fake: &f,
        order: order(),
        envelope: r#"{"status":"error","message":"{}"}"#,
        statuses: BOTH,
    };
    c.check(&[]).await;
}

#[tokio::test]
async fn rupeezy() {
    use openalgo_desktop_lib::brokers::rupeezy::{RupeezyBroker, RupeezyUrls};
    let f = fake().await;
    let c = Case {
        name: "rupeezy",
        broker: &RupeezyBroker::with_base_url(
            symbols(),
            RupeezyUrls::rebased(&f.base, "ws://127.0.0.1:1"),
        ),
        auth: AuthToken::new("rupeezy-token"),
        fake: &f,
        order: order(),
        envelope: r#"{"status":"error","code":"e-101","message":"{}"}"#,
        statuses: BOTH,
    };
    c.check(&[]).await;
}

#[tokio::test]
async fn sahi() {
    use openalgo_desktop_lib::brokers::sahi::SahiBroker;
    let f = fake().await;
    let c = Case {
        name: "sahi",
        broker: &SahiBroker::with_urls(
            symbols(),
            &f.base,
            &f.base,
            format!("{}/master.csv", f.base),
            "ws://127.0.0.1:9",
        ),
        auth: AuthToken::new("tok123"),
        fake: &f,
        order: order(),
        envelope: r#"{"code":"ORDER_NOT_TAKEN","message":"{}"}"#,
        statuses: &[400],
    };
    c.check(&[]).await;
}
