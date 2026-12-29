//! A SINGLE GTT with a MARKET order, at the brokers that take only a limit
//! price there: Zerodha, Angel One, and Fyers on BFO. The limit goes around
//! the trigger, where the price is when the order is sent, not around the
//! last price of the day the GTT was set (web openalgo#2975): a breakout buy
//! at 110 set at 100 went out with a limit of 101 and never filled, and a
//! stop at 90 with a limit of 99 did not sell. Each broker's own adapter
//! against a fake of it whose last price is 100.

use crate::broker_support::{fake, sbin, Fake};
use openalgo_desktop_lib::brokers::angel::AngelBroker;
use openalgo_desktop_lib::brokers::common::mapping::{Action, PriceType, Product};
use openalgo_desktop_lib::brokers::common::symbols::{SymToken, SymbolResolver};
use openalgo_desktop_lib::brokers::fyers::{FyersBroker, FyersUrls};
use openalgo_desktop_lib::brokers::types::*;
use openalgo_desktop_lib::brokers::zerodha::ZerodhaBroker;
use openalgo_desktop_lib::brokers::Broker;
use serde_json::{json, Value};

const ZERODHA_GTT: &str = "/gtt/triggers";
const ANGEL_QUOTE: &str = "/market/v1/quote";
const FYERS_GTT: &str = "/api/v3/gtt/orders/sync";
const FYERS_QUOTE: &str = "/data/depth";
const OPTION: &str = "SENSEX03NOV2682000CE";

/// Which field of the request carries the trigger: `placegttorder` and
/// `modifygttorder` send it as the stop-loss or as the target trigger.
#[derive(Debug, Clone, Copy)]
enum In {
    Trigger,
    StopLoss,
    Target,
}

const FIELDS: [In; 3] = [In::Trigger, In::StopLoss, In::Target];

/// A MARKET GTT of `quantity` that fires at `trigger`.
fn gtt(key: QuoteKey, quantity: i64, action: Action, trigger: f64, field: In) -> GttRequest {
    let mut g = GttRequest {
        key,
        trigger_type: GttTriggerType::Single,
        action,
        product: Product::Nrml,
        quantity,
        pricetype: PriceType::Market,
        price: 0.0,
        trigger_price: 0.0,
        triggerprice_sl: 0.0,
        stoploss: 0.0,
        triggerprice_tg: 0.0,
        target: 0.0,
        last_price: None,
        expires_at: None,
        strategy: None,
    };
    match field {
        In::Trigger => g.trigger_price = trigger,
        In::StopLoss => g.triggerprice_sl = trigger,
        In::Target => g.triggerprice_tg = trigger,
    }
    g
}

fn sbin_gtt(action: Action, trigger: f64, field: In) -> GttRequest {
    gtt(QuoteKey::new("NSE", "SBIN"), 1, action, trigger, field)
}

fn option_gtt(action: Action, trigger: f64, field: In) -> GttRequest {
    gtt(QuoteKey::new("BFO", OPTION), 20, action, trigger, field)
}

/// A breakout buy and a stop on a share: 1 % past 110, 2 % past 90.
const SHARE: [(Action, f64, f64); 2] = [(Action::Buy, 110.0, 111.1), (Action::Sell, 90.0, 88.2)];
/// The same on an option: 2 % past 110, 3 % past 90.
const ON_OPTION: [(Action, f64, f64); 2] =
    [(Action::Buy, 110.0, 112.2), (Action::Sell, 90.0, 87.3)];

fn symbols() -> SymbolResolver {
    let symbols = SymbolResolver::new();
    let option = SymToken {
        symbol: OPTION.into(),
        brsymbol: "BSE:SENSEX26NOV82000CE".into(),
        name: "SENSEX".into(),
        exchange: "BFO".into(),
        brexchange: "BFO".into(),
        token: "1".into(),
        expiry: "03-NOV-26".into(),
        strike: 82000.0,
        lot_size: 20,
        instrument_type: "CE".into(),
        ..sbin()
    };
    symbols.load(vec![sbin(), option]);
    symbols
}

/// The one element of what one request sent.
fn only<T>(mut sent: Vec<T>) -> T {
    assert_eq!(sent.len(), 1, "one request");
    sent.remove(0)
}

/// A number, or a number as text, as Angel One takes its prices.
fn number(v: &Value) -> f64 {
    v.as_f64()
        .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
        .unwrap_or(f64::NAN)
}

