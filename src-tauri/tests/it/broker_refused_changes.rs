//! HDFC Sky, HDFC Securities, 5paisa and Nuvama show a cancel or a change
//! that they refused as the order's own status, and it reads as rejected,
//! as on the web (scalping review A:X5). The order itself works on: the
//! books keep the web's word, and the order reconciler and the check behind
//! "Not placed" follow the order as working. Read as dead, a stop-loss exit
//! was sent a second time while the first one still worked.

use crate::broker_support::{app, fake, symbols, Fake};
use openalgo_desktop_lib::brokers::types::*;
use openalgo_desktop_lib::brokers::Broker;
use openalgo_desktop_lib::services::account_service;
use openalgo_desktop_lib::strategy::dispatch::{AppGateway, BookOrder, OrderGateway, RunMode};
use std::sync::Arc;

/// One broker's order book: its body with `{status}` and `{filled}`.
struct Case<'a> {
    broker: &'a dyn Broker,
    auth: AuthToken,
    fake: &'a Fake,
    body: &'static str,
}

impl Case<'_> {
    /// The status the API shows, and what the reconciler reads.
    async fn read(&self, status: &str, filled: &str) -> (String, BookOrder) {
        let body = self
            .body
            .replace("{status}", status)
            .replace("{filled}", filled);
        self.fake.reply(200, &body);
        let shown = self.broker.get_order_book(&self.auth).await.unwrap();
        let mut rows = self.broker.get_order_book_tagged(&self.auth).await.unwrap();
        assert_eq!((shown.len(), rows.len()), (1, 1), "{status}");
        assert_eq!(rows[0].order, shown[0], "{status}: the same row in both");
        let row = BookOrder::from_tagged(rows.remove(0), &[]).unwrap();
        assert_eq!((row.order_id.as_str(), row.quantity), ("9001", 65));
        (shown[0].status.clone(), row)
    }

    async fn check(&self, refused_changes: &[&str], rejected: &[&str]) {
        for status in refused_changes {
            let (shown, row) = self.read(status, "0").await;
            assert_eq!(shown, "rejected", "{status}: the API's word stays");
            assert_eq!(row.status, "open", "{status}: it works on");
            assert_eq!(row.row["order_status"], "open", "{status}");
            // It has filled since, whatever the last refusal left there.
            let (_, row) = self.read(status, "65").await;
            assert_eq!(row.status, "complete", "{status}: filled");
            let (_, row) = self.read(status, "30").await;
            assert_eq!(
                (row.status.as_str(), row.filled_quantity),
                ("open", 30),
                "{status}: partly filled"
            );
        }
        for status in rejected {
            let (shown, row) = self.read(status, "0").await;
            assert_eq!(shown, "rejected", "{status}");
            assert_eq!(row.status, "rejected", "{status}: the order's own end");
        }
    }
}

#[tokio::test]
async fn hdfcsky() {
    use openalgo_desktop_lib::brokers::hdfcsky::HdfcSkyBroker;
    let f = fake().await;
    // The order is in one of its two halves.
    f.route(
        "type=completed",
        200,
        r#"{"status":"success","data":{"orders":[]}}"#,
    );
    let c = Case {
        broker: &HdfcSkyBroker::with_base_url(
            symbols(),
            &f.base,
            format!("{}/master.zip", f.base),
            "ws://127.0.0.1:1",
        ),
        auth: AuthToken::new("APPKEY:eyJhbGciOiJIUzI1NiJ9.e30.signature"),
        fake: &f,
        body: r#"{"status":"success","data":{"orders":[{"oms_order_id":"9001","order_status":"{status}","exchange":"NSE","trading_symbol":"SBIN-EQ","order_side":"SELL","order_type":"MARKET","product":"MIS","quantity":65,"filled_quantity":{filled}}]}}"#,
    };
    c.check(
        &["MODIFY_REJECTED", "CANCEL_REJECTED"],
        &["REJECTED", "BRACKET_ORDER_REJECTED"],
    )
    .await;
}

