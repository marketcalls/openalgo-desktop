//! Matching an unconfirmed placement to the broker's book, and judging an
//! absence (sandbox: confirmed reads release it; Live: held for the trader,
//! P0-3).

use super::{
    Absence, BookSnapshot, HeldOrder, ABSENT_READS, ABSENT_SPAN_SECS, LIVE_RELEASE_SECS,
    TIMESTAMP_SLACK_SECS,
};
use crate::brokers::common::outcome::compare::{row_time, same_shape, Shape};
use crate::brokers::types::{Standing, TiedBy};
use crate::services::tools_service::CRYPTO;
use crate::strategy::dispatch::{BookOrder, RunMode};
use chrono::{DateTime, Utc};
use parking_lot::Mutex;
use serde_json::Value;
use std::collections::{HashMap, HashSet};

/// An unconfirmed placement, as its owner recorded it.
#[derive(Debug, Clone, Copy, Default)]
pub struct Unconfirmed<'a> {
    pub symbol: &'a str,
    pub exchange: &'a str,
    /// `BUY` / `SELL`.
    pub action: &'a str,
    pub quantity: i64,
    /// Compared to find the order, when both sides name one and not on
    /// CRYPTO ([`product_told`]). It never says that a row is another order.
    pub product: Option<&'a str>,
    pub client_tag: Option<&'a str>,
    pub placed_at: Option<DateTime<Utc>>,
    /// The owner's net position on this instrument just before the order
    /// was sent (signed). A Live absence is released without the trader
    /// only while the broker still shows exactly this (review P1-2);
    /// `None` never releases.
    pub net_before: Option<i64>,
    /// `MARKET`, `LIMIT`, `SL`, `SL-M` as sent (P1-4). A MARKET order may
    /// show as LIMIT and an SL-M as SL (market price protection).
    pub pricetype: Option<&'a str>,
    /// The limit price, compared for LIMIT and SL orders when both sides
    /// carry one.
    pub price: Option<f64>,
    /// The trigger price, compared for SL and SL-M orders.
    pub trigger_price: Option<f64>,
    /// The broker's number of an order it has accepted, whose owner judges
    /// it because the order book does not show it any more. Its own row and
    /// its own trades are proof, whoever knows the number.
    pub order_id: Option<&'a str>,
    /// What its owner has counted of its fills.
    pub filled: i64,
}

impl Unconfirmed<'_> {
    /// Whether the broker's number `order_id` is this order's own.
    pub(super) fn is_order(&self, order_id: &str) -> bool {
        let own = self.order_id.map(str::trim).filter(|own| !own.is_empty());
        own == Some(order_id.trim())
    }

    fn shape(&self) -> Shape<'_> {
        Shape {
            pricetype: self.pricetype.unwrap_or_default(),
            price: self.price,
            trigger_price: self.trigger_price,
        }
    }
}

fn shape_of(r: &BookOrder) -> Shape<'_> {
    Shape {
        pricetype: &r.pricetype,
        price: Some(r.price),
        trigger_price: Some(r.trigger_price),
    }
}

/// What the book says about an unconfirmed placement.
#[derive(Debug, Clone, PartialEq)]
pub enum Found<'a> {
    Order(&'a BookOrder),
    /// Not in this read.
    Absent,
    /// Several orders fit and nothing tells them apart: never guessed.
    Ambiguous(usize),
}

/// A book row's own timestamp ([`row_time`]).
pub fn book_time(row: &Value) -> Option<DateTime<Utc>> {
    row_time(row.get("timestamp").and_then(Value::as_str)?)
}

/// Whether a book row's product says what the order was sent with. A crypto
/// broker keeps none: its adapter reports every derivative as NRML and every
/// coin as CNC, so an order sent as MIS was never found again and its
/// position never read as the owner's.
pub(super) fn product_told(exchange: &str) -> bool {
    !exchange.trim().eq_ignore_ascii_case(CRYPTO)
}

pub(super) fn same(a: &str, b: &str) -> bool {
    a.trim().eq_ignore_ascii_case(b.trim())
}

/// The side that a row names, when it names one that is known.
fn side_told(side: &str) -> Option<&'static str> {
    ["BUY", "SELL"]
        .into_iter()
        .find(|s| same(side, s) || same(side, &s[..1]))
}

