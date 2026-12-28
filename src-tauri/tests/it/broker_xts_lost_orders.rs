//! An XTS order whose answer was lost, at a member that may not return the
//! tag it was sent with (`families::xts::lost_orders`). Three readers ask
//! the same book: the look-up right after the order, the order reconciler,
//! and the check behind the trader's "Not placed". Each case here asks all
//! three, so none can take a row that another one refuses.

use crate::broker_support::symbols;
use crate::lost_answer::serve_or_drop;
use async_trait::async_trait;
use chrono::{DateTime, Duration, Utc};
use openalgo_desktop_lib::brokers::common::outcome::{classify, placing, PlaceOutcome};
use openalgo_desktop_lib::brokers::families::xts::XtsBroker;
use openalgo_desktop_lib::brokers::types::*;
use openalgo_desktop_lib::brokers::{compositedge, fivepaisaxts, Broker};
use openalgo_desktop_lib::clock::SystemClock;
use openalgo_desktop_lib::services::order_reconciler::{
    BookSnapshot, Found, HeldOrder, OrderOwner, OrderReconciler,
};
use openalgo_desktop_lib::strategy::dispatch::{
    Book, BookOrder, DispatchResult, OrderGateway, OrderPayload, OrderStatusResult, RunMode,
};
use parking_lot::Mutex;
use serde_json::{json, Value};
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// `minutes` ago, as XTS writes a time.
fn ago(minutes: i64) -> String {
    let ist = Utc::now().with_timezone(&chrono_tz::Asia::Kolkata);
    (ist - Duration::minutes(minutes))
        .format("%d-%m-%Y %H:%M:%S")
        .to_string()
}

/// The order as the book shows it, just placed, with `changes`.
fn row(id: u64, changes: Value) -> Value {
    let mut row = json!({
        "AppOrderID": id, "GeneratedBy": "TWSAPI", "ExchangeSegment": "NSECM",
        "ExchangeInstrumentID": 3045, "OrderSide": "SELL", "OrderType": "Market",
        "ProductType": "MIS", "OrderStatus": "New", "OrderQuantity": 10,
        "CumulativeQuantity": 0, "TradingSymbol": "SBIN-EQ", "OrderUniqueIdentifier": "",
        "OrderGeneratedDateTime": ago(0), "LastUpdateDateTime": ago(0),
    });
    for (k, v) in changes.as_object().unwrap() {
        row[k] = v.clone();
    }
    row
}

/// What happened at the member before and while the order was lost.
#[derive(Clone, Default)]
struct Case {
    /// The rows of the order book.
    book: Vec<Value>,
    /// The app placed the same order just before, and got the number 1.
    equal_order_placed: bool,
    /// The first read of the order book is refused.
    first_read_refused: bool,
    /// The member is 5paisa XTS, which is taken to return tags.
    at_5paisa: bool,
}

impl Case {
    fn book(book: Vec<Value>) -> Self {
        Self {
            book,
            ..Self::default()
        }
    }
}

/// A member with this case, and an adapter that has run for an hour.
async fn member(case: &Case, window: std::time::Duration) -> XtsBroker {
    let case = case.clone();
    let answers = AtomicBool::new(case.equal_order_placed);
    let refuses = AtomicBool::new(case.first_read_refused);
    let case_at_5paisa = case.at_5paisa;
    let base = serve_or_drop(move |line, _| {
        let success = |result: Value| json!({"type": "success", "result": result}).to_string();
        if line.starts_with("POST /interactive/orders") {
            return answers
                .swap(false, Ordering::SeqCst)
                .then(|| (200, success(json!({"AppOrderID": 1}))));
        }
        if refuses.swap(false, Ordering::SeqCst) {
            let busy = json!({"type": "error", "description": "Too many requests"});
            return Some((429, busy.to_string()));
        }
        Some((200, success(json!(case.book))))
    })
    .await;
    let member = if case_at_5paisa {
        &fivepaisaxts::CONFIG
    } else {
        &compositedge::CONFIG
    };
    XtsBroker::with_base_url(member, symbols(), base)
        .with_recovery_window(window)
        .with_running_since(Utc::now() - Duration::hours(1))
}

fn order() -> ResolvedOrder {
    let request = OrderRequest {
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
    };
    ResolvedOrder::resolve(&request, &symbols()).unwrap()
}

fn auth() -> AuthToken {
    AuthToken::new("interactive")
}

/// The reconciler's way to the member's books.
struct Gateway(XtsBroker);

#[async_trait]
impl OrderGateway for Gateway {
    async fn place(&self, _: RunMode, _: &OrderPayload) -> DispatchResult {
        DispatchResult::refused("unused")
    }
    async fn cancel(&self, _: RunMode, _: &str) -> DispatchResult {
        DispatchResult::refused("unused")
    }
    async fn order_status(&self, _: RunMode, _: &str) -> OrderStatusResult {
        OrderStatusResult::default()
    }
    fn authorised(&self, _: RunMode) -> Result<(), String> {
        Ok(())
    }
    fn broker_name(&self, _: RunMode) -> String {
        "compositedge".into()
    }
    async fn book(&self, _: RunMode, _: Book) -> Result<Value, Value> {
        Ok(json!({"status": "success", "data": []}))
    }
    async fn ltp(&self, _: &str, _: &str) -> Result<f64, String> {
        Err("unused".into())
    }
    async fn order_book_rows(&self, _: RunMode) -> Result<Vec<BookOrder>, String> {
        let rows = self.0.get_order_book_tagged(&auth()).await;
        let rows = rows.map_err(|e| e.client_message())?;
        let row = |t| BookOrder::from_tagged(t, &[]);
        Ok(rows.into_iter().filter_map(row).collect())
    }
}