#[tokio::test]
async fn hdfcsecurities() {
    use openalgo_desktop_lib::brokers::hdfcsecurities::HdfcSecuritiesBroker;
    let f = fake().await;
    let c = Case {
        broker: &HdfcSecuritiesBroker::with_base_url(
            symbols(),
            &f.base,
            format!("{}/master", f.base),
            "ws://127.0.0.1:1",
        ),
        auth: AuthToken::new("APIKEY1:acc-tok"),
        fake: &f,
        body: r#"{"status":"success","data":[{"order_id":"9001","status":"{status}","exchange":"NSE","security_id":"SBIN-EQ","transaction_type":"SELL","order_type":"MARKET","product":"MIS","quantity":65,"filled_quantity":{filled}}]}"#,
    };
    c.check(
        &["CANCEL REJECTED", "Modify_Rejected", "MODIFY-REJECTED"],
        &["REJECTED", "Rejected"],
    )
    .await;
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
        broker: &FivepaisaBroker::with_urls(symbols(), &f.base, format!("{}/master.csv", f.base)),
        auth: AuthToken::new(session.encode()),
        fake: &f,
        body: r#"{"head":{"status":"0","statusDescription":"Success"},"body":{"Status":0,"Message":"Success","OrderBookDetail":[{"BrokerOrderId":9001,"OrderStatus":"{status}","Exch":"N","ExchType":"C","ScripCode":3045,"ScripName":"SBIN-EQ","BuySell":"S","DelvIntra":"I","AtMarket":"Y","Qty":65,"TradedQty":{filled}}]}}"#,
    };
    c.check(
        &[
            "Modification Rejected By Exch",
            "Cancel Rejected",
            "Modify Rejected",
        ],
        &["Rejected By 5P", "Rejected by Exch"],
    )
    .await;
}

#[tokio::test]
async fn nuvama() {
    use openalgo_desktop_lib::brokers::nuvama::{NuvamaBroker, NuvamaUrls};
    let f = fake().await;
    let c = Case {
        broker: &NuvamaBroker::with_base_url(symbols(), NuvamaUrls::rebased(&f.base, 1)),
        auth: AuthToken::new("AUTH:::SOURCE:::APPID:::ACC01:::EQ:::KEY01"),
        fake: &f,
        body: r#"{"data":{"ord":[{"ordID":"9001","sts":"{status}","exc":"NSE","sym":"3045","trdSym":"SBIN-EQ","trsTyp":"SELL","ordTyp":"MARKET","prdCode":"MIS","ntQty":"65","fldQty":"{filled}"}]}}"#,
    };
    c.check(
        &[
            "cancel rejected",
            "modify rejected",
            "Cancellation Rejected",
        ],
        &["rejected", "Rejected By RMS"],
    )
    .await;
}

/// A strategy and an OpenScript run follow one order through the gateway
/// (`order_status`): refused changes leave it working there too, while
/// `/api/v1/orderstatus` keeps the web's word.
#[tokio::test]
async fn a_run_reads_its_order_as_working() {
    use openalgo_desktop_lib::brokers::hdfcsky::HdfcSkyBroker;
    let f = fake().await;
    f.route(
        "type=completed",
        200,
        r#"{"status":"success","data":{"orders":[]}}"#,
    );
    f.route(
        "trades",
        200,
        r#"{"status":"success","data":[{"oms_order_id":"9001","trade_number":"1","trading_symbol":"SBIN-EQ","exchange":"NSE","order_side":"SELL","product":"MIS","filled_quantity":65,"trade_price":801.5}]}"#,
    );
    let symbols = symbols();
    let b = HdfcSkyBroker::with_base_url(
        symbols.clone(),
        &f.base,
        format!("{}/master.zip", f.base),
        "ws://127.0.0.1:1",
    );
    let app = app(
        symbols,
        Arc::new(b),
        "APPKEY:eyJhbGciOiJIUzI1NiJ9.e30.signature",
    );
    let gateway = AppGateway::new(Arc::downgrade(&app.ctx));
    for (status, filled, followed) in [
        ("CANCEL_REJECTED", 0, "open"),
        ("MODIFY_REJECTED", 30, "open"),
        ("CANCEL_REJECTED", 65, "complete"),
        ("REJECTED", 0, "rejected"),
        ("OPEN", 0, "open"),
    ] {
        let book = serde_json::json!({"status": "success", "data": {"orders": [{
            "oms_order_id": "9001", "order_status": status, "exchange": "NSE",
            "trading_symbol": "SBIN-EQ", "order_side": "SELL", "order_type": "MARKET",
            "product": "MIS", "quantity": 65, "filled_quantity": filled}]}});
        f.reply(200, &book.to_string());
        let read = gateway.order_status(RunMode::Live, "9001").await;
        assert!(read.ok, "{status}: {read:?}");
        let row = &read.order;
        assert_eq!(row["orderid"], "9001", "{status}: {row}");
        assert_eq!(row["order_status"], followed, "{status}: {row}");
        assert_eq!(row["filled_quantity"], filled, "{status}: {row}");
        if followed == "complete" {
            assert_eq!(row["average_price"], 801.5, "{status}: from the trade book");
        }
        let api = account_service::order_status(
            &app.ctx,
            &serde_json::json!({"strategy": "t", "orderid": "9001"}),
        )
        .await;
        let shown = if status == "OPEN" { "open" } else { "rejected" };
        assert_eq!(api.body["data"]["order_status"], shown, "{status}: the API");
    }
    let unknown = gateway.order_status(RunMode::Live, "9002").await;
    assert_eq!(unknown.error.as_deref(), Some("Order 9002 not found"));
    app.ctx.shutdown().await;
}
