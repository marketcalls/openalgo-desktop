//! An XTS order whose answer was lost is looked up in the order book by the
//! tag it was sent with (`orderUniqueIdentifier`, echoed as
//! `OrderUniqueIdentifier`; at most 20 characters in Symphony's documents)
//! for a short window and never sent again (marketcalls/openalgo-desktop#250).
//! The web sends one constant with every order and looks for none. Found, the
//! order is placed with its number; not found, it stays uncertain with its
//! tag for the order reconciler.

use crate::broker_support::symbols;
use crate::lost_answer::serve_or_drop;
use openalgo_desktop_lib::brokers::common::outcome::{classify, placing, PlaceOutcome};
use openalgo_desktop_lib::brokers::compositedge;
use openalgo_desktop_lib::brokers::families::xts::XtsBroker;
use openalgo_desktop_lib::brokers::types::*;
use openalgo_desktop_lib::brokers::Broker;
use parking_lot::Mutex;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Default)]
struct Xts {
    /// The body of every order sent, in order.
    posts: Mutex<Vec<Value>>,
    /// The order book shows the orders it took.
    shows: AtomicBool,
    /// When the order book was read.
    reads: Mutex<Vec<Instant>>,
}

impl Xts {
    fn tags(&self) -> Vec<String> {
        let posts = self.posts.lock();
        let tag = |b: &Value| b["orderUniqueIdentifier"].as_str().unwrap().to_string();
        posts.iter().map(tag).collect()
    }
}

/// A book row as XTS sends it.
fn row(id: u64, tag: &str) -> Value {
    json!({
        "AppOrderID": id, "ExchangeSegment": "NSECM", "ExchangeInstrumentID": 3045,
        "OrderSide": "SELL", "OrderType": "Market", "ProductType": "MIS",
        "OrderStatus": "New", "OrderQuantity": 10, "CumulativeQuantity": 0,
        "OrderGeneratedDateTime": "23-12-2026 10:00:00", "TradingSymbol": "SBIN-EQ",
        "OrderUniqueIdentifier": tag
    })
}

/// One order of the web's, one of another program's, then what this app sent.
fn answer(xts: &Xts, line: &str, body: &str) -> Option<(u16, String)> {
    if line.starts_with("POST /interactive/orders") {
        xts.posts.lock().push(serde_json::from_str(body).unwrap());
        return None;
    }
    if line.starts_with("GET /interactive/orders") {
        xts.reads.lock().push(Instant::now());
    }
    let mut rows = vec![row(1, "openalgo"), row(2, "454845"), row(3, "")];
    if xts.shows.load(Ordering::SeqCst) {
        rows.extend(xts.tags().iter().zip(100..).map(|(tag, id)| row(id, tag)));
    }
    if line.starts_with("GET /interactive/orders") {
        return Some((200, json!({"type": "success", "result": rows}).to_string()));
    }
    if line.starts_with("GET /interactive/portfolio/positions") {
        let positions = json!([{
            "ExchangeSegment": "NSECM", "ExchangeInstrumentId": "3045",
            "ProductType": "MIS", "Quantity": 10, "TradingSymbol": "SBIN-EQ"
        }]);
        let result = json!({"type": "success", "result": {"positionList": positions}});
        return Some((200, result.to_string()));
    }
    Some((404, json!({"type": "error"}).to_string()))
}

async fn broker(xts: &Arc<Xts>, window: Duration) -> XtsBroker {
    let fake = xts.clone();
    let base = serve_or_drop(move |line, body| answer(&fake, line, body)).await;
    XtsBroker::with_base_url(&compositedge::CONFIG, symbols(), base).with_recovery_window(window)
}

fn auth() -> AuthToken {
    AuthToken::new("interactive")
}

