//! An order the app sent to an XTS member whose answer was lost, with the
//! app's own senders and the real XTS adapter, at a member that shows the tag
//! of an order and at one that does not (`families::xts::lost_orders`). Such
//! an order is found by the tag it was sent with, so each sender has to keep
//! it.

use super::approvals::{held_row, setup_with};
use super::*;
use crate::lost_answer::serve_or_drop;
use openalgo_desktop_lib::brokers::common::symbols::SymbolResolver;
use openalgo_desktop_lib::brokers::compositedge;
use openalgo_desktop_lib::brokers::families::xts::XtsBroker;
use openalgo_desktop_lib::scalping::monitor::ChildState;
use openalgo_desktop_lib::scalping::unconfirmed;
use std::collections::VecDeque;

/// A fake member. Every order it is sent fills at once and stays in its book.
struct Member {
    shows_tags: bool,
    /// Whether the answer to each of the next orders is lost.
    loses: Mutex<VecDeque<bool>>,
    book: Mutex<Vec<Value>>,
    /// The net position in `OPTION`.
    net: Mutex<i64>,
}

const OPTION: &str = "NIFTY06OCT2622000CE";

impl Member {
    /// Takes the order with this body; answers its number.
    fn take(&self, body: &str) -> usize {
        let sent: Value = serde_json::from_str(body).unwrap();
        let tag = if self.shows_tags {
            sent["orderUniqueIdentifier"].clone()
        } else {
            json!("")
        };
        if sent["exchangeSegment"] == "NSEFO" {
            let quantity = sent["orderQuantity"].as_i64().unwrap();
            let sells = sent["orderSide"] == "SELL";
            *self.net.lock() += if sells { -quantity } else { quantity };
        }
        let ist = chrono::Utc::now().with_timezone(&chrono_tz::Asia::Kolkata);
        let now = ist.format("%d-%m-%Y %H:%M:%S").to_string();
        let mut book = self.book.lock();
        let id = book.len() + 1;
        book.push(json!({
            "AppOrderID": id, "GeneratedBy": "TWSAPI", "OrderStatus": "Filled",
            "ExchangeSegment": sent["exchangeSegment"],
            "ExchangeInstrumentID": sent["exchangeInstrumentID"],
            "OrderSide": sent["orderSide"], "OrderType": sent["orderType"],
            "ProductType": sent["productType"], "OrderQuantity": sent["orderQuantity"],
            "CumulativeQuantity": sent["orderQuantity"], "OrderAverageTradedPrice": 100.0,
            "OrderUniqueIdentifier": tag,
            "OrderGeneratedDateTime": now, "LastUpdateDateTime": now,
        }));
        id
    }

    fn answer(&self, line: &str, body: &str) -> Option<(u16, String)> {
        let success = |result: Value| {
            let answer = json!({"type": "success", "result": result});
            Some((200, answer.to_string()))
        };
        if line.starts_with("POST /interactive/orders") {
            let id = self.take(body);
            let lost = self.loses.lock().pop_front().unwrap_or(false);
            return if lost {
                None
            } else {
                success(json!({"AppOrderID": id}))
            };
        }
        if line.starts_with("GET /interactive/orders ") {
            return success(json!(*self.book.lock()));
        }
        if line.starts_with("GET /interactive/portfolio/positions") {
            let row = json!({"TradingSymbol": OPTION, "ExchangeSegment": "NSEFO",
                "ProductType": "NRML", "Quantity": self.net.lock().to_string()});
            return success(json!({"positionList": [row]}));
        }
        Some((404, json!({"type": "error"}).to_string()))
    }

    /// The quantities it was sent, in order.
    fn quantities(&self) -> Vec<i64> {
        let book = self.book.lock();
        let quantity = |r: &Value| r["OrderQuantity"].as_i64().unwrap();
        book.iter().map(quantity).collect()
    }
}

/// The app signed in at a member, whose reconciler runs when the test asks.
async fn app_at(shows_tags: bool, semi_auto: bool) -> (T, Arc<Member>) {
    let member = Arc::new(Member {
        shows_tags,
        loses: Mutex::default(),
        book: Mutex::default(),
        net: Mutex::default(),
    });
    let fake = member.clone();
    let base = serve_or_drop(move |line, body| fake.answer(line, body)).await;
    let symbols = SymbolResolver::new();
    let adapter = XtsBroker::with_base_url(&compositedge::CONFIG, symbols.clone(), base)
        .with_recovery_window(Duration::ZERO)
        .with_running_since(chrono::Utc::now() - chrono::Duration::hours(1));
    let t = setup_with(symbols, Arc::new(adapter), semi_auto);
    t.h.ctx.reconciler.stop();
    (t, member)
}