/// Whether a row, of the order book or of the trade book, names another
/// contract or the other side than the order's. What it leaves out says
/// neither, and a symbol without its exchange is the broker's own word for the
/// contract, which cannot be compared. The gateway leaves the exchange out of
/// every row whose contract its contract list does not have
/// (`AppGateway::order_book_read`).
pub(super) fn names_another(
    u: &Unconfirmed<'_>,
    (symbol, exchange, side): (&str, &str, &str),
) -> bool {
    let another = |told: &str, own: &str| !told.trim().is_empty() && !same(told, own);
    another(exchange, u.exchange)
        || !exchange.trim().is_empty() && another(symbol, u.symbol)
        || side_told(side).is_some_and(|told| !same(told, u.action))
}

/// Whether every broker counts the quantities of `exchange` in units.
/// Elsewhere some count lots or contracts (Zerodha, Fyers and Rupeezy on MCX,
/// Fyers on currencies, Delta Exchange), and OpenAlgo makes units of them by
/// the contract: a row that does not name its contract may show either.
pub(super) fn in_units_everywhere(exchange: &str) -> bool {
    let units = ["NSE", "BSE", "NFO", "BFO"];
    units.iter().any(|e| same(exchange, e))
}

/// Whether two products are the same. A broker may have one word for a
/// derivative position that is carried: Nubra takes NRML and answers CNC.
fn same_product(exchange: &str, a: &str, b: &str) -> bool {
    let carried = |p: &str| same(p, "NRML") || same(p, "CNC");
    let shares = same(exchange, "NSE") || same(exchange, "BSE");
    same(a, b) || !shares && carried(a) && carried(b)
}

/// Whether a row has the order's symbol, exchange, side, quantity, product
/// and shape: it names all of them that tell one order from another. A
/// product that either leaves out is not compared.
fn same_order(u: &Unconfirmed<'_>, r: &BookOrder) -> bool {
    let named = [&r.order_id, &r.symbol, &r.exchange];
    let named = named.iter().all(|told| !told.trim().is_empty())
        && side_told(&r.action).is_some()
        && r.quantity == u.quantity;
    let sent_as = u.product.unwrap_or_default();
    let product = !product_told(u.exchange)
        || [sent_as, &r.product].iter().any(|p| p.trim().is_empty())
        || same_product(u.exchange, sent_as, &r.product);
    named && product && may_be(u, r) && same_shape(&u.shape(), &shape_of(r))
}

/// Whether nothing in a row says that it is not the order: it names no other
/// contract, side or quantity. What the row leaves out is no reason to say
/// so, and neither is its product or its price type: an adapter that finds
/// none, or a word that it does not know, may show the web's default.
fn may_be(u: &Unconfirmed<'_>, r: &BookOrder) -> bool {
    let units = !r.exchange.trim().is_empty() || in_units_everywhere(u.exchange);
    !names_another(u, (&r.symbol, &r.exchange, &r.action))
        && (r.quantity <= 0 || r.quantity == u.quantity || !units)
}

/// The row's own timestamp against the placement: `None` when it cannot be
/// read, else whether it is late enough to be it.
fn late_enough(u: &Unconfirmed<'_>, r: &BookOrder) -> Option<bool> {
    let slack = chrono::Duration::seconds(TIMESTAMP_SLACK_SECS);
    let at = book_time(&r.row)?;
    Some(u.placed_at.is_none_or(|t| at >= t - slack))
}

fn tag_of(tag: Option<&str>) -> Option<&str> {
    tag.map(str::trim).filter(|t| !t.is_empty())
}

