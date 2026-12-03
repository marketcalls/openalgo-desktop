//! Web test/test_kotak_place_order_2530.py (openalgo#2552, web 1c88438ec):
//! a Kotak order whose reply was lost is looked up in the order book by the
//! `ig` tag it was sent with (echoed as `GuiOrdId`) for a short window and
//! never sent again. Found, it is placed with Kotak's number; not found, it
//! stays uncertain with its tag, and the order service answers 502 "it may
//! have been placed" (`outcome::unanswered`). A raw local fake Neo reads
//! each place request and answers it or drops the connection unanswered.
//!
//! Desktop deviation kept: a reply that is not JSON stays uncertain (three
//! outcomes), where the web answers a 502 refusal. The web's
//! `test_adapter_never_returns_none` is the type system's here.

use crate::broker_support::symbols;
use openalgo_desktop_lib::brokers::common::outcome::{classify, placing, unanswered, PlaceOutcome};
use openalgo_desktop_lib::brokers::kotak::KotakBroker;
use openalgo_desktop_lib::brokers::types::*;
use openalgo_desktop_lib::brokers::Broker;
use openalgo_desktop_lib::error::Result;
use parking_lot::Mutex;
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

/// The order book Neo shows, given the place requests it took.
type ShowBook = Box<dyn Fn(&[Value]) -> (u16, String) + Send + Sync>;

/// A fake Neo trading host.
struct Neo {
    /// The jData of every place request, in order.
    posts: Mutex<Vec<Value>>,
    /// The answers to the place requests, in order. `None`, or a request
    /// past the list, loses its reply: the connection drops after the
    /// request was read.
    replies: Mutex<VecDeque<Option<(u16, String)>>>,
    book: ShowBook,
    book_reads: AtomicUsize,
    positions: Value,
}

impl Neo {
    fn new(book: ShowBook) -> Self {
        Self {
            posts: Mutex::default(),
            replies: Mutex::default(),
            book,
            book_reads: AtomicUsize::new(0),
            positions: json!({"stat": "Ok", "data": []}),
        }
    }

    /// A book that shows nothing.
    fn empty_book() -> Self {
        Self::new(Box::new(|_| {
            (200, json!({"stat": "Ok", "data": []}).to_string())
        }))
    }

    fn posts(&self) -> usize {
        self.posts.lock().len()
    }

    /// The tag the last place request carried.
    fn tag(&self) -> Option<String> {
        self.posts.lock().last()?["ig"].as_str().map(str::to_string)
    }
}

/// One request: the request line and the body.
async fn read_request(s: &mut TcpStream) -> Option<(String, String)> {
    let mut got = Vec::new();
    let mut buf = [0u8; 4096];
    let head_end = loop {
        if let Some(i) = got.windows(4).position(|w| w == b"\r\n\r\n") {
            break i + 4;
        }
        let n = s.read(&mut buf).await.ok()?;
        if n == 0 {
            return None;
        }
        got.extend_from_slice(&buf[..n]);
    };
    let head = String::from_utf8_lossy(&got[..head_end]).to_string();
    let len = head
        .lines()
        .find_map(|l| {
            let (k, v) = l.split_once(':')?;
            k.eq_ignore_ascii_case("content-length")
                .then(|| v.trim().parse::<usize>().ok())?
        })
        .unwrap_or(0);
    while got.len() < head_end + len {
        let n = s.read(&mut buf).await.ok()?;
        if n == 0 {
            return None;
        }
        got.extend_from_slice(&buf[..n]);
    }
    let line = head.lines().next().unwrap_or("").to_string();
    let body = String::from_utf8_lossy(&got[head_end..head_end + len]).to_string();
    Some((line, body))
}

fn jdata(body: &str) -> Value {
    let enc = body.trim_start_matches("jData=");
    serde_json::from_str(&urlencoding::decode(enc).unwrap()).unwrap()
}

/// Neo's answer to one request, or `None` to drop the connection unanswered.
fn answer(neo: &Neo, line: &str, body: &str) -> Option<(u16, String)> {
    if line.starts_with("POST /quick/order/rule/ms/place") {
        neo.posts.lock().push(jdata(body));
        return neo.replies.lock().pop_front().flatten();
    }
    if line.starts_with("GET /quick/user/orders") {
        neo.book_reads.fetch_add(1, Ordering::SeqCst);
        return Some((neo.book)(&neo.posts.lock()));
    }
    if line.starts_with("GET /quick/user/positions") {
        return Some((200, neo.positions.to_string()));
    }
    Some((
        404,
        json!({"stat": "Not_Ok", "emsg": "unexpected"}).to_string(),
    ))
}

