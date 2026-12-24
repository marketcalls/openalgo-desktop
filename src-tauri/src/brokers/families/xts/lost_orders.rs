//! Whose order a row of an XTS order book is, for finding an order whose
//! answer was lost.
//!
//! Every order goes out with its own tag (`orderUniqueIdentifier`), which
//! Symphony's documents say the book echoes ("Echo back to identify order").
//! Only 5paisa XTS is shown to (`XtsHooks::returns_order_tags`), so each book
//! read is asked how its member behaves:
//!
//! 1. A row with an order's own tag is that order.
//! 2. A book with any tag OpenAlgo sends is from a member that returns them:
//!    the order is found by its tag alone.
//! 3. Otherwise an order is found by its details, when nothing speaks against
//!    it ([`SentOrders::judge`]).
//!
//! A row that may be the order and may not is [`Standing::Unclear`]: never
//! taken for it, and never read as proof that the order is not there. That
//! holds where tags decide too: a row with no tag, or one OpenAlgo does not
//! make, may be the order at a member that drops or changes tags.
//!
//! The verdict goes on the row, and the immediate look-up
//! (`outcome::recover_by_tag`), the order reconciler and the check behind
//! the trader's "Not placed" all read it, so they cannot disagree.
//!
//! What a match by details needs is known here only: the adapter sends every
//! order of the app, whoever asked for it, so it knows which book rows are
//! orders it already has the number of, and how many unanswered orders a row
//! could be. That is kept for this run of the app; an order from before it
//! is found by its tag or not at all.

use super::mapping::{self, SHARED_TAG};
use crate::brokers::common::outcome::compare::{row_time, same_shape, Shape, CLOCK_SLACK_SECS};
use crate::brokers::common::outcome::{classify, is_client_tag, PlaceOutcome};
use crate::brokers::types::{OrderResponse, Standing, TiedBy};
use crate::error::Result;
use chrono::{DateTime, Duration, Utc};
use parking_lot::Mutex;
use serde_json::Value;
use std::collections::HashMap;

/// An order sent less than this ago may not be in the book yet, so a row
/// that looks like it may still be another's.
const SETTLE: Duration = Duration::seconds(1);

/// How long an order is remembered: the book holds one day.
const KEPT: Duration = Duration::hours(24);

/// An order's details, as XTS names them in what is sent and in the book.
#[derive(Debug, Clone, PartialEq)]
struct Details {
    /// Segment, instrument, side and product.
    names: [String; 4],
    quantity: i64,
    pricetype: String,
    limit: f64,
    trigger: f64,
}

impl Details {
    fn read(v: &Value, names: [&str; 4], [kind, quantity, limit, trigger]: [&str; 4]) -> Self {
        Self {
            names: names.map(|k| mapping::order_id(v.get(k)).to_ascii_uppercase()),
            quantity: mapping::i(v, quantity),
            pricetype: mapping::oa_order_type(mapping::s(v, kind).trim()),
            limit: mapping::f(v, limit),
            trigger: mapping::f(v, trigger),
        }
    }

    fn sent(payload: &Value) -> Self {
        Self::read(
            payload,
            [
                "exchangeSegment",
                "exchangeInstrumentID",
                "orderSide",
                "productType",
            ],
            ["orderType", "orderQuantity", "limitPrice", "stopPrice"],
        )
    }

    fn shown(row: &Value) -> Self {
        Self::read(
            row,
            [
                "ExchangeSegment",
                "ExchangeInstrumentID",
                "OrderSide",
                "ProductType",
            ],
            ["OrderType", "OrderQuantity", "OrderPrice", "OrderStopPrice"],
        )
    }

    fn shape(&self) -> Shape<'_> {
        Shape {
            pricetype: &self.pricetype,
            price: Some(self.limit),
            trigger_price: Some(self.trigger),
        }
    }

    fn fits(&self, shown: &Self) -> bool {
        self.names == shown.names
            && self.quantity == shown.quantity
            && same_shape(&self.shape(), &shown.shape())
    }
}