async fn at_zerodha() -> (Fake, ZerodhaBroker, AuthToken) {
    let f = fake().await;
    f.reply(200, r#"{"status":"success","data":{"trigger_id":123}}"#);
    let quote = json!({"status": "success", "data": {"NSE:SBIN-EQ": {"last_price": 100.0}}});
    f.route("/quote", 200, &quote.to_string());
    let b = ZerodhaBroker::with_base_url(symbols(), f.base.clone());
    (f, b, AuthToken::new("api_key:access_token"))
}

#[tokio::test]
async fn at_zerodha_the_limit_goes_around_the_trigger() {
    for (action, trigger, limit) in SHARE {
        for field in FIELDS {
            for modify in [false, true] {
                let (f, b, auth) = at_zerodha().await;
                let req = sbin_gtt(action, trigger, field);
                let case = format!("{action:?} {trigger} in {field:?}, modify {modify}");
                let sent = match modify {
                    false => b.place_gtt(&auth, &req).await,
                    true => b.modify_gtt(&auth, "123", &req).await,
                };
                assert_eq!(sent.unwrap().trigger_id, "123", "{case}");
                let read = |name| -> Value {
                    let field = only(f.form_field_to(ZERODHA_GTT, name));
                    serde_json::from_str(&field).unwrap()
                };
                let (orders, condition) = (read("orders"), read("condition"));
                assert_eq!(orders[0]["order_type"], "LIMIT", "{case}");
                assert_eq!(orders[0]["price"], json!(limit), "{case}");
                assert_eq!(condition["trigger_values"], json!([trigger]), "{case}");
                // Kite asks for the last price beside it, and it stays that.
                assert_eq!(condition["last_price"], json!(100.0), "{case}");
            }
        }
    }
}

async fn at_angel(quote: (u16, &str)) -> (Fake, AngelBroker, AuthToken) {
    let f = fake().await;
    let done = r#"{"status":true,"message":"SUCCESS","errorcode":"","data":{"id":"1234567"}}"#;
    f.reply(200, done);
    f.route(ANGEL_QUOTE, quote.0, quote.1);
    let b = AngelBroker::with_base_url(symbols(), f.base.clone());
    (f, b, AuthToken::new("myapikey:jwt.token.sig"))
}

const ANGEL_AT_100: &str = r#"{"status":true,"message":"SUCCESS","errorcode":"","data":{"fetched":[{"exchange":"NSE","tradingSymbol":"SBIN-EQ","symbolToken":"3045","ltp":100.0}],"unfetched":[]}}"#;

/// Angel One is not asked for the last price any more: nothing it says of it
/// changes the order, and a quote that fails does not refuse the GTT.
#[tokio::test]
async fn at_angel_the_limit_goes_around_the_trigger() {
    let refused = r#"{"status":false,"message":"Access denied","errorcode":"AB1019","data":null}"#;
    for (action, trigger, limit) in SHARE {
        for (field, quote) in
            FIELDS
                .into_iter()
                .zip([(200, ANGEL_AT_100), (200, ANGEL_AT_100), (403, refused)])
        {
            for (modify, rule) in [(false, "createRule"), (true, "modifyRule")] {
                let (f, b, auth) = at_angel(quote).await;
                let req = sbin_gtt(action, trigger, field);
                let case = format!("{action:?} {trigger} in {field:?}, modify {modify}");
                let sent = match modify {
                    false => b.place_gtt(&auth, &req).await,
                    true => b.modify_gtt(&auth, "1234567", &req).await,
                };
                assert_eq!(sent.unwrap().trigger_id, "1234567", "{case}");
                let body = only(f.bodies_to(rule));
                assert_eq!(number(&body["price"]), limit, "{case}: {body}");
                assert_eq!(number(&body["triggerprice"]), trigger, "{case}: {body}");
            }
        }
    }
}

async fn at_fyers(quote: (u16, String)) -> (Fake, FyersBroker, AuthToken) {
    let f = fake().await;
    f.reply(200, r#"{"s":"ok","code":1101,"id":"25100300000009"}"#);
    f.route(FYERS_QUOTE, quote.0, &quote.1);
    let urls = FyersUrls {
        api: f.base.clone(),
        public: f.base.clone(),
        ..FyersUrls::default()
    };
    let b = FyersBroker::with_urls(symbols(), urls);
    (f, b, AuthToken::new("APPID-100:access-token"))
}

/// Fyers takes no Market GTT on BFO. When the last price could not be read
/// the GTT went out with the price that a MARKET request has, zero.
#[tokio::test]
async fn at_fyers_on_bfo_the_limit_goes_around_the_trigger() {
    let at_100 = json!({"s": "ok", "code": 200,
        "d": {"BSE:SENSEX26NOV82000CE": {"ltp": 100.0}}});
    let no_quote = json!({"s": "error", "code": -300, "message": "Invalid symbol"});
    for (action, trigger, limit) in ON_OPTION {
        for (field, quote) in FIELDS.into_iter().zip([&at_100, &at_100, &no_quote]) {
            for modify in [false, true] {
                let (f, b, auth) = at_fyers((200, quote.to_string())).await;
                let req = option_gtt(action, trigger, field);
                let case = format!("{action:?} {trigger} in {field:?}, modify {modify}");
                let sent = match modify {
                    false => b.place_gtt(&auth, &req).await,
                    true => b.modify_gtt(&auth, "25100300000009", &req).await,
                };
                assert_eq!(sent.unwrap().trigger_id, "25100300000009", "{case}");
                let leg = only(f.bodies_to(FYERS_GTT))["orderInfo"]["leg1"].clone();
                let want = json!({"price": limit, "triggerPrice": trigger, "qty": 20, "type": 1});
                assert_eq!(leg, want, "{case}");
            }
        }
    }
}