async fn serve(neo: Arc<Neo>) -> String {
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", l.local_addr().unwrap());
    tokio::spawn(async move {
        while let Ok((mut s, _)) = l.accept().await {
            let neo = neo.clone();
            tokio::spawn(async move {
                while let Some((line, body)) = read_request(&mut s).await {
                    // The order is taken; the reply never comes back.
                    let Some((status, text)) = answer(&neo, &line, &body) else {
                        return;
                    };
                    let reply = format!(
                        "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\r\n{}",
                        text.len(),
                        text
                    );
                    if s.write_all(reply.as_bytes()).await.is_err() {
                        return;
                    }
                }
            });
        }
    });
    base
}

fn request(order_type: &str) -> OrderRequest {
    OrderRequest {
        symbol: "SBIN".into(),
        exchange: "NSE".into(),
        side: "SELL".into(),
        quantity: 10,
        price: 0.0,
        order_type: order_type.into(),
        product: "MIS".into(),
        validity: "DAY".into(),
        trigger_price: None,
        disclosed_quantity: None,
        amo: false,
    }
}

/// A Kotak adapter on the fake, and its session (web `AUTH`).
async fn kotak(neo: &Arc<Neo>, window: Duration) -> (KotakBroker, AuthToken) {
    let base = serve(neo.clone()).await;
    let b = KotakBroker::with_urls(symbols(), base.clone(), format!("{base}/5config/config"))
        .with_recovery_window(window);
    (
        b,
        AuthToken::new(format!("session:::sid:::{base}:::access")),
    )
}

/// Place one order as the order service does (inside `placing`).
async fn place(neo: &Arc<Neo>, order: &ResolvedOrder) -> Result<OrderResponse> {
    let (b, auth) = kotak(neo, Duration::from_millis(300)).await;
    placing(b.place_order(&auth, order)).await
}

fn market() -> ResolvedOrder {
    ResolvedOrder::resolve(&request("MARKET"), &symbols()).unwrap()
}

/// Web test_lost_reply_says_the_order_may_have_been_placed
#[tokio::test]
async fn a_lost_reply_says_the_order_may_have_been_placed() {
    let neo = Arc::new(Neo::empty_book());
    let placed = place(&neo, &market()).await;
    assert!(
        placed.as_ref().is_err_and(unanswered),
        "the order service answers 502 \"it may have been placed\": {:?}",
        placed
    );
    match classify(&placed) {
        PlaceOutcome::Uncertain { client_tag, .. } => {
            let sent = neo.tag();
            assert!(sent.as_deref().is_some_and(|t| t.starts_with("openalgo-")));
            assert_eq!(client_tag, sent, "the tag sent in ig is the one carried");
        }
        other => panic!("{:?}", other),
    }
    assert!(neo.book_reads.load(Ordering::SeqCst) >= 1);
    assert_eq!(neo.posts(), 1, "the order must never be sent twice");
}

/// Web test_lost_reply_recovers_the_order_by_its_tag
#[tokio::test]
async fn a_lost_reply_is_recovered_by_its_tag() {
    let neo = Arc::new(Neo::new(Box::new(|posts| {
        let tag = posts.last().map(|p| p["ig"].clone()).unwrap_or_default();
        let rows = json!([
            {"nOrdNo": "111", "GuiOrdId": "openalgo-other"},
            {"nOrdNo": "251130000703864", "GuiOrdId": tag},
        ]);
        (200, json!({"stat": "Ok", "data": rows}).to_string())
    })));
    let placed = place(&neo, &market()).await;
    assert_eq!(
        classify(&placed),
        PlaceOutcome::Accepted {
            order_id: "251130000703864".into()
        }
    );
    assert_eq!(neo.posts(), 1);
}

/// Web test_another_orders_tag_is_not_taken_for_this_one
#[tokio::test]
async fn another_orders_tag_is_not_taken_for_this_one() {
    let neo = Arc::new(Neo::new(Box::new(|_| {
        let rows = json!([{"nOrdNo": "111", "GuiOrdId": "x"}]);
        (200, json!({"stat": "Ok", "data": rows}).to_string())
    })));
    let placed = place(&neo, &market()).await;
    assert!(classify(&placed).is_uncertain(), "{:?}", placed);
    assert!(placed.as_ref().is_err_and(unanswered));
    assert_eq!(neo.posts(), 1);
}

/// Web test_an_unreadable_order_book_still_reports_the_lost_reply
#[tokio::test]
async fn an_unreadable_order_book_still_reports_the_lost_reply() {
    let neo = Arc::new(Neo::new(Box::new(|_| {
        (500, "<html>order book unreachable</html>".into())
    })));
    let placed = place(&neo, &market()).await;
    assert!(placed.as_ref().is_err_and(unanswered), "{:?}", placed);
    assert!(classify(&placed).is_uncertain());
    assert!(
        neo.book_reads.load(Ordering::SeqCst) >= 1,
        "read again until the window ends"
    );
    assert_eq!(neo.posts(), 1);
}