/// Find an unconfirmed placement in one book read (P1-4).
///
/// * When the broker reports the client tag of every order
///   (`tags_reported`, its capability, never inferred from the rows) and
///   the placement carried one, only that tag matches. A row its adapter
///   tied to the tag ([`Standing::Tied`]) is the order whatever its details
///   say now; the others are compared as well.
/// * Otherwise the order's symbol, exchange, side, quantity, product and
///   shape (price type, limit and trigger prices) must match; the row must
///   not already belong to anyone (`bound`) nor carry another order's tag;
///   and its own timestamp must be readable and no more than
///   [`TIMESTAMP_SLACK_SECS`] before the placement. A row whose time
///   cannot be read is never taken: it could be any earlier order. A row
///   its adapter judged is only ever found by its tag.
pub fn find_placed<'a>(
    book: &'a [BookOrder],
    u: &Unconfirmed<'_>,
    bound: &dyn Fn(&str) -> bool,
    tags_reported: bool,
) -> Found<'a> {
    match candidates(book, u, bound, tags_reported).as_slice() {
        [] => Found::Absent,
        [one] => Found::Order(one),
        several => Found::Ambiguous(several.len()),
    }
}

/// Every row that could be the placement, by the rules of [`find_placed`].
fn candidates<'a>(
    book: &'a [BookOrder],
    u: &Unconfirmed<'_>,
    bound: &dyn Fn(&str) -> bool,
    tags_reported: bool,
) -> Vec<&'a BookOrder> {
    let tag = tag_of(u.client_tag);
    if let (Some(tag), true) = (tag, tags_reported) {
        return book
            .iter()
            .filter(|r| tag_of(r.client_tag.as_deref()) == Some(tag) && !r.order_id.is_empty())
            .filter(|r| match r.standing {
                Standing::Tied(TiedBy::Tag) => true,
                Standing::Tied(TiedBy::Details) => !bound(&r.order_id),
                _ => same_order(u, r),
            })
            .collect();
    }
    book.iter()
        .filter(|r| r.standing == Standing::Unjudged && same_order(u, r))
        .filter(|r| !bound(&r.order_id))
        // Another order's tag is never this one's.
        .filter(|r| tag_of(r.client_tag.as_deref()).is_none_or(|t| Some(t) == tag))
        .filter(|r| late_enough(u, r) == Some(true))
        .collect()
}

/// When several rows could be the placement and which one it is makes no
/// difference, the earliest of them. They are the same order in every detail,
/// so it makes none when each of them has filled completely and nothing of
/// any can still fill, or when they are just as many as the `waiting` orders
/// of the same position that look for theirs: each of those has one of them,
/// and what they come to together is the same. Rows found by a tag belong to
/// this order alone, so they are not counted against the others.
pub(super) fn either_one<'a>(
    book: &'a [BookOrder],
    u: &Unconfirmed<'_>,
    bound: &dyn Fn(&str) -> bool,
    tags_reported: bool,
    waiting: usize,
) -> Option<&'a BookOrder> {
    let rows = candidates(book, u, bound, tags_reported);
    let filled = |r: &&BookOrder| {
        matches!(r.status.trim(), "complete" | "completed" | "filled")
            && r.filled_quantity >= r.quantity
    };
    let by_tag = tags_reported && tag_of(u.client_tag).is_some();
    let same = (!by_tag && rows.len() == waiting) || rows.iter().all(filled);
    // The earliest, so that a later order is left a row it can be.
    let earliest = || rows.iter().min_by_key(|r| book_time(&r.row)).copied();
    same.then(earliest)?
}

/// Whether a row reads as refused or taken back. That is no proof that the
/// order has ended: a broker may show a refused cancel or change as the
/// order's own status. HDFC Sky, HDFC Securities, 5paisa and Nuvama do, and
/// such a row of theirs reads as open here (`TaggedOrder::still_working`).
fn withdrawn(r: &BookOrder) -> bool {
    matches!(
        r.status.trim(),
        "rejected" | "cancelled" | "canceled" | "expired"
    )
}

/// How `r` was found to be the unconfirmed order `u`.
pub(super) fn tied_by(r: &BookOrder, u: &Unconfirmed<'_>) -> TiedBy {
    match r.standing {
        Standing::Tied(by) => by,
        _ if tag_of(r.client_tag.as_deref()).is_some_and(|t| Some(t) == tag_of(u.client_tag)) => {
            TiedBy::Tag
        }
        _ => TiedBy::Details,
    }
}