/// An order sent, with no definite answer (yet).
struct Unanswered {
    tag: String,
    order: Details,
    sent_at: DateTime<Utc>,
}

/// One row of the book, read once per judgement.
struct Row<'a> {
    raw: &'a Value,
    tag: String,
    order: Details,
    /// When the order was placed: the book's own timestamp is its last
    /// update, which an old order that fills now shares with a new one.
    placed_at: Option<DateTime<Utc>>,
}

impl<'a> Row<'a> {
    fn read(raw: &'a Value) -> Self {
        Self {
            raw,
            tag: mapping::s(raw, "OrderUniqueIdentifier").trim().to_string(),
            order: Details::shown(raw),
            placed_at: row_time(&mapping::s(raw, "OrderGeneratedDateTime")),
        }
    }

    /// Whether this row could be `o`. A row that does not say when it was
    /// placed could be from any time.
    fn may_be(&self, o: &Unanswered) -> bool {
        let slack = Duration::seconds(CLOCK_SLACK_SECS);
        o.order.fits(&self.order)
            && self
                .placed_at
                .is_none_or(|t| (t - o.sent_at).abs() <= slack)
    }

    /// Ended without a fill. Found by its details alone, such a row would
    /// say that the order failed, and an exit would be sent again while the
    /// lost one may be working.
    fn never_worked(&self) -> bool {
        let status = mapping::oa_status(&mapping::s(self.raw, "OrderStatus"));
        matches!(status.as_str(), "rejected" | "cancelled")
            && mapping::i(self.raw, "CumulativeQuantity") == 0
    }

    fn id(&self) -> String {
        mapping::order_id(self.raw.get("AppOrderID"))
    }

    fn source(&self) -> Source {
        Source::named(&mapping::s(self.raw, "GeneratedBy"))
    }
}

/// Where an order was entered: Symphony's `OrderSource`, which the row's
/// `GeneratedBy` names ("XTS Trading Front-End API V2", read 2026-12-24).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Source {
    Api,
    /// The member's terminal, website or phone app.
    ByHand,
    NotSaid,
}

impl Source {
    fn named(text: &str) -> Self {
        match text.trim().to_ascii_uppercase().as_str() {
            "TWSAPI" | "WEBAPI" | "WSAPI" => Source::Api,
            "TWS" | "WEB" | "MOBILEANDROID" | "MOBILEIOS" | "ENTERPRISEWEB"
            | "ENTERPRISEMOBILE" | "ENTERPRISETWS" => Source::ByHand,
            _ => Source::NotSaid,
        }
    }
}

#[derive(Default)]
struct Known {
    unanswered: Vec<Unanswered>,
    /// The numbers of the orders the member answered, and when.
    answered: HashMap<String, DateTime<Utc>>,
    /// The numbers of the orders found in a book later, with their tags.
    found: HashMap<String, (String, DateTime<Utc>)>,
}

impl Known {
    /// What one row says on its own, before it is compared with the orders
    /// that are looked for.
    fn standing(&self, row: &Row<'_>) -> Standing {
        if is_client_tag(&row.tag) {
            return Standing::Tied(TiedBy::Tag);
        }
        if self.found.contains_key(&row.id()) {
            return Standing::Tied(TiedBy::Details);
        }
        let another = self.answered.contains_key(&row.id())
            || row.never_worked()
            || row.source() == Source::ByHand;
        if another {
            Standing::Another
        } else {
            Standing::Unclear
        }
    }
}

/// The orders this run of the app sent to one member.
pub(super) struct SentOrders {
    running_since: DateTime<Utc>,
    known: Mutex<Known>,
}

impl SentOrders {
    pub(super) fn new(running_since: DateTime<Utc>) -> Self {
        Self {
            running_since,
            known: Mutex::default(),
        }
    }