/// Web test_order_that_cannot_be_built_is_refused_with_its_reason
#[tokio::test]
async fn an_order_that_cannot_be_built_is_refused_with_its_reason() {
    let neo = Arc::new(Neo::empty_book());
    let mut slm = ResolvedOrder::resolve(&request("SL-M"), &symbols()).unwrap();
    slm.trigger_price = 0.0;
    let placed = place(&neo, &slm).await;
    assert_eq!(
        classify(&placed),
        PlaceOutcome::Refused {
            reason: "Trigger price is required and must be positive for SL-M orders".into()
        }
    );
    assert_eq!(neo.posts(), 0, "nothing is sent to Kotak");
}

/// Web test_reply_that_is_not_json_is_a_failure_not_a_crash. Desktop: an
/// unreadable reply leaves the order unknown, so it is uncertain with its
/// tag (the reconciler settles it), never a refusal; only a lost reply is
/// looked up at once.
#[tokio::test]
async fn a_reply_that_is_not_json_is_uncertain() {
    let neo = Arc::new(Neo::empty_book());
    neo.replies
        .lock()
        .push_back(Some((502, "<html>Bad Gateway</html>".into())));
    let placed = place(&neo, &market()).await;
    match classify(&placed) {
        PlaceOutcome::Uncertain { client_tag, .. } => assert_eq!(client_tag, neo.tag()),
        other => panic!("{:?}", other),
    }
    assert!(!placed.as_ref().is_err_and(unanswered));
    assert_eq!(neo.book_reads.load(Ordering::SeqCst), 0);
    assert_eq!(neo.posts(), 1);
}

/// Web test_accepted_order_is_unchanged
#[tokio::test]
async fn an_accepted_order_is_unchanged() {
    let neo = Arc::new(Neo::empty_book());
    neo.replies.lock().push_back(Some((
        200,
        json!({"stat": "Ok", "nOrdNo": "251202000000001"}).to_string(),
    )));
    let placed = place(&neo, &market()).await;
    assert_eq!(
        classify(&placed),
        PlaceOutcome::Accepted {
            order_id: "251202000000001".into()
        }
    );
    assert_eq!(neo.book_reads.load(Ordering::SeqCst), 0);
    assert_eq!(neo.posts(), 1);
}

/// Web test_square_off_continues_after_a_lost_reply: the first exit's
/// reply is lost, the second still goes and is placed.
#[tokio::test]
async fn square_off_continues_after_a_lost_reply() {
    let qty = |buy: &str, sell: &str| json!({"flBuyQty": buy, "flSellQty": sell, "cfBuyQty": "0", "cfSellQty": "0"});
    let mut rows = [qty("10", "0"), qty("0", "5")];
    for (row, prod) in rows.iter_mut().zip(["MIS", "CNC"]) {
        row["tok"] = json!("3045");
        row["exSeg"] = json!("nse_cm");
        row["prod"] = json!(prod);
    }
    let mut neo = Neo::empty_book();
    neo.positions = json!({"stat": "Ok", "data": rows});
    let neo = Arc::new(neo);
    neo.replies.lock().extend([
        None,
        Some((
            200,
            json!({"stat": "Ok", "nOrdNo": "251202000000002"}).to_string(),
        )),
    ]);
    let (b, auth) = kotak(&neo, Duration::from_millis(300)).await;
    let r = b.close_all_positions(&auth).await.unwrap();
    assert_eq!(
        neo.posts(),
        2,
        "each position is sent once, the second despite the first"
    );
    assert_eq!(r.placed, vec!["251202000000002".to_string()]);
    assert_eq!(r.uncertain, vec!["SBIN (NSE)".to_string()]);
}

/// Kotak reports the tag each order was sent with (`ig`, read back as
/// `GuiOrdId`, web #2145), so the order reconciler finds an unconfirmed
/// Kotak order by its tag alone (`Broker::reports_order_tags`); a row with
/// an empty `GuiOrdId` carries no tag.
#[tokio::test]
async fn kotak_reports_the_tag_each_order_was_sent_with() {
    let neo = Arc::new(Neo::new(Box::new(|_| {
        let rows = json!([
            {"nOrdNo": "111", "GuiOrdId": "openalgo-1"},
            {"nOrdNo": "112", "GuiOrdId": ""},
        ]);
        (200, json!({"stat": "Ok", "data": rows}).to_string())
    })));
    let (b, auth) = kotak(&neo, Duration::from_millis(300)).await;
    assert!(b.reports_order_tags());
    let mut tags: Vec<(String, Option<String>)> = b
        .get_order_book_tagged(&auth)
        .await
        .unwrap()
        .into_iter()
        .map(|t| (t.order.order_id, t.client_tag))
        .collect();
    tags.sort();
    assert_eq!(
        tags,
        [
            ("111".to_string(), Some("openalgo-1".to_string())),
            ("112".to_string(), None),
        ]
    );
}