/// Whether the order may be in the book, for the trader who says that it was
/// not placed. A row nobody owns counts when it names no other contract, side
/// or quantity ([`may_be`]: what it leaves out says nothing), unless it is
/// known to be another order: its adapter says so, or its tag is another than
/// the order's own. When the order's own tag is not known (the app stopped before
/// it was kept, or a stop's exit was accepted and then left the book: an
/// accepted answer keeps no tag), a row's tag proves nothing. A row whose time
/// cannot be read may be from any time, so it counts. A row with the order's
/// own tag counts whatever its details say now.
///
/// By its details, a row with a tag that was rejected, cancelled or expired
/// before any of it filled does not count: nothing of it works, whichever
/// order it is. Only a row with a tag, because the word is not that certain
/// everywhere (see `withdrawn`). The brokers whose rows show a tag give it to
/// nothing else: Zerodha (`map_status`, `zerodha/mapping.rs:122`), Kotak
/// (`map_status`, `kotak/mapping.rs:116`), the XTS members and 5paisa XTS
/// (`oa_status`, `families/xts/mapping.rs:114`), and Angel One, whose own
/// word is passed on (`map_orders`, `angel/mapping.rs:350`; its help pages
/// name executed, rejected and cancelled as the final states). A fill that
/// the order book leaves out reads as 0 too; the trade book, which the caller
/// reads next, still shows it (`Corroboration::trade_seen`).
///
/// The row with the order's own number is there whoever knows that number
/// (`bound`). Only that it was rejected or cancelled, or that a change of it
/// was refused, is what the trader is asked about: their word stands then,
/// unless more of it has filled than its owner knew.
pub fn may_be_placed(
    book: &[BookOrder],
    u: &Unconfirmed<'_>,
    bound: &dyn Fn(&str) -> bool,
) -> bool {
    let tag = tag_of(u.client_tag);
    let up_to_the_trader =
        |r: &BookOrder| (withdrawn(r) || r.change_refused) && r.filled_quantity <= u.filled;
    let looks_like_it = |r: &BookOrder| {
        !bound(&r.order_id)
            && may_be(u, r)
            && late_enough(u, r) != Some(false)
            && !(withdrawn(r)
                && r.filled_quantity == 0
                && tag_of(r.client_tag.as_deref()).is_some())
    };
    book.iter().any(|r| match r.standing {
        _ if u.is_order(&r.order_id) => !up_to_the_trader(r),
        Standing::Another => false,
        Standing::Unclear => looks_like_it(r),
        Standing::Unjudged | Standing::Tied(_) => match (tag, tag_of(r.client_tag.as_deref())) {
            (Some(own), Some(shown)) => own == shown,
            _ => looks_like_it(r),
        },
    })
}

/// Whether an order of the book that was not matched to `u` could be it, for
/// a release without the trader: one of the same contract and side that still
/// works (a changed price or quantity), or one that the trader's word would
/// not stand against either ([`may_be_placed`]). A row that is known to be
/// another order is accounted for.
fn lookalike(book: &BookSnapshot, u: &Unconfirmed<'_>) -> bool {
    let known = |id: &str| book.known_owned(id);
    let done = |r: &BookOrder| matches!(r.status.trim(), "complete" | "completed" | "filled");
    let works = |r: &BookOrder| {
        !names_another(u, (&r.symbol, &r.exchange, &r.action))
            && !done(r)
            && (u.is_order(&r.order_id) || !known(&r.order_id))
    };
    let mut rows = book.rows.iter().filter(|r| !withdrawn(r));
    rows.any(|r| works(r) || may_be_placed(std::slice::from_ref(r), u, &known))
}

/// One unconfirmed placement the book has not shown.
struct Miss {
    since: DateTime<Utc>,
    reads: u32,
    /// Live: held for the trader, with its description.
    held: Option<HeldOrder>,
    /// It was held while the order book, or its part with the order, could not
    /// be read: the first book that shows it missing is still to be told of.
    unread: bool,
}

