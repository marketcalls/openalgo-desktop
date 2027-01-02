//! Every order endpoint publishes the web's event on the bus (live and
//! analyzer mode), with the web's payload fields and never the API key;
//! analyzer toggling starts and stops the sandbox engine.

use crate::api_v1_support;

use api_v1_support::H;
use openalgo_desktop_lib::brokers::types::{Order, Position};
use openalgo_desktop_lib::events::{Event, Mode};
use serde_json::{json, Value};

fn order_body() -> Value {
    json!({"strategy": "t", "exchange": "NSE", "symbol": "SBIN", "action": "BUY",
        "quantity": 1, "pricetype": "MARKET", "product": "MIS"})
}

async fn call(h: &H, path: &str, body: Value) -> (u16, Value) {
    let (s, v) = h.post(path, h.with_key(body)).await;
    (s.as_u16(), v)
}

/// Run one call and return the topics it published.
async fn topics_of(
    h: &H,
    path: &str,
    body: Value,
    expect: usize,
) -> (u16, Value, Vec<&'static str>) {
    h.recorder.clear();
    let (s, v) = call(h, path, body).await;
    let ev = h.recorder.wait_for(expect).await;
    (s, v, ev.iter().map(|e| e.topic().as_str()).collect())
}

fn no_key_anywhere(h: &H) {
    for e in h.recorder.events.lock().iter() {
        if let Some(m) = e.meta() {
            let text = m.request_data.to_string();
            assert!(
                !text.contains(&h.key),
                "API key leaked into {:?}",
                e.topic()
            );
            assert!(m.request_data.get("apikey").is_none());
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn live_order_endpoints_publish_web_events() {
    let h = H::new().await;
    h.analyze(false);

    let (s, v, t) = topics_of(&h, "/api/v1/placeorder", order_body(), 1).await;
    assert_eq!(
        (s, t.as_slice()),
        (200, ["order.placed"].as_slice()),
        "{}",
        v
    );
    assert_eq!(v, json!({"status": "success", "orderid": "MOCK-1"}));
    {
        let ev = h.recorder.events.lock();
        match ev[0].as_ref() {
            Event::OrderPlaced {
                meta,
                symbol,
                exchange,
                orderid,
                action,
                quantity,
                ..
            } => {
                assert_eq!(meta.mode, Mode::Live);
                assert_eq!(meta.api_type, "placeorder");
                assert_eq!(
                    (symbol.as_str(), exchange.as_str(), orderid.as_str()),
                    ("SBIN", "NSE", "MOCK-1")
                );
                assert_eq!((action.as_str(), *quantity), ("BUY", 1.into()));
            }
            other => panic!("unexpected {:?}", other.topic()),
        }
    }

    h.mock
        .order_ids
        .lock()
        .push_back(Err("Insufficient margin".into()));
    let (s, v, t) = topics_of(&h, "/api/v1/placeorder", order_body(), 1).await;
    assert_eq!((s, t.as_slice()), (400, ["order.failed"].as_slice()));
    assert_eq!(v["message"], "Insufficient margin");

    // Smart order: flat -> 5 places; already at 5 is a no-action.
    let mut smart = order_body();
    smart["position_size"] = json!(5);
    smart["quantity"] = json!(5);
    let (s, _, t) = topics_of(&h, "/api/v1/placesmartorder", smart.clone(), 1).await;
    assert_eq!((s, t.as_slice()), (200, ["order.placed"].as_slice()));
    *h.mock.positions.lock() = Some(Ok(vec![Position {
        symbol: "SBIN".into(),
        exchange: "NSE".into(),
        product: "MIS".into(),
        quantity: 5,
        average_price_basis: None,
        overnight_quantity: 0,
        average_price: 800.0,
        ltp: 801.0,
        pnl: 5.0,
        realized_pnl: 0.0,
        unrealized_pnl: 5.0,
        buy_quantity: 5,
        buy_value: 4000.0,
        sell_quantity: 0,
        sell_value: 0.0,
    }]));
    let (s, v, t) = topics_of(&h, "/api/v1/placesmartorder", smart, 1).await;
    assert_eq!((s, t.as_slice()), (200, ["order.no_action"].as_slice()));
    assert_eq!(
        v,
        json!({"status": "success", "message": "Positions Already Matched. No Action needed."})
    );

    let modify = json!({"strategy": "t", "exchange": "NSE", "symbol": "SBIN", "orderid": "MOCK-1",
        "action": "BUY", "product": "MIS", "pricetype": "LIMIT", "price": 800, "quantity": 1,
        "disclosed_quantity": 0, "trigger_price": 0});
    let (s, v, t) = topics_of(&h, "/api/v1/modifyorder", modify.clone(), 1).await;
    assert_eq!((s, t.as_slice()), (200, ["order.modified"].as_slice()));
    assert_eq!(v, json!({"status": "success", "orderid": "MOCK-1"}));
    *h.mock.modify.lock() = Some(Err("Order already complete".into()));
    let (s, _, t) = topics_of(&h, "/api/v1/modifyorder", modify, 1).await;
    assert_eq!((s, t.as_slice()), (400, ["order.modify_failed"].as_slice()));

    let (s, _, t) = topics_of(
        &h,
        "/api/v1/cancelorder",
        json!({"strategy": "t", "orderid": "MOCK-1"}),
        1,
    )
    .await;
    assert_eq!((s, t.as_slice()), (200, ["order.cancelled"].as_slice()));
    *h.mock.cancel.lock() = Some(Err("Order not found".into()));
    let (s, _, t) = topics_of(
        &h,
        "/api/v1/cancelorder",
        json!({"strategy": "t", "orderid": "X"}),
        1,
    )
    .await;
    assert_eq!((s, t.as_slice()), (400, ["order.cancel_failed"].as_slice()));
    *h.mock.cancel.lock() = None;

    *h.mock.order_book.lock() = Some(Ok(vec![Order {
        order_tag: None,
        reported_filled_quantity: None,
        order_id: "MOCK-9".into(),
        exchange_order_id: None,
        symbol: "SBIN".into(),
        exchange: "NSE".into(),
        side: "BUY".into(),
        quantity: 1,
        filled_quantity: 0,
        pending_quantity: 1,
        price: 700.0,
        trigger_price: 0.0,
        average_price: 0.0,
        order_type: "LIMIT".into(),
        product: "MIS".into(),
        status: "open".into(),
        validity: "DAY".into(),
        order_timestamp: "2026-10-05 10:00:00".into(),
        exchange_timestamp: None,
        rejection_reason: None,
    }]));
    let (s, v, t) = topics_of(&h, "/api/v1/cancelallorder", json!({"strategy": "t"}), 1).await;
    assert_eq!(
        (s, t.as_slice()),
        (200, ["orders.all_cancelled"].as_slice())
    );
    assert_eq!(v["canceled_orders"], json!(["MOCK-9"]));
    assert_eq!(
        v["message"],
        "Canceled 1 orders. Failed to cancel 0 orders."
    );

    let (s, v, t) = topics_of(&h, "/api/v1/closeposition", json!({"strategy": "t"}), 1).await;
    assert_eq!((s, t.as_slice()), (200, ["position.closed"].as_slice()));
    assert_eq!(
        v,
        json!({"status": "success", "message": "All Open Positions Squared Off"})
    );

    let basket = json!({"strategy": "t", "orders": [
        {"exchange": "NSE", "symbol": "SBIN", "action": "SELL", "quantity": 1},
        {"exchange": "NSE", "symbol": "INFY", "action": "BUY", "quantity": 1}]});
    let (s, v, t) = topics_of(&h, "/api/v1/basketorder", basket, 1).await;
    assert_eq!((s, t.as_slice()), (200, ["basket.completed"].as_slice()));
    // BUY legs first.
    assert_eq!(v["results"][0]["symbol"], "INFY");

    let mut split = order_body();
    split["quantity"] = json!(5);
    split["splitsize"] = json!(2);
    let (s, v, t) = topics_of(&h, "/api/v1/splitorder", split, 1).await;
    assert_eq!((s, t.as_slice()), (200, ["split.completed"].as_slice()));
    let q: Vec<i64> = v["results"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["quantity"].as_i64().unwrap())
        .collect();
    assert_eq!(q, [2, 2, 1]);

    let opt = json!({"strategy": "t", "underlying": "NIFTY", "exchange": "NSE_INDEX",
        "expiry_date": "06OCT26", "offset": "ATM", "option_type": "CE", "action": "BUY",
        "quantity": 65, "product": "NRML"});
    let (s, v, t) = topics_of(&h, "/api/v1/optionsorder", opt.clone(), 1).await;
    assert_eq!(
        (s, t.as_slice()),
        (200, ["order.placed"].as_slice()),
        "{}",
        v
    );
    assert!(v.get("mode").is_none(), "live has no mode key: {}", v);
    let mut opt_split = opt.clone();
    opt_split["quantity"] = json!(130);
    opt_split["splitsize"] = json!(65);
    let (s, _, t) = topics_of(&h, "/api/v1/optionsorder", opt_split, 1).await;
    assert_eq!((s, t.as_slice()), (200, ["options.completed"].as_slice()));

    let multi = json!({"strategy": "t", "underlying": "NIFTY", "exchange": "NSE_INDEX",
        "expiry_date": "06OCT26", "legs": [
            {"offset": "ATM", "option_type": "CE", "action": "BUY", "quantity": 65},
            {"offset": "OTM2", "option_type": "CE", "action": "SELL", "quantity": 65}]});
    let (s, v, t) = topics_of(&h, "/api/v1/optionsmultiorder", multi, 1).await;
    assert_eq!(
        (s, t.as_slice()),
        (200, ["multiorder.completed"].as_slice()),
        "{}",
        v
    );

    let gtt = json!({"strategy": "t", "trigger_type": "SINGLE", "exchange": "NSE", "symbol": "SBIN",
        "action": "BUY", "product": "CNC", "quantity": 1, "price": 900, "triggerprice_sl": 905});
    let (s, _, t) = topics_of(&h, "/api/v1/placegttorder", gtt.clone(), 1).await;
    assert_eq!((s, t.as_slice()), (200, ["gtt.placed"].as_slice()));
    let mut m = gtt.clone();
    m["trigger_id"] = json!("GTT-1");
    let (s, _, t) = topics_of(&h, "/api/v1/modifygttorder", m, 1).await;
    assert_eq!((s, t.as_slice()), (200, ["gtt.modified"].as_slice()));
    let (s, _, t) = topics_of(
        &h,
        "/api/v1/cancelgttorder",
        json!({"strategy": "t", "trigger_id": "GTT-1"}),
        1,
    )
    .await;
    assert_eq!((s, t.as_slice()), (200, ["gtt.cancelled"].as_slice()));

    // A live validation failure on an order endpoint is published too.
    let (s, v, t) = topics_of(&h, "/api/v1/cancelorder", json!({"strategy": "t"}), 1).await;
    assert_eq!((s, t.as_slice()), (400, ["order.failed"].as_slice()));
    assert_eq!(
        v["message"],
        "{'orderid': ['Missing data for required field.']}"
    );
    assert!(v.get("mode").is_none());

    no_key_anywhere(&h);
    h.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn analyzer_mode_never_reaches_the_broker_and_publishes_analyze_events() {
    let h = H::new().await;
    h.analyze(true);
    let before = h
        .mock
        .calls()
        .iter()
        .filter(|c| format!("{:?}", c).starts_with("PlaceOrder"))
        .count();

    let (s, v, t) = topics_of(&h, "/api/v1/placeorder", order_body(), 1).await;
    assert_eq!(
        (s, t.as_slice()),
        (200, ["order.placed"].as_slice()),
        "{}",
        v
    );
    assert_eq!(v["mode"], "analyze");
    {
        let ev = h.recorder.events.lock();
        assert_eq!(ev[0].meta().unwrap().mode, Mode::Analyze);
    }
    let id = v["orderid"].as_str().unwrap().to_string();

    let (s, _, t) = topics_of(
        &h,
        "/api/v1/cancelorder",
        json!({"strategy": "t", "orderid": id}),
        1,
    )
    .await;
    assert_eq!((s, t.as_slice()), (400, ["order.cancel_failed"].as_slice()));

    let mut smart = order_body();
    smart["position_size"] = json!(1);
    smart["quantity"] = json!(1);
    let (s, v, t) = topics_of(&h, "/api/v1/placesmartorder", smart, 1).await;
    assert_eq!(
        (s, t.as_slice()),
        (200, ["order.no_action"].as_slice()),
        "{}",
        v
    );

    // Schema failure in analyzer mode: analyze body and analyzer.error.
    let (s, v, t) = topics_of(&h, "/api/v1/modifyorder", json!({"strategy": "t"}), 1).await;
    assert_eq!((s, t.as_slice()), (400, ["analyzer.error"].as_slice()));
    assert_eq!(v["mode"], "analyze");
    assert!(v["message"]
        .as_str()
        .unwrap()
        .starts_with("{'exchange': ['Missing data for required field.']"));

    let (s, _, t) = topics_of(&h, "/api/v1/cancelallorder", json!({"strategy": "t"}), 1).await;
    assert_eq!(
        (s, t.as_slice()),
        (200, ["orders.all_cancelled"].as_slice())
    );
    let (s, v, t) = topics_of(&h, "/api/v1/closeposition", json!({"strategy": "t"}), 1).await;
    assert_eq!((s, t.as_slice()), (200, ["position.closed"].as_slice()));
    assert_eq!(v["mode"], "analyze");

    let after = h
        .mock
        .calls()
        .iter()
        .filter(|c| format!("{:?}", c).starts_with("PlaceOrder"))
        .count();
    assert_eq!(before, after, "an analyzer-mode order reached the broker");
    no_key_anywhere(&h);
    h.shutdown().await;
}

/// An options order sent in parts says of each part that was placed the mode
/// it was sent in, in Live too, and a refused part says none (web
/// openalgo#2972). `splitorder` has no such field.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn each_part_of_an_options_order_says_the_mode_it_was_sent_in() {
    let option = json!({"strategy": "t", "underlying": "NIFTY", "exchange": "NSE_INDEX",
        "expiry_date": "06OCT26", "offset": "ATM", "option_type": "CE", "action": "BUY",
        "quantity": 195, "splitsize": 65, "product": "NRML"});
    let multi = json!({"strategy": "t", "underlying": "NIFTY", "exchange": "NSE_INDEX",
        "expiry_date": "06OCT26", "legs": [{"offset": "ATM", "option_type": "CE",
        "action": "BUY", "quantity": 195, "splitsize": 65, "product": "NRML"}]});
    let mut split = order_body();
    split["quantity"] = json!(3);
    split["splitsize"] = json!(1);
    let modes = |rows: &Value| -> Vec<Option<String>> {
        let rows = rows.as_array().unwrap().iter();
        rows.map(|r| r.get("mode").map(|mode| mode.as_str().unwrap().to_string()))
            .collect()
    };
    for (analyze, mode) in [(false, "live"), (true, "analyze")] {
        let h = H::new().await;
        h.analyze(analyze);
        let said = Some(mode.to_string());
        let (s, v) = call(&h, "/api/v1/optionsorder", option.clone()).await;
        assert_eq!(s, 200, "{v}");
        assert_eq!(modes(&v["results"]), vec![said.clone(); 3], "{v}");
        assert_eq!(v.get("mode").is_some(), analyze, "{v}");
        let (s, v) = call(&h, "/api/v1/optionsmultiorder", multi.clone()).await;
        assert_eq!(s, 200, "{v}");
        let leg = &v["results"][0];
        assert_eq!(modes(&leg["split_results"]), vec![said.clone(); 3], "{v}");
        assert_eq!(leg["mode"], mode, "{v}");
        let (s, v) = call(&h, "/api/v1/splitorder", split.clone()).await;
        assert_eq!((s, modes(&v["results"])), (200, vec![None; 3]), "{v}");

        if !analyze {
            let answers = [Ok("1".to_string()), Err("RMS: margin exceeds".to_string())];
            h.mock.order_ids.lock().extend(answers);
            let (_, v) = call(&h, "/api/v1/optionsorder", option.clone()).await;
            assert_eq!(modes(&v["results"]), [said.clone(), None, said], "{v}");
        }
        h.shutdown().await;
    }
}

/// The analyzer log rows of `api_type` (request, response), oldest first.
fn analyzer_log(h: &H, api_type: &str) -> Vec<(Value, Value)> {
    let conn = h.ctx.logs.conn().unwrap();
    let mut stmt = conn
        .prepare(
            "SELECT request_data, response_data FROM analyzer_logs
             WHERE api_type = ?1 ORDER BY id",
        )
        .unwrap();
    let mut out = Vec::new();
    for r in stmt
        .query_map([api_type], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })
        .unwrap()
    {
        let (q, a) = r.unwrap();
        out.push((
            serde_json::from_str(&q).unwrap(),
            serde_json::from_str(&a).unwrap(),
        ));
    }
    out
}

/// [`analyzer_log`] once the log subscriber has written `n` rows (or 2 s).
async fn analyzer_rows(h: &H, api_type: &str, n: usize) -> Vec<(Value, Value)> {
    for _ in 0..200 {
        let rows = analyzer_log(h, api_type);
        if rows.len() >= n {
            return rows;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    analyzer_log(h, api_type)
}

/// Web `openposition_service`: in analyzer mode every answer, a flat
/// position included, is written to the analyzer log and pushed to the
/// Analyzer page (TOOLS-16: the golden replay found the seven of session 2
/// missing). Order status is not logged in analyzer mode, as on the web.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn analyzer_mode_open_position_is_logged_like_the_web() {
    let h = H::new().await;
    h.analyze(true);
    let (s, v) = call(&h, "/api/v1/placeorder", order_body()).await;
    assert_eq!(s, 200, "{}", v);
    let id = v["orderid"].as_str().unwrap().to_string();
    let (s, _) = call(
        &h,
        "/api/v1/orderstatus",
        json!({"strategy": "t", "orderid": id}),
    )
    .await;
    assert_eq!(s, 200);

    let ask = |symbol: &str| json!({"strategy": "t", "exchange": "NSE", "symbol": symbol, "product": "MIS"});
    let (s, v, t) = topics_of(&h, "/api/v1/openposition", ask("SBIN"), 1).await;
    assert_eq!(
        (s, t.as_slice()),
        (200, ["analyzer.request"].as_slice()),
        "{}",
        v
    );
    assert_eq!(
        v,
        json!({"quantity": 1, "status": "success", "mode": "analyze"})
    );
    let (s, flat) = call(&h, "/api/v1/openposition", ask("INFY")).await;
    assert_eq!((s, flat["quantity"].clone()), (200, json!(0)));

    let rows = analyzer_rows(&h, "openposition", 2).await;
    assert_eq!(rows.len(), 2, "one entry per openposition answer");
    let (req, resp) = &rows[0];
    assert_eq!(*resp, v);
    assert_eq!(req["api_type"], "openposition");
    assert_eq!(req["symbol"], "SBIN");
    assert!(req.get("apikey").is_none());
    assert!(!req.to_string().contains(&h.key));
    assert_eq!(rows[1].1, flat);
    assert!(
        analyzer_log(&h, "orderstatus").is_empty(),
        "the web does not log analyzer-mode order status"
    );
    no_key_anywhere(&h);
    h.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn analyzer_toggle_starts_and_stops_the_sandbox_engine() {
    let h = H::new().await;
    h.analyze(false);
    assert!(!h.ctx.sandbox.is_engine_running().await);
    let (s, v) = call(&h, "/api/v1/analyzer/toggle", json!({"mode": true})).await;
    assert_eq!(s, 200);
    assert_eq!(v["data"]["message"], "Analyzer mode switched to analyze");
    assert!(h.ctx.sandbox.is_engine_running().await);
    let (s, v) = call(&h, "/api/v1/analyzer/toggle", json!({"mode": "false"})).await;
    assert_eq!(s, 200);
    assert_eq!(v["data"]["mode"], "live");
    assert!(!h.ctx.sandbox.is_engine_running().await);
    let (s, v) = call(&h, "/api/v1/analyzer/toggle", json!({"mode": "maybe"})).await;
    assert_eq!(
        (s, v["message"].as_str().unwrap()),
        (400, "{'mode': ['Not a valid boolean.']}")
    );
    h.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn force_live_skips_the_analyzer_toggle() {
    use openalgo_desktop_lib::services::{order_service, Route};
    let h = H::new().await;
    h.analyze(true);
    let req = h.with_key(order_body());
    let r = order_service::place_order(&h.ctx, &req, Route::LIVE).await;
    assert_eq!(r.body, json!({"status": "success", "orderid": "MOCK-1"}));
    let r = order_service::place_order(&h.ctx, &req, Route::API).await;
    assert_eq!(r.body["mode"], "analyze");
    h.shutdown().await;
}

#[tokio::test]
async fn holdings_statistics_use_the_brokers_own_totals() {
    use openalgo_desktop_lib::brokers::types::{Holding, PortfolioStats};
    let h = H::new().await;
    let row = Holding {
        symbol: "SBIN".into(),
        exchange: "NSE".into(),
        product: "CNC".into(),
        isin: None,
        quantity: 10,
        t1_quantity: 0,
        average_price: 800.0,
        ltp: 810.0,
        close_price: 805.0,
        pnl: 100.0,
        pnl_percentage: 1.25,
        current_value: 8100.0,
    };
    *h.mock.holdings.lock() = Some(Ok(vec![row]));
    // Without broker totals the statistics are computed from the rows.
    let (_, v) = h.post("/api/v1/holdings", h.with_key(json!({}))).await;
    assert_eq!(v["data"]["statistics"]["totalholdingvalue"], json!(8100.0));
    assert_eq!(v["data"]["statistics"]["totalinvvalue"], json!(8000.0));
    // A broker that reports its own totals (Angel) is shown as reported.
    *h.mock.holdings_totals.lock() = Some(PortfolioStats {
        totalholdingvalue: 8123.45,
        totalinvvalue: 8000.0,
        totalprofitandloss: 123.45,
        totalpnlpercentage: 1.54,
    });
    let (_, v) = h.post("/api/v1/holdings", h.with_key(json!({}))).await;
    assert_eq!(v["status"], "success");
    assert_eq!(v["data"]["statistics"]["totalholdingvalue"], json!(8123.45));
    assert_eq!(v["data"]["statistics"]["totalprofitandloss"], json!(123.45));
    assert_eq!(v["data"]["statistics"]["totalpnlpercentage"], json!(1.54));
    assert_eq!(v["data"]["holdings"][0]["symbol"], "SBIN");
    h.shutdown().await;
}

/// LOG-09: analyzer mode that cannot be read refuses every order path, with a
/// sentence for the trader, instead of reading "off" and sending to the live
/// broker. The settings row here cannot be read from the moment the app
/// opens, so the mode is never known.
#[tokio::test]
async fn an_unreadable_analyzer_mode_refuses_orders_and_sends_nothing_live() {
    let h = H::new_with(|dir| {
        let db = openalgo_desktop_lib::db::sqlite::SqliteDb::new(&dir.join("openalgo.db")).unwrap();
        db.set_analyze_mode(true).unwrap();
        db.conn()
            .unwrap()
            .execute_batch("UPDATE settings SET sound_enabled = 'unreadable' WHERE id = 1")
            .unwrap();
    })
    .await;
    let mut smart = order_body();
    smart["position_size"] = json!(1);
    for (path, body) in [
        ("/api/v1/placeorder", order_body()),
        ("/api/v1/placesmartorder", smart),
        ("/api/v1/closeposition", json!({"strategy": "t"})),
        ("/api/v1/cancelallorder", json!({"strategy": "t"})),
        ("/api/v1/positionbook", json!({})),
    ] {
        let (s, v) = call(&h, path, body).await;
        assert_eq!(s, 500, "{}: {}", path, v);
        assert_eq!(v["status"], "error");
        assert_eq!(
            v["message"],
            openalgo_desktop_lib::services::core::ANALYZE_MODE_UNREADABLE,
            "{}",
            path
        );
    }
    assert!(h.mock.calls().is_empty(), "{:?}", h.mock.calls());
}

/// LOG-08 P2-9 and P2-10: the /api/v1 wire for a placement is the web's.
/// A broker refusal answers 400 with the broker's text and publishes
/// order.failed; an answer lost after the order was sent answers the web's
/// 502 "may have been placed" (web openalgo#2305) and publishes
/// order.unconfirmed, never order.failed (the order may exist).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_placement_wire_is_the_webs_and_a_lost_answer_is_unconfirmed_not_failed() {
    use openalgo_desktop_lib::brokers::mock::AfterSend;
    let h = H::new().await;
    h.analyze(false);
    h.mock
        .order_ids
        .lock()
        .push_back(Err("RMS: margin exceeds".into()));
    let (s, v, t) = topics_of(&h, "/api/v1/placeorder", order_body(), 1).await;
    assert_eq!(s, 400);
    assert_eq!(
        v,
        json!({"status": "error", "message": "RMS: margin exceeds"})
    );
    assert_eq!(t, vec!["order.failed"]);

    h.mock
        .after_send
        .lock()
        .push_back((AfterSend::Dropped, "open"));
    let (s, v, t) = topics_of(&h, "/api/v1/placeorder", order_body(), 1).await;
    assert_eq!(s, 502);
    assert_eq!(
        v,
        json!({"status": "error", "message": openalgo_desktop_lib::brokers::common::outcome::UNANSWERED_ORDER_MESSAGE})
    );
    assert_eq!(t, vec!["order.unconfirmed"], "never order.failed");
    match h.recorder.events.lock()[0].as_ref() {
        Event::OrderUnconfirmed {
            symbol, message, ..
        } => {
            assert_eq!(symbol, "SBIN");
            assert!(message.contains("check the order book"), "{}", message);
        }
        other => panic!("{:?}", other.topic()),
    }
    h.shutdown().await;
}

fn sbin_position(qty: i32) -> Position {
    Position {
        symbol: "SBIN".into(),
        exchange: "NSE".into(),
        product: "MIS".into(),
        quantity: qty,
        average_price_basis: None,
        overnight_quantity: 0,
        average_price: 800.0,
        ltp: 801.0,
        pnl: 0.0,
        realized_pnl: 0.0,
        unrealized_pnl: 0.0,
        buy_quantity: qty.max(0),
        buy_value: 0.0,
        sell_quantity: (-qty).max(0),
        sell_value: 0.0,
    }
}

fn place_calls(h: &H) -> usize {
    h.mock
        .calls()
        .iter()
        .filter(|c| {
            matches!(
                c,
                openalgo_desktop_lib::brokers::mock::MockCall::PlaceOrder(_)
            )
        })
        .count()
}

/// LOG-08 P1-5: a split stops at the first chunk whose answer was lost: an
/// earlier chunk may be at the broker, so the rest are not sent (the web
/// keeps sending). Every chunk still has its row, and the reply carries the
/// unknown outcome for in-process callers.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_split_stops_after_a_chunk_with_no_definite_answer() {
    use openalgo_desktop_lib::brokers::mock::AfterSend;
    use openalgo_desktop_lib::services::{batch_order_service, Route};
    let h = H::new().await;
    h.analyze(false);
    h.mock
        .after_send
        .lock()
        .push_back((AfterSend::Dropped, "open"));
    let mut req = order_body();
    req["quantity"] = json!(3);
    req["splitsize"] = json!(1);
    let r = batch_order_service::split_order(&h.ctx, &req, Route::API).await;
    assert_eq!(place_calls(&h), 1, "nothing after the lost chunk");
    let rows = r.body["results"].as_array().unwrap();
    assert_eq!(rows.len(), 3, "{}", r.body);
    assert_eq!(rows[0]["status"], "error");
    assert_eq!(rows[1]["message"], batch_order_service::SPLIT_HELD);
    assert_eq!(rows[2]["message"], batch_order_service::SPLIT_HELD);
    assert!(r.placement.as_ref().is_some_and(|p| p.is_uncertain()));
    h.shutdown().await;
}

/// LOG-08 P1-5: a basket leg and a close-all exit whose answers were lost
/// are carried as unknown beside the web's reply, never as plain refusals.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn basket_and_close_all_carry_a_lost_answer_as_unknown() {
    use openalgo_desktop_lib::brokers::mock::AfterSend;
    use openalgo_desktop_lib::services::{batch_order_service, order_service, Route};
    let h = H::new().await;
    h.analyze(false);
    h.mock
        .after_send
        .lock()
        .push_back((AfterSend::Dropped, "open"));
    let basket = json!({"strategy": "t", "orders": [order_body()]});
    let r = batch_order_service::basket_order(&h.ctx, &basket, Route::API).await;
    assert_eq!(r.body["status"], "success", "the web's shape: {}", r.body);
    assert_eq!(r.body["results"][0]["status"], "error");
    assert!(r.placement.as_ref().is_some_and(|p| p.is_uncertain()));

    *h.mock.positions.lock() = Some(Ok(vec![sbin_position(5)]));
    h.mock
        .after_send
        .lock()
        .push_back((AfterSend::Dropped, "open"));
    let r = order_service::close_position(&h.ctx, &json!({"strategy": "t"}), Route::API).await;
    assert_eq!(r.status, 500, "{}", r.body);
    assert!(
        r.body["message"]
            .as_str()
            .unwrap_or_default()
            .contains("check the order book"),
        "{}",
        r.body
    );
    assert!(r.placement.as_ref().is_some_and(|p| p.is_uncertain()));
    h.shutdown().await;
}

/// LOG-08 P2-11: a placement with no definite answer has the broker's order
/// book read for it at once, not at the reconciler's next 5-second tick; a
/// refusal does not ask for a read.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_lost_answer_has_the_order_book_read_at_once() {
    use openalgo_desktop_lib::brokers::mock::AfterSend;
    use std::sync::atomic::Ordering;
    let h = H::new().await;
    h.analyze(false);
    let requested = || h.ctx.reconciler.stats.requested.load(Ordering::SeqCst);
    let before = requested();
    h.mock
        .order_ids
        .lock()
        .push_back(Err("RMS: margin exceeds".into()));
    let (s, _) = call(&h, "/api/v1/placeorder", order_body()).await;
    assert_eq!(s, 400);
    assert_eq!(requested(), before, "a refusal needs no read");
    h.mock
        .after_send
        .lock()
        .push_back((AfterSend::Dropped, "open"));
    let (s, _) = call(&h, "/api/v1/placeorder", order_body()).await;
    assert_eq!(s, 502, "may have been placed (web openalgo#2305)");
    assert_eq!(requested(), before + 1, "a pass is asked for at once");
    h.shutdown().await;
}