fn order() -> ResolvedOrder {
    ResolvedOrder::resolve(
        &OrderRequest {
            symbol: "SBIN".into(),
            exchange: "NSE".into(),
            side: "SELL".into(),
            quantity: 10,
            price: 0.0,
            order_type: "MARKET".into(),
            product: "MIS".into(),
            validity: "DAY".into(),
            trigger_price: None,
            disclosed_quantity: None,
            amo: false,
        },
        &symbols(),
    )
    .unwrap()
}

#[tokio::test]
async fn an_order_whose_answer_was_lost_is_found_by_its_tag() {
    let xts = Arc::new(Xts::default());
    xts.shows.store(true, Ordering::SeqCst);
    let b = broker(&xts, Duration::from_secs(2)).await;
    for id in ["100", "101"] {
        let placed = classify(&placing(b.place_order(&auth(), &order())).await);
        let order_id = id.to_string();
        assert_eq!(placed, PlaceOutcome::Accepted { order_id });
    }
    let tags = xts.tags();
    assert_eq!(tags.len(), 2, "never sent twice");
    assert_ne!(tags[0], tags[1], "each order has its own tag");
    assert!(tags.iter().all(|t| t.len() <= 20), "{tags:?}");
}

#[tokio::test]
async fn an_order_missing_from_the_book_stays_uncertain_with_its_tag() {
    let xts = Arc::new(Xts::default());
    let b = broker(&xts, Duration::from_millis(300)).await;
    match classify(&placing(b.place_order(&auth(), &order())).await) {
        PlaceOutcome::Uncertain { client_tag, .. } => {
            assert_eq!(client_tag.as_ref(), xts.tags().first());
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(xts.tags().len(), 1, "never sent twice");
}

/// Symphony's documents allow one read of the order book a second. Two orders
/// whose answers are lost together share it, or most of their reads would be
/// refused and take the trader's own order book with them.
#[tokio::test]
async fn the_order_book_is_read_once_a_second_while_looking() {
    let xts = Arc::new(Xts::default());
    let b = broker(&xts, Duration::from_millis(2500)).await;
    let (auth, order) = (auth(), order());
    let (one, two) = tokio::join!(
        placing(b.place_order(&auth, &order)),
        placing(b.place_order(&auth, &order))
    );
    for placed in [one, two] {
        let outcome = classify(&placed);
        assert!(
            matches!(outcome, PlaceOutcome::Uncertain { .. }),
            "{outcome:?}"
        );
    }
    let reads = xts.reads.lock().clone();
    assert!((2..=3).contains(&reads.len()), "{} reads", reads.len());
    for pair in reads.windows(2) {
        let gap = pair[1] - pair[0];
        assert!(gap > Duration::from_millis(900), "{gap:?}");
    }
    assert_eq!(xts.tags().len(), 2, "never sent twice");
}

/// Close-all's exits go out the same way: a lost answer is looked up, not
/// reported as a failed exit.
#[tokio::test]
async fn a_square_off_whose_answer_was_lost_is_found_by_its_tag() {
    let xts = Arc::new(Xts::default());
    xts.shows.store(true, Ordering::SeqCst);
    let b = broker(&xts, Duration::from_secs(2)).await;
    let closed = b.close_all_positions(&auth()).await.unwrap();
    assert_eq!(closed.placed, ["100"], "{:?}", closed.failed);
    assert_eq!(xts.tags().len(), 1);
    assert_ne!(xts.tags()[0], "openalgo");
}

/// The reconciler reads each order's tag; the constant the web and earlier
/// versions of this app send is no order's own.
#[tokio::test]
async fn the_book_reports_each_orders_own_tag() {
    let xts = Arc::new(Xts::default());
    let b = broker(&xts, Duration::ZERO).await;
    assert!(b.reports_order_tags());
    let book = b.get_order_book_tagged(&auth()).await.unwrap();
    let tags: Vec<_> = book
        .iter()
        .map(|t| (t.order.order_id.as_str(), t.client_tag.as_deref()))
        .collect();
    assert_eq!(tags, [("1", None), ("2", Some("454845")), ("3", None)]);
}