impl Miss {
    /// Hold the order for the trader. True the first time a book says so.
    fn hold(&mut self, id: &str, u: &Unconfirmed<'_>) -> bool {
        let first = std::mem::take(&mut self.unread);
        let tag = tag_of(u.client_tag).map(str::to_string);
        if let Some(held) = &mut self.held {
            // Held before its request was answered: the tag came with the
            // answer.
            if tag.is_some() {
                held.client_tag = tag;
            }
            held.order_id = u.order_id.map(str::to_string);
            held.filled = u.filled;
            return first;
        }
        self.held = Some(HeldOrder {
            owner: String::new(),
            id: id.to_string(),
            symbol: u.symbol.to_string(),
            exchange: u.exchange.to_string(),
            action: u.action.to_string(),
            quantity: u.quantity,
            since: self.since,
            message: String::new(),
            product: u.product.map(str::to_string),
            client_tag: tag,
            placed_at: u.placed_at,
            order_id: u.order_id.map(str::to_string),
            filled: u.filled,
        });
        true
    }
}

/// Counts reads that missed an unconfirmed placement and holds Live ones
/// for the trader. Bounded by the placements still unconfirmed: owners
/// prune it every pass.
#[derive(Default)]
pub struct AbsenceTracker {
    misses: Mutex<HashMap<String, Miss>>,
}

impl AbsenceTracker {
    pub fn new() -> Self {
        Self::default()
    }

    /// Record a read without the order; true once its absence is confirmed
    /// ([`ABSENT_READS`] reads over at least [`ABSENT_SPAN_SECS`]). This is
    /// not a release decision: use [`AbsenceTracker::judge`].
    pub fn absent(&self, key: &str, now: DateTime<Utc>) -> bool {
        let mut m = self.misses.lock();
        let e = m.entry(key.to_string()).or_insert(Miss {
            since: now,
            reads: 0,
            held: None,
            unread: false,
        });
        if e.unread && e.reads == 0 {
            // No book said anything before this one.
            e.since = now;
        }
        e.reads += 1;
        e.reads >= ABSENT_READS && (now - e.since).num_seconds() >= ABSENT_SPAN_SECS
    }

    /// Record a read that missed the unconfirmed placement `u` (owner key
    /// `key`, trader-facing id `id`) and say what its owner may do:
    ///
    /// * Sandbox: [`Absence::NotPlaced`] once the absence is confirmed.
    /// * Live: never on absence alone. [`Absence::Hold`] (alert once), and
    ///   [`Absence::NotPlaced`] only after [`LIVE_RELEASE_SECS`], with no
    ///   working look-alike in the order book, no matching trade in the
    ///   trade book, and the net position still exactly what the owner had
    ///   before sending (`u.net_before`). The trade book and positions are
    ///   read only then, not on every pass. An order that filled in part is
    ///   the trader's: its fill moved the position already.
    ///
    /// Whose the book's orders are may not be known (`BookSnapshot::owned`).
    /// None of them was matched then, so one of them may be this order, and
    /// such a read releases nothing. Nor does one for which the broker did not
    /// return the orders, or the trades, of the order's exchange.
    ///
    /// The owner forgets the key once it settles the order.
    pub async fn judge(
        &self,
        key: &str,
        id: &str,
        mode: RunMode,
        book: &BookSnapshot,
        u: &Unconfirmed<'_>,
    ) -> Absence {
        let now = book.read_at;
        let unread = book.leaves_out(u.exchange);
        // One with a number of its own is looked for by that.
        let unsearched = !book.owners_known() && u.order_id.is_none() || unread;
        if unsearched && mode == RunMode::Sandbox {
            return Absence::Wait;
        }
        if !self.absent(key, now) {
            return Absence::Wait;
        }
        if mode == RunMode::Sandbox {
            return Absence::NotPlaced;
        }
        if unsearched {
            // The trader is told all the same.
            let alert = self.hold_until_read(key, id, u, (now, unread));
            return Absence::Hold { alert };
        }
        let Some(since) = self.misses.lock().get(key).map(|e| e.since) else {
            return Absence::Wait;
        };
        let long = (now - since).num_seconds() >= LIVE_RELEASE_SECS;
        if long && !lookalike(book, u) && u.net_before.is_some() && u.filled == 0 {
            // Read without holding the lock (a network read), and only now.
            let corr = book.corroboration().await;
            let net_now = corr
                .as_ref()
                .and_then(|c| c.net(u.symbol, u.exchange, u.product));
            let traded = corr.as_ref().map(|c| {
                c.trades_left_out(u.exchange) || c.trade_seen(u, &|oid: &str| book.known_owned(oid))
            });
            if traded == Some(false) && net_now.is_some() && net_now == u.net_before {
                tracing::warn!(
                    "Unconfirmed {} {} {} on {}: absent for {} s, no matching trade, position as before sending; released as not placed",
                    u.action,
                    u.quantity,
                    u.symbol,
                    u.exchange,
                    (now - since).num_seconds()
                );
                return Absence::NotPlaced;
            }
        }
        match self.misses.lock().get_mut(key) {
            Some(e) => Absence::Hold {
                alert: e.hold(id, u),
            },
            None => Absence::Wait,
        }
    }