/// Who sent the lost order, holding it for the trader.
struct Owner(Mutex<Option<HeldOrder>>);

#[async_trait]
impl OrderOwner for Owner {
    fn name(&self) -> &'static str {
        "strategy"
    }
    fn has_open_orders(&self, _: RunMode) -> bool {
        false
    }
    fn owned_among(&self, _: &[String]) -> openalgo_desktop_lib::error::Result<HashSet<String>> {
        Ok(HashSet::new())
    }
    async fn reconcile(
        &self,
        _: RunMode,
        _: &BookSnapshot,
    ) -> openalgo_desktop_lib::error::Result<usize> {
        Ok(0)
    }
    fn held_orders(&self) -> Vec<HeldOrder> {
        self.0.lock().iter().cloned().collect()
    }
    async fn confirm_not_placed(&self, _: &str) -> Result<bool, String> {
        Ok(self.0.lock().take().is_some())
    }
}

fn held(client_tag: Option<String>, placed_at: DateTime<Utc>) -> HeldOrder {
    HeldOrder {
        owner: "strategy".into(),
        id: "7".into(),
        symbol: "SBIN".into(),
        exchange: "NSE".into(),
        action: "SELL".into(),
        quantity: 10,
        since: placed_at,
        message: String::new(),
        product: Some("MIS".into()),
        client_tag,
        placed_at: Some(placed_at),
        order_id: None,
        filled: 0,
    }
}

/// What the look-up answers for the order: the number it found, if any.
async fn look_up(case: &Case) -> Option<String> {
    let b = member(case, std::time::Duration::from_millis(1700)).await;
    if case.equal_order_placed {
        placing(b.place_order(&auth(), &order())).await.unwrap();
    }
    match classify(&placing(b.place_order(&auth(), &order())).await) {
        PlaceOutcome::Accepted { order_id } => Some(order_id),
        PlaceOutcome::Uncertain { .. } => None,
        refused => panic!("{refused:?}"),
    }
}

/// What the reconciler finds later, and whether the trader's "Not placed" is
/// taken. The order is `known` by its tag, or as 1.0.14 kept it, without.
async fn later(case: &Case, known: bool) -> (Option<String>, bool) {
    let b = member(case, std::time::Duration::ZERO).await;
    if case.equal_order_placed {
        placing(b.place_order(&auth(), &order())).await.unwrap();
    }
    let placed_at = Utc::now();
    let outcome = classify(&placing(b.place_order(&auth(), &order())).await);
    let PlaceOutcome::Uncertain { client_tag, .. } = outcome else {
        panic!("{outcome:?}");
    };
    tokio::time::sleep(std::time::Duration::from_millis(1100)).await;
    let held = held(client_tag.filter(|_| known), placed_at);
    let gateway = Arc::new(Gateway(b));
    let rows = gateway.order_book_rows(RunMode::Live).await.unwrap();
    let book = BookSnapshot::new(rows, Utc::now()).with_tags(gateway.0.reports_order_tags());
    let found = match book.find(&held.unconfirmed(), &|_| false) {
        Found::Order(o) => Some(o.order_id.clone()),
        Found::Absent => None,
        Found::Ambiguous(n) => panic!("{n} rows"),
    };
    let reconciler = OrderReconciler::new(gateway, Arc::new(SystemClock), None);
    reconciler.register(Arc::new(Owner(Mutex::new(Some(held)))));
    let taken = reconciler.confirm_not_placed("strategy", "7").await;
    if let Err(told) = &taken {
        assert!(told.contains("order book shows an order"), "{told}");
    }
    (found, taken.is_ok())
}

