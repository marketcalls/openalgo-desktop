//! What is done with the rest of a split after an order that the broker
//! answered without making clear whether it took it. An exit of the scalping
//! page stops there, whatever the broker said. A split asked for through
//! `/api/v1` (`splitorder`, and a `splitsize` on `optionsorder` or a leg of
//! `optionsmultiorder`) stops only after an answer that was lost, as up to
//! 1.0.15: after an error the broker did state, unclear as it is, the rest
//! goes out (the web never stops). Against the whole app at Angel One.

use crate::broker_support::{app_at_angel, fake, App, Fake};
use openalgo_desktop_lib::scalping::service::reducing_exit;
use openalgo_desktop_lib::services::batch_order_service::{split_order, SPLIT_HELD};
use openalgo_desktop_lib::services::freeze_qty_service::FreezeLimits;
use openalgo_desktop_lib::services::options_order_service::{options_multi_order, options_order};
use openalgo_desktop_lib::services::{Reply, Route};
use serde_json::{json, Value};

const OPT: &str = "NIFTY06OCT2622000CE";

/// Errors that Angel One states, and that may belong to a placed order: by
/// their words, or by a status that is no answer to the order.
const STATED: [(u16, &str); 2] = [
    (
        200,
        r#"{"status":false,"message":"Something Went Wrong, Please Try After Sometime","errorcode":"AB1004","data":null}"#,
    ),
    (
        408,
        r#"{"status":false,"message":"The order was not taken","errorcode":"AB4008","data":null}"#,
    ),
];

/// Answers that are lost, or say nothing about the order.
const LOST: [(u16, &str); 3] = [
    (502, ""),
    (
        503,
        r#"{"status":false,"message":"RMS:Margin Exceeds","errorcode":"AB1007","data":null}"#,
    ),
    (200, r#"{"status":true}"#),
];

const REFUSED: (u16, &str) = (
    200,
    r#"{"status":false,"message":"RMS:Margin Exceeds","errorcode":"AB1007","data":null}"#,
);

/// An app whose every order is answered with `said`.
async fn answering(said: (u16, &str)) -> (Fake, App) {
    let f = fake().await;
    let app = app_at_angel(&f);
    f.route("placeOrder", said.0, said.1);
    let index = app.ctx.symbols.by_symbol("NSE_INDEX", "NIFTY").unwrap();
    let nifty = json!({"status": true, "message": "SUCCESS", "errorcode": "", "data": {
        "fetched": [{"exchange": "NSE", "symbolToken": index.token, "ltp": 22000.0}]}});
    f.route("/quote", 200, &nifty.to_string());
    (f, app)
}

/// Checks a split of three orders: `rows` are its rows, and the reply says
/// to the callers inside the app that some of it is unknown.
fn check(f: &Fake, reply: &Reply, rows: &Value, sent: usize, at: &str) {
    assert_eq!(f.sent("placeOrder"), sent, "{at}: {}", reply.body);
    let rows = rows.as_array().unwrap();
    assert_eq!(rows.len(), 3, "{at}: a row for every order: {rows:?}");
    for (n, row) in rows.iter().enumerate() {
        assert_eq!(row["status"], "error", "{at}: {row}");
        assert_eq!(row["message"] == SPLIT_HELD, n >= sent, "{at}: {row}");
    }
    assert!(reply.is_uncertain(), "{at}: {}", reply.body);
}

fn split_request() -> Value {
    json!({"strategy": "t", "symbol": OPT, "exchange": "NFO", "action": "SELL",
        "quantity": 195, "splitsize": 65, "pricetype": "MARKET", "product": "MIS"})
}

#[tokio::test]
async fn an_api_split_stops_after_a_lost_answer_and_not_after_a_stated_error() {
    for (answers, sent) in [(&STATED[..], 3), (&LOST[..], 1)] {
        for said in answers {
            let (f, app) = answering(*said).await;
            let r = split_order(&app.ctx, &split_request(), Route::API).await;
            check(&f, &r, &r.body["results"], sent, &format!("{said:?}"));
            // The reconciler can look for one order by its tag, not three.
            assert_eq!(r.client_tag().is_some(), sent == 1, "{said:?}");
            app.ctx.shutdown().await;
        }
    }
}

/// The options routes split on the same rule.
#[tokio::test]
async fn an_options_split_stops_after_a_lost_answer_and_not_after_a_stated_error() {
    for (said, sent) in [(STATED[0], 3), (LOST[0], 1)] {
        let (f, app) = answering(said).await;
        let one = json!({"strategy": "t", "underlying": "NIFTY", "exchange": "NSE_INDEX",
            "expiry_date": "06OCT26", "offset": "ATM", "option_type": "CE", "action": "BUY",
            "quantity": 195, "splitsize": 65, "pricetype": "MARKET", "product": "NRML"});
        let r = options_order(&app.ctx, &one, Route::API).await;
        check(&f, &r, &r.body["results"], sent, "optionsorder");
        app.ctx.shutdown().await;

        let (f, app) = answering(said).await;
        let multi = json!({"strategy": "t", "underlying": "NIFTY", "exchange": "NSE_INDEX",
            "expiry_date": "06OCT26", "legs": [{"offset": "ATM", "option_type": "CE",
            "action": "BUY", "quantity": 195, "splitsize": 65, "pricetype": "MARKET",
            "product": "NRML"}]});
        let r = options_multi_order(&app.ctx, &multi, Route::API).await;
        let rows = &r.body["results"][0]["split_results"];
        check(&f, &r, rows, sent, "optionsmultiorder");
        app.ctx.shutdown().await;
    }
}

/// The scalping page's exit reduces a position that the first order may
/// already have reduced, so it stops after any doubt.
#[tokio::test]
async fn a_scalping_exit_stops_after_any_order_in_doubt() {
    let lots = FreezeLimits::default().for_option(OPT, "NFO") / 65;
    let doubts = STATED.iter().chain(&LOST).map(|said| (*said, 1));
    for (said, sent) in doubts.chain([(REFUSED, 3)]) {
        let (f, app) = answering(said).await;
        let r = reducing_exit(&app.ctx, false, OPT, "NFO", "MIS", "SELL", lots * 65 * 3).await;
        assert_eq!(f.sent("placeOrder"), sent, "{said:?}: {}", r.body);
        // 500: the trader is told that the exit is not confirmed.
        let status = if sent == 1 { 500 } else { 200 };
        assert_eq!(r.status, status, "{said:?}: {}", r.body);
        app.ctx.shutdown().await;
    }
}