impl T {
    /// The reconciler reads the order book once the lost order had the time
    /// to appear in it.
    async fn read_the_book(&self) {
        tokio::time::sleep(Duration::from_millis(1100)).await;
        self.h.ctx.reconciler.pass().await;
    }

    /// Exit a position of 60 lots from the scalping page: above the freeze
    /// quantity, so they go out in chunks. The answer to the second chunk is
    /// lost.
    async fn lose_an_exit_chunk(&self, member: &Member) {
        *member.net.lock() = 65 * 60;
        *member.loses.lock() = [false, true].into();
        let before = member.quantities().len();
        let (s, v) = self.exit_60_lots().await;
        assert_eq!(s, StatusCode::INTERNAL_SERVER_ERROR, "{v}");
        let said = v["message"].as_str().unwrap();
        assert!(said.starts_with(unconfirmed::NOT_CONFIRMED), "{said}");
        let sent = member.quantities()[before..].to_vec();
        assert_eq!(sent.len(), 2, "nothing after the lost chunk: {sent:?}");
        assert_eq!(self.waiting(), [sent[1]]);
    }

    async fn exit_60_lots(&self) -> (StatusCode, Value) {
        let exit = json!({"symbol": OPTION, "exchange": "NFO", "action": "SELL",
                          "product": "NRML", "quantity": 65 * 60});
        self.call(Method::POST, "/scalping/api/close_leg", Some(exit))
            .await
    }

    /// The quantities of the exit orders without a definite answer.
    fn waiting(&self) -> Vec<i64> {
        let monitor = &self.h.ctx.scalping.monitor;
        let record = monitor.exit_attempt("live", OPTION, "NFO", "NRML");
        let orders = record.map(|r| r.children).unwrap_or_default();
        let lost = orders
            .into_iter()
            .filter(|c| c.state == ChildState::Unconfirmed);
        lost.map(|c| c.qty).collect()
    }
}

/// The scalping page's exit of more than the freeze quantity goes out in
/// chunks, and the answer to one is lost. The chunk is found, and the page
/// can exit again.
#[tokio::test]
async fn a_lost_chunk_of_a_split_exit_is_found() {
    for shows_tags in [false, true] {
        let (t, member) = app_at(shows_tags, false).await;
        t.lose_an_exit_chunk(&member).await;
        assert_eq!(t.exit_60_lots().await.0, StatusCode::CONFLICT);
        assert_eq!(member.quantities().len(), 2, "nothing more was sent");
        t.read_the_book().await;
        assert!(t.waiting().is_empty());
        let (s, v) = t.exit_60_lots().await;
        assert_eq!(s, StatusCode::OK, "{v}");
        assert_eq!(member.quantities().iter().sum::<i64>(), 65 * 60);
    }
}

/// The same exit again within the minute, and its second chunk is lost too.
/// Without a tag to tell them apart the two chunks look the same, but the
/// first one is already known.
#[tokio::test]
async fn a_second_lost_chunk_within_the_minute_is_found_too() {
    let (t, member) = app_at(false, false).await;
    for _ in 0..2 {
        t.lose_an_exit_chunk(&member).await;
        t.read_the_book().await;
        assert!(t.waiting().is_empty());
    }
    assert_eq!(member.quantities().len(), 4);
}

/// An OpenScript order approved in the Action Center, whose answer was lost,
/// is found, and its fill is counted for the run.
#[tokio::test]
async fn a_lost_approved_order_is_found() {
    for shows_tags in [false, true] {
        let (t, member) = app_at(shows_tags, true).await;
        let id = t.deploy("SBIN").await;
        t.start(&id).await;
        t.buy(&id, 1, 3).await;
        let (row, _, _, pending) = held_row(&t);
        *member.loses.lock() = [true].into();
        let approve = format!("/action-center/approve/{}", pending.unwrap());
        t.call(Method::POST, &approve, Some(json!({}))).await;
        let runner = t.h.ctx.trading.runner.clone();
        runner.pump_once(&id).await;
        assert_eq!(t.row_status(row).0, "unconfirmed");
        t.read_the_book().await;
        runner.pump_once(&id).await;
        let filled = ("filled".to_string(), Some("1".to_string()), 3);
        assert_eq!(t.row_status(row), filled);
        assert_eq!(member.quantities(), [3], "never sent twice");
    }
}