    /// Hold a Live order for the trader: a read at `now` shows several that
    /// could be it. True the first time. Such a read did not miss the order,
    /// so an absence begins anew after it.
    pub fn hold(&self, key: &str, id: &str, u: &Unconfirmed<'_>, now: DateTime<Utc>) -> bool {
        self.hold_until_read(key, id, u, (now, false))
    }

    /// The same for a read that could not show the order. `unread`: because
    /// its part of the book was not returned, which is what the trader is
    /// told; they are told again once a whole book does not show it.
    fn hold_until_read(
        &self,
        key: &str,
        id: &str,
        u: &Unconfirmed<'_>,
        (now, unread): (DateTime<Utc>, bool),
    ) -> bool {
        let mut m = self.misses.lock();
        let e = m.entry(key.to_string()).or_insert(Miss {
            since: now,
            reads: 0,
            held: None,
            unread: false,
        });
        let first = e.held.is_none();
        let again = e.unread;
        (e.since, e.reads) = (now, 0);
        let alert = e.hold(id, u);
        if !unread {
            return alert;
        }
        e.unread = first || again;
        first
    }

    /// Hold a Live order, whose key is its trader-facing id too, for the
    /// trader while the order book cannot be read. True the first time. No
    /// read missed it yet, so its absence begins with the first that does,
    /// and the trader is told again when that is confirmed.
    pub fn hold_unread(&self, key: &str, u: &Unconfirmed<'_>, now: DateTime<Utc>) -> bool {
        let mut m = self.misses.lock();
        let e = m.entry(key.to_string()).or_insert(Miss {
            since: now,
            reads: 0,
            held: None,
            unread: false,
        });
        if e.held.is_some() {
            return false;
        }
        e.hold(key, u);
        e.unread = true;
        true
    }

    /// Describe a held order (after the owner raised its alert).
    pub fn describe(&self, key: &str, message: &str) {
        if let Some(h) = self
            .misses
            .lock()
            .get_mut(key)
            .and_then(|e| e.held.as_mut())
        {
            h.message = message.to_string();
        }
    }

    /// The orders held for the trader.
    pub fn held(&self) -> Vec<HeldOrder> {
        let mut v: Vec<HeldOrder> = self
            .misses
            .lock()
            .values()
            .filter_map(|e| e.held.clone())
            .collect();
        v.sort_by(|a, b| a.since.cmp(&b.since).then_with(|| a.id.cmp(&b.id)));
        v
    }

    /// Keep only the keys `keep` accepts (an owner pruning entries whose
    /// orders are gone).
    pub fn retain_by(&self, keep: impl Fn(&str) -> bool) {
        self.misses.lock().retain(|k, _| keep(k));
    }

    /// The owner key of the held order with this trader-facing id.
    pub fn held_key(&self, id: &str) -> Option<String> {
        self.misses
            .lock()
            .iter()
            .find(|(_, e)| e.held.as_ref().is_some_and(|h| h.id == id))
            .map(|(k, _)| k.clone())
    }

    /// The order was seen (or settled): start over.
    pub fn forget(&self, key: &str) {
        self.misses.lock().remove(key);
    }

    /// Keep only the keys still unconfirmed.
    pub fn retain(&self, live: &HashSet<String>) {
        self.misses.lock().retain(|k, _| live.contains(k));
    }

    /// As `retain`, for the keys of one scope (one destination's pass)
    /// only: keys starting with `scope` and not in `live` go.
    pub fn retain_scope(&self, scope: &str, live: &HashSet<String>) {
        self.misses
            .lock()
            .retain(|k, _| !k.starts_with(scope) || live.contains(k));
    }

    pub fn len(&self) -> usize {
        self.misses.lock().len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}