    /// `payload` goes out with `tag` now. Until it is answered it may be at
    /// the broker, also when the caller stops waiting.
    pub(super) fn sending(&self, tag: &str, payload: &Value, now: DateTime<Utc>) {
        let mut known = self.known.lock();
        known.unanswered.retain(|o| now - o.sent_at < KEPT);
        known.answered.retain(|_, at| now - *at < KEPT);
        known.found.retain(|_, (_, at)| now - *at < KEPT);
        known.unanswered.push(Unanswered {
            tag: tag.to_string(),
            order: Details::sent(payload),
            sent_at: now,
        });
    }

    /// How the order sent with `tag` was answered. One without a definite
    /// answer is still looked for.
    pub(super) fn answered(&self, tag: &str, answer: &Result<OrderResponse>, now: DateTime<Utc>) {
        let mut known = self.known.lock();
        match classify(answer) {
            PlaceOutcome::Accepted { order_id } => {
                known.answered.insert(order_id, now);
            }
            PlaceOutcome::Refused { .. } => {}
            PlaceOutcome::Uncertain { .. } => return,
        }
        known.unanswered.retain(|o| o.tag != tag);
    }

    /// The order sent with `tag` is the book's `order_id`, says whoever asked
    /// for it. That row stays its own, and neither is compared with the
    /// orders that are lost later.
    pub(super) fn found(&self, tag: &str, order_id: &str, now: DateTime<Utc>) {
        let mut known = self.known.lock();
        if known.unanswered.iter().any(|o| o.tag == tag) {
            known.unanswered.retain(|o| o.tag != tag);
            known
                .found
                .insert(order_id.to_string(), (tag.to_string(), now));
        }
    }

    /// The tag and the standing of each row of `book`, in its order.
    ///
    /// A row is an unanswered order by its details when the book shows no tag
    /// of OpenAlgo's, it is the only row the order could be and the order the
    /// only one the row could be, and it carries no tag, came through an API,
    /// and was placed within a minute of the order in this run of the app.
    pub(super) fn judge(
        &self,
        book: &Value,
        returns_tags: bool,
        now: DateTime<Utc>,
    ) -> Vec<(Option<String>, Standing)> {
        let rows: Vec<Row<'_>> = mapping::rows(book).map(Row::read).collect();
        let returns_tags = returns_tags
            || rows
                .iter()
                .any(|r| is_client_tag(&r.tag) || r.tag == SHARED_TAG);
        let known = self.known.lock();
        let alone: Vec<Standing> = rows.iter().map(|r| known.standing(r)).collect();
        let since = self.running_since + Duration::seconds(CLOCK_SLACK_SECS);
        let by_details = |i: usize| -> Option<&Unanswered> {
            let row = &rows[i];
            let plain = !returns_tags
                && alone[i] == Standing::Unclear
                && row.tag.is_empty()
                && row.source() == Source::Api
                && row.placed_at.is_some_and(|t| t >= since);
            let mut orders = known.unanswered.iter().filter(|o| row.may_be(o));
            let (Some(order), None, true) = (orders.next(), orders.next(), plain) else {
                return None;
            };
            let others = rows
                .iter()
                .zip(&alone)
                .filter(|(r, s)| **s == Standing::Unclear && r.may_be(order))
                .count();
            (others == 1 && now - order.sent_at >= SETTLE).then_some(order)
        };
        (0..rows.len())
            .map(|i| match by_details(i) {
                Some(o) => (Some(o.tag.clone()), Standing::Tied(TiedBy::Details)),
                None => {
                    let found = known.found.get(&rows[i].id()).map(|(tag, _)| tag);
                    let shown = Some(&rows[i].tag).filter(|t| !t.is_empty() && *t != SHARED_TAG);
                    (found.or(shown).cloned(), alone[i])
                }
            })
            .collect()
    }
}

#[cfg(test)]
mod tests;
