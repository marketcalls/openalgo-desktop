//! What is done with the rest of a split after an order that the broker
//! answered without making clear whether it took it. A split asked for through
//! `/api/v1` (`splitorder`, and a `splitsize` on `optionsorder` or a leg of
//! `optionsmultiorder`) stops only after an answer that was lost: after an
//! error the broker did state, unclear as it is, the rest goes out, as on
//! the web, which never stops. A Close on the scalping page stops there,
//! whatever the broker said (`scalping::answers`). Against the whole app at
//! Angel One.

use crate::broker_support::{app_at_angel, fake, App, Fake};
use async_trait::async_trait;
use openalgo_desktop_lib::events::{Event, Lane, Subscriber, Topic};
use openalgo_desktop_lib::services::batch_order_service::{split_order, SPLIT_HELD};
use openalgo_desktop_lib::services::options_order_service::{options_multi_order, options_order};
use openalgo_desktop_lib::services::{Reply, Route};
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;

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

/// Hears the rows of every split's event.
struct SplitEvents(mpsc::UnboundedSender<Value>);

#[async_trait]
impl Subscriber for SplitEvents {
    fn name(&self) -> &'static str {
        "test-splits"
    }
    fn topics(&self) -> Vec<Topic> {
        vec![Topic::SplitCompleted]
    }
    async fn handle(&self, event: Arc<Event>) {
        if let Event::SplitCompleted { meta, .. } = &*event {
            let _ = self.0.send(meta.response_data["results"].clone());
        }
    }
}

/// The event of a split says which of its orders have no clear answer, for
/// the alerts. The reply's rows stay the web's: a client of `/api/v1` sees
/// no such field.
#[tokio::test]
async fn the_event_of_a_split_marks_the_orders_without_a_clear_answer() {
    let refused = (
        200,
        r#"{"status":false,"message":"RMS:Margin Exceeds","errorcode":"AB1007","data":null}"#,
    );
    for (said, unclear) in [(STATED[0], 3), (LOST[0], 1), (refused, 0)] {
        let (_f, app) = answering(said).await;
        let (tx, mut events) = mpsc::unbounded_channel();
        app.ctx
            .bus
            .subscribe(Arc::new(SplitEvents(tx)), Lane::BestEffort);
        let r = split_order(&app.ctx, &split_request(), Route::API).await;
        let rows = tokio::time::timeout(Duration::from_secs(10), events.recv());
        let rows = rows.await.expect("the split's event").unwrap();
        let rows = rows.as_array().unwrap();
        assert_eq!(rows.len(), 3, "{said:?}");
        for (n, row) in rows.iter().enumerate() {
            let marked = row.get("unclear") == Some(&json!(true));
            assert_eq!(marked, n < unclear, "{said:?}: {row}");
            assert_eq!(row["message"], r.body["results"][n]["message"]);
        }
        assert!(!r.body.to_string().contains("unclear"), "{}", r.body);
        app.ctx.shutdown().await;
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