/// What all three say.
#[derive(Debug, PartialEq)]
enum Verdict {
    /// The order is this one, and "Not placed" is refused.
    Is(&'static str),
    /// Not found, and "Not placed" is taken.
    NotThere,
    /// Not found, and "Not placed" is refused: it may be there.
    CannotTell,
}

async fn agree(case: Case, verdict: Verdict) {
    let (at_once, (later, not_placed)) = tokio::join!(look_up(&case), later(&case, true));
    assert_eq!(at_once, later, "the look-up and the reconciler disagree");
    let said = match (later.as_deref(), not_placed) {
        (Some(id), false) => Verdict::Is(if id == "100" { "100" } else { "another order" }),
        (None, true) => Verdict::NotThere,
        (None, false) => Verdict::CannotTell,
        (Some(id), true) => panic!("order {id} was found and marked as not placed"),
    };
    assert_eq!(said, verdict);
}

#[tokio::test]
async fn a_member_that_returns_no_tag_has_the_order_found_by_its_details() {
    agree(Case::book(vec![row(100, json!({}))]), Verdict::Is("100")).await;
}

#[tokio::test]
async fn the_same_order_placed_by_hand_is_not_taken_for_it() {
    let by_hand = row(5, json!({"GeneratedBy": "MOBILEANDROID"}));
    let both = vec![by_hand.clone(), row(100, json!({}))];
    tokio::join!(
        agree(Case::book(vec![by_hand]), Verdict::NotThere),
        agree(Case::book(both), Verdict::Is("100")),
    );
}

#[tokio::test]
async fn a_row_that_does_not_say_who_placed_it_is_not_taken_for_it() {
    let unsaid = row(5, json!({"GeneratedBy": null}));
    agree(Case::book(vec![unsaid]), Verdict::CannotTell).await;
}

/// A basket, or a split order's children: the first got its number, the
/// answer to the second was lost.
#[tokio::test]
async fn an_equal_order_that_was_answered_is_not_taken_for_it() {
    let case = |book| Case {
        book,
        equal_order_placed: true,
        ..Case::default()
    };
    let both = vec![row(1, json!({})), row(100, json!({}))];
    tokio::join!(
        agree(case(vec![row(1, json!({}))]), Verdict::NotThere),
        agree(case(both), Verdict::Is("100")),
    );
}

#[tokio::test]
async fn two_equal_rows_of_other_programs_leave_it_unconfirmed() {
    let two = vec![row(5, json!({})), row(100, json!({}))];
    agree(Case::book(two), Verdict::CannotTell).await;
}

/// The first try was refused and left its row; the second try's answer was
/// lost. Taken for it, the row would have the exit sent a third time.
#[tokio::test]
async fn a_rejected_row_is_not_taken_for_a_retry() {
    let rejected = row(5, json!({"OrderStatus": "Rejected"}));
    let both = vec![rejected.clone(), row(100, json!({}))];
    tokio::join!(
        agree(Case::book(vec![rejected]), Verdict::NotThere),
        agree(Case::book(both), Verdict::Is("100")),
    );
}

#[tokio::test]
async fn a_part_filled_order_is_found() {
    let part = json!({"OrderStatus": "PartiallyFilled", "CumulativeQuantity": 4});
    agree(Case::book(vec![row(100, part)]), Verdict::Is("100")).await;
}

/// The day of the update. An order 1.0.14 sent this morning fills now, so
/// its last update is as new as the lost order's; and a member that shows
/// the text 1.0.14 sent would show this order's tag.
#[tokio::test]
async fn an_order_of_the_version_before_is_not_taken_for_it() {
    let changed_now = json!({"OrderGeneratedDateTime": ago(40), "OrderStatus": "Filled",
                             "CumulativeQuantity": 10});
    let told = json!({"OrderUniqueIdentifier": "openalgo", "OrderQuantity": 1});
    tokio::join!(
        agree(Case::book(vec![row(5, changed_now)]), Verdict::CannotTell),
        agree(
            Case::book(vec![row(5, told), row(6, json!({}))]),
            Verdict::CannotTell
        ),
    );
}

/// 5paisa XTS is taken to return tags. A row there without one, or with a
/// tag OpenAlgo does not make, is never taken for the order; but were the tag
/// dropped or changed on the way it would be the order itself, so "Not
/// placed" is refused while it works.
#[tokio::test]
async fn a_row_without_its_tag_at_5paisa_keeps_the_order_with_the_trader() {
    let at_5paisa = |changes: Value| Case {
        book: vec![row(5, changes)],
        at_5paisa: true,
        ..Case::default()
    };
    let cut_short = json!({"OrderUniqueIdentifier": "oa0123456789"});
    tokio::join!(
        agree(at_5paisa(json!({})), Verdict::CannotTell),
        agree(at_5paisa(cut_short), Verdict::CannotTell),
        agree(at_5paisa(json!({"GeneratedBy": "Web"})), Verdict::NotThere),
        agree(at_5paisa(json!({"OrderQuantity": 1})), Verdict::NotThere),
    );
}

/// An order whose answer 1.0.14 lost just before the update has no tag to
/// look for. It is not guessed, and "Not placed" is refused while it may be
/// there.
#[tokio::test]
async fn an_order_the_version_before_lost_stays_with_the_trader() {
    let sent_as = |tag: &str| Case::book(vec![row(100, json!({"OrderUniqueIdentifier": tag}))]);
    let (told, untold) = (sent_as("openalgo"), sent_as(""));
    let (told, untold) = tokio::join!(later(&told, false), later(&untold, false));
    assert_eq!(told, (None, false));
    assert_eq!(untold, (None, false));
}

/// A refused read says nothing; the next one that is answered does.
#[tokio::test]
async fn a_book_that_was_refused_is_read_again() {
    let case = Case {
        book: vec![row(100, json!({}))],
        first_read_refused: true,
        ..Case::default()
    };
    assert_eq!(look_up(&case).await.as_deref(), Some("100"));
}
