//! What the trader is told about a leg's stop or Close: a message on every
//! page, on the alert channels and on the Health page (`StopNotice` on the
//! event bus; the monitor knows none of the three). Each cause is told once,
//! never once per price, and one word follows when it is over.

use super::blind::what_to_check;
use super::closing::ANSWER_WAIT_MS;
use super::exits::protected_side;
use super::guard::{subject_of, Guard};
use super::rest::{without_a_book, Rest};
use super::{child_key, ChildState, ExitAttempt, ExitChild, Gen, Inner, LegExit, LegPosition};
use super::{MonitorAlert, RiskMonitor, SentBy};
use crate::brokers::setup_guide::display_name;
use crate::events::StopNotice;
use crate::scalping::store::{ExitLeg, SlState, MODE_LIVE};
use crate::scalping::unconfirmed::REMOVE_IT_FIRST;
use chrono::{DateTime, Utc};
use std::sync::Arc;

/// How long an exit order may be without an answer, or without a fill while
/// the price stays beyond the stop, before the trader is told.
const LATE_MS: i64 = 10_000;
/// Different refusals of one leg told before a fill or a changed stop.
const CAUSES_TOLD: usize = 3;
/// The longest part of a broker's own words that is passed on.
const REASON_CHARS: usize = 300;

/// Alerts about one hit of a stop, by the first word of their reason: told
/// again at a later hit, after a fill and for a changed stop.
pub(super) const PER_HIT: &[&str] = &[
    "refused",
    "unknown_position",
    "too_many_orders",
    "owner",
    "persist",
];
/// Alerts about an order the broker gave no definite answer to.
const UNANSWERED: &[&str] = &[
    "no_answer",
    "held",
    "unread",
    "ambiguous",
    "close_unconfirmed",
    "again",
];

/// Alerts about one order, named by its key: one of the page without an
/// answer, or one whose cancel or change was refused.
const OF_AN_ORDER: &[&str] = &[
    "page_order",
    "page_unread",
    "page_late",
    "page_hit",
    "page_again 0",
    "page_again 1",
    "page_again 2",
    "change",
];

/// Something the trader is to be told about the leg `key`, once per `reason`.
pub(super) struct Alert {
    pub(super) key: String,
    pub(super) reason: String,
    pub(super) text: String,
    /// How the text says the position stands beside its orders, with the side
    /// of the one they were for (`rest`).
    pub(super) leaves: Option<(i64, Rest)>,
}

impl Alert {
    pub(super) fn new(key: &str, reason: impl Into<String>, text: impl Into<String>) -> Self {
        Self {
            key: key.to_string(),
            reason: reason.into(),
            text: text.into(),
            leaves: None,
        }
    }

    /// The text says that the position, which `was` on that side, stands like
    /// `rest`.
    pub(super) fn leaves(mut self, was: i64, rest: Rest) -> Self {
        self.leaves = Some((was, rest));
        self
    }
}

/// The notice about the leg `key` (`slkey`).
pub(super) fn notice(key: &str, text: String, needs_trader: bool) -> StopNotice {
    let mut parts = key.splitn(3, ':').map(str::to_string);
    let mut next = || parts.next().unwrap_or_default();
    let (mode, exchange, rest) = (next(), next(), next());
    let (symbol, product) = rest.rsplit_once(':').unwrap_or_default();
    StopNotice {
        mode,
        exchange,
        symbol: symbol.to_string(),
        product: product.to_string(),
        text,
        needs_trader,
    }
}

/// What a message about an order of `by` begins with.
pub(super) fn subject(key: &str, by: SentBy) -> String {
    on_leg(begins(by), key)
}

/// `what` about the contract of the leg `key`.
pub(super) fn on_leg(what: &str, key: &str) -> String {
    let leg = notice(key, String::new(), true);
    format!("{} {} {}", what, leg.symbol, leg.exchange)
}

/// Whose order a message is about, before the contract's name. An exit is that
/// of a stop or of a target (`Inner::subject`).
pub(super) fn begins(by: SentBy) -> &'static str {
    match by {
        SentBy::Stop => "Scalping exit for",
        SentBy::Close => "Your scalping Close of",
        SentBy::Entry => "Your scalping order for",
    }
}

/// The other end of the leg's orders.
pub(super) fn taker(key: &str) -> &'static str {
    if key.starts_with(MODE_LIVE) {
        "the broker"
    } else {
        "the sandbox"
    }
}

/// A reason in somebody else's words, to go inside a sentence.
pub(super) fn quoted(why: &str) -> String {
    let why = why.trim().trim_end_matches('.');
    why.chars().take(REASON_CHARS).collect()
}

/// The names of `orders` as the order book shows them.
pub(super) fn named<'a>(orders: impl Iterator<Item = &'a ExitChild>) -> String {
    let ids: Vec<&str> = orders.filter_map(|c| c.order_id.as_deref()).collect();
    match ids.as_slice() {
        [one] => format!("order {}", one),
        ids => format!("orders {}", ids.join(", ")),
    }
}

/// The order as a sentence names it: by its number, or by what it was for
/// while it has none.
pub(super) fn order_words(c: &ExitChild) -> String {
    match (c.order_id.as_deref(), c.by) {
        (Some(id), _) => format!("order {}", id),
        (None, SentBy::Stop) => format!("the exit of {}", c.qty),
        (None, SentBy::Close) => format!("your Close of {}", c.qty),
        (None, SentBy::Entry) => format!("your {} of {}", c.action, c.qty),
    }
}

/// `words` at the beginning of a sentence.
pub(super) fn sentence(words: &str) -> String {
    let mut chars = words.chars();
    let first = chars.next().map(|c| c.to_uppercase().to_string());
    first.unwrap_or_default() + chars.as_str()
}

pub(super) fn late(c: &ExitChild, now: DateTime<Utc>) -> bool {
    (now - c.placed_at).num_milliseconds() >= LATE_MS
}

/// The order `c` of `a` may take from the position, which is on `side`. While
/// nobody knows the side (0), any order may.
pub(super) fn may_take(a: &ExitAttempt, c: &ExitChild, side: i64) -> bool {
    c.signed(side) < 0 || (side == 0 && a.net0_unknown)
}

impl Inner {
    /// Forget that alerts of these kinds were raised for the leg, so that
    /// they can be raised again. Answers whether there was one.
    pub(super) fn forget_told(&mut self, key: &str, kinds: &[&str]) -> bool {
        let before = self.alerted.len();
        self.alerted.retain(|told| match told.split_once('|') {
            Some((leg, reason)) if leg == key => {
                !kinds.contains(&reason.split(' ').next().unwrap_or_default())
            }
            _ => true,
        });
        self.alerted.len() < before
    }

    pub(super) fn raised(&self, key: &str, reason: &str) -> bool {
        self.alerted.contains(&format!("{}|{}", key, reason))
    }

    /// Whether an alert of one of these kinds was raised for the leg.
    fn was_told(&self, key: &str, kinds: &[&str]) -> bool {
        self.alerted.iter().any(|told| {
            told.split_once('|').is_some_and(|(leg, reason)| {
                leg == key && kinds.contains(&reason.split(' ').next().unwrap_or_default())
            })
        })
    }

    /// The stop is hit and an order that takes from its position, placed a
    /// while ago, has not filled: no second one is sent beside it, and the
    /// trader is told once per order (a market order can rest as a limit
    /// order at some brokers), and once more when they have bought again
    /// since: it may hold another position up now.
    pub(super) fn exit_rests(&self, key: &str, sl: &SlState, now: DateTime<Utc>) -> Option<Alert> {
        let a = &self
            .attempts
            .get(key)
            .filter(|_| self.covered(key, sl))?
            .attempt;
        let resting = || {
            let taking = a.taking(protected_side(sl));
            // One behind a refused cancel is told of on its own (`held_back`).
            let open = |c: &&ExitChild| c.state == ChildState::Working && !c.change_refused;
            taking.filter(move |c| open(c) && late(c, now))
        };
        let first = resting().next()?;
        let reason = resting_reason(a, protected_side(sl), first);
        if self.raised(key, &reason) {
            return None;
        }
        let open: i64 = resting().map(ExitChild::open_qty).sum();
        let them = if resting().count() == 1 { "it" } else { "them" };
        let what = match first.by {
            SentBy::Close => "your Close",
            SentBy::Entry => "your order",
            SentBy::Stop => "its exit",
        };
        let level = self.level_reached(key, sl);
        let message = if self.is_blind(&sl.mode) {
            format!(
                "{}: the price is beyond {}, but the order book cannot be read, so OpenAlgo does not know whether {} has filled: {} for {}. No second order is sent while it may still fill. {}",
                subject_of(key, sl), level, what, named(resting()), open, what_to_check(key)
            )
        } else {
            format!(
                "{}: the price is beyond {} and {} has not filled yet: {} for {}. No second order is sent while it may still fill. Check the order book. If you cancel {} there, the exit is {}.",
                subject_of(key, sl), level, what, named(resting()), open, them, Guard::of_reached(sl).tried_again()
            )
        };
        let side = protected_side(sl);
        Some(Alert::new(key, reason, message).leaves(side, Rest::nothing(side)))
    }

    /// The side of the position of a leg (1 long, -1 short) that its orders `a`
    /// are for: what its stop protects, else what they left. When the position
    /// before them is not known, the side the position book shows; 0 when that
    /// says nothing either.
    pub(super) fn held_side(&self, key: &str, a: &ExitAttempt) -> i64 {
        if let Some(stop) = self.with_a_level(key) {
            return protected_side(&stop.sl);
        }
        let leg = self.attempts.get(key).filter(|_| a.net0_unknown);
        let shown = leg.and_then(|e| self.reads.shown(&e.leg));
        shown.map_or_else(|| a.side(), i64::signum)
    }

    /// The page's orders of a leg that have no definite answer, each with its
    /// key and whether it may have closed the position, or a part of it, as any
    /// may while nobody knows what was held.
    fn page_unanswered<'a>(
        &self,
        key: &'a str,
        a: &'a ExitAttempt,
    ) -> impl Iterator<Item = (String, &'a ExitChild, bool)> {
        let side = self.held_side(key, a);
        let each = a.children.iter().enumerate();
        each.filter(|(_, c)| c.by == SentBy::Entry && c.state == ChildState::Unconfirmed)
            .map(move |(i, c)| (child_key(key, &a.id, i), c, may_take(a, c, side)))
    }

    /// An order of the page is without an answer for a while. It holds back a
    /// Close and the stop when it may have closed the position. One that may
    /// have added to it is told of later, when the order book does not show it
    /// (`RiskMonitor::tell_held`), unless that cannot be read.
    fn page_order_late(&self, key: &str, a: &ExitAttempt, now: DateTime<Utc>) -> Option<Alert> {
        let blind = self.is_blind(mode_of(key));
        let mut waiting = self.page_unanswered(key, a);
        let (akey, c, takes) = waiting.find(|(_, c, takes)| late(c, now) && (*takes || blind))?;
        let was = self.side_beside(key, c);
        let rest = self.rest(key, was, now);
        let what = if !takes {
            let levels = c.levels.map_or(String::new(), |l| {
                format!(", and its {} not set until it is found", l.words().0)
            });
            format!("It may have filled{}.{}", levels, rest.says())
        } else if rest.is_nothing() && !rest.is_turned() {
            "It may have closed the position or a part of it, so no Close, no stop and no target sends anything beside it.".to_string()
        } else if rest.is_a_part() {
            format!(
                "It may have closed {} of the position, so that part is not sent again.{}",
                c.open_qty(),
                rest.says()
            )
        } else {
            format!("It may have filled.{}", rest.says())
        };
        let next = if !blind {
            "Check the order book. Wait for the next message before you close anything yourself."
                .to_string()
        } else if takes || !key.starts_with(MODE_LIVE) {
            without_a_book(key, &rest)
        } else {
            "The order book cannot be read. Check the order in your broker's app.".to_string()
        };
        let message = format!(
            "{}: no answer from {} yet for {}. {} {}",
            subject(key, SentBy::Entry),
            taker(key),
            order_words(c),
            what,
            next
        );
        Some(Alert::new(key, format!("page_late {}", akey), message).leaves(was, rest))
    }

    /// What the trader is to be told of orders the broker has not answered for
    /// a while. Not when the same order was told of already.
    pub(super) fn unanswered(&self, now: DateTime<Utc>) -> Vec<Alert> {
        let legs = || self.attempts.iter();
        let of_the_page = legs()
            .filter_map(|(key, e)| self.page_order_late(key, &e.attempt, now))
            .filter(|alert| !self.raised(&alert.key, &alert.reason));
        let exits = legs().filter_map(|(key, e)| self.exit_late(key, &e.attempt, now));
        of_the_page.chain(exits).collect()
    }

    /// Exit orders of the leg are without an answer for a while: told once,
    /// until all of them are answered (`RiskMonitor::tell_answered`).
    fn exit_late(&self, key: &str, a: &ExitAttempt, now: DateTime<Utc>) -> Option<Alert> {
        let lost = |(_, c): &(usize, &ExitChild)| {
            c.state == ChildState::Unconfirmed && c.by != SentBy::Entry && late(c, now)
        };
        let orders: Vec<_> = a.children.iter().enumerate().filter(lost).collect();
        let (_, first) = orders.first()?;
        let n = orders.len();
        if self.was_told(key, UNANSWERED) {
            return None;
        }
        let message = format!(
            "{}: no answer from {} yet for {} {} of this exit. Check the order book. Wait for the next message before you close anything yourself.",
            self.subject(key, first.by), taker(key), n, if n == 1 { "order" } else { "orders" }
        );
        // Which orders it is about, for the word at their end.
        let each = orders.iter().map(|(i, _)| child_key(key, &a.id, *i));
        let reason = format!("no_answer {}", each.collect::<Vec<_>>().join(" "));
        Some(Alert::new(key, reason, message))
    }

    /// The exits of the leg that the trader was told have no answer, by the
    /// names in what was raised of them; all of its exits when it names none.
    fn told_unanswered<'a>(&self, key: &str, a: &'a ExitAttempt) -> Vec<&'a ExitChild> {
        let told = self.alerted.iter().filter_map(|told| told.split_once('|'));
        let reasons = told
            .filter(|(leg, _)| *leg == key)
            .map(|(_, reason)| reason);
        let names: Vec<&str> = reasons.flat_map(|reason| reason.split(' ')).collect();
        let named = |i: usize| names.contains(&child_key(key, &a.id, i).as_str());
        let exits = || a.children.iter().enumerate();
        let exits = || exits().filter(|(_, c)| c.by != SentBy::Entry);
        let those: Vec<_> = exits().filter(|(i, _)| named(*i)).map(|(_, c)| c).collect();
        if those.is_empty() {
            exits().map(|(_, c)| c).collect()
        } else {
            those
        }
    }

    /// What the trader is told of an exit order of `by` that was refused, or
    /// could not be sent: `what` happened. `seen`: the position book has just
    /// shown the position.
    pub(super) fn not_closed(&self, key: &str, by: SentBy, what: &str, seen: bool) -> String {
        let next = match (by, self.guard(key)) {
            (SentBy::Close, _) => "Press Close again if you want to be out.".to_string(),
            (_, None) => "No stop and no target is set for it any more: close it yourself if you want to be out.".to_string(),
            (_, Some(guard)) => {
                let there = if key.starts_with(MODE_LIVE) {
                    "in your broker's app"
                } else {
                    "yourself"
                };
                format!(
                    "The exit is {}. If you close the position {}, remove the {} here first.",
                    guard.tried_again(), there, guard.noun()
                )
            }
        };
        let open = if seen {
            "The position is still open."
        } else {
            "Check whether the position is still open."
        };
        let subject = self.subject(key, by);
        format!("{}: {}. {} {}", subject, quoted(what), open, next)
    }

    /// The order the stop of a leg waits for (`RiskMonitor::waits_for`).
    pub(super) fn waits_for(&self, key: &str, now: DateTime<Utc>) -> Option<String> {
        let sl = &self.with_a_level(key)?.sl;
        let sent = self.attempts.get(key).filter(|_| self.covered(key, sl))?;
        let mut taking = sent.attempt.taking(protected_side(sl));
        taking.find(|c| late(c, now)).map(order_words)
    }

    /// The stop is hit while an order of the page that may have closed the
    /// position has no answer: that quantity is not sent beside it, and the
    /// trader is told once per order. Not in the first seconds, when the
    /// answer is just on its way.
    pub(super) fn page_order_unanswered(&self, key: &str, now: DateTime<Utc>) -> Option<Alert> {
        let e = self.attempts.get(key)?;
        let a = &e.attempt;
        let on_its_way = |akey: &str, c: &ExitChild| {
            self.on_their_way.contains(akey)
                && (now - c.placed_at).num_milliseconds() < ANSWER_WAIT_MS
        };
        let mut waiting = self.page_unanswered(key, a);
        let (akey, c, _) = waiting.find(|(akey, c, takes)| *takes && !on_its_way(akey, c))?;
        let side = self.held_side(key, a);
        let rest = self.rest(key, side, now);
        let message = self.reached_beside(key, e, (side, &order_words(c)), &rest);
        let alert = Alert::new(key, format!("page_hit {}", akey), message);
        Some(alert.leaves(side, rest))
    }

    /// The stop or the target of a leg was reached beside its `order`, which
    /// nobody has confirmed and which may have closed the position on the side
    /// it `was`; that stands like `rest`.
    pub(super) fn reached_beside(
        &self,
        key: &str,
        e: &LegExit,
        (was, order): (i64, &str),
        rest: &Rest,
    ) -> String {
        let stop = self.states.get(key);
        let level = stop.map_or("its level", |l| self.level_reached(key, &l.sl));
        format!(
            "{}: {} was reached, but {} has not confirmed {}, so that quantity is not sent again.{} {}",
            self.subject(key, SentBy::Stop),
            level,
            taker(key),
            order,
            rest.says(),
            self.next_step(key, &e.leg, was, rest)
        )
    }
}

/// The reason of the alerts about the order `c` that holds back what is sent
/// for a position on `side`. The page's orders for that side so far are in it:
/// after another one the trader is told once more, as the first alert may have
/// come while nothing was held.
pub(super) fn resting_reason(a: &ExitAttempt, side: i64, c: &ExitChild) -> String {
    let id = c.order_id.as_deref().unwrap_or_default();
    format!("resting {} {}", id, a.entries(side))
}

/// The mode of the leg `key`.
fn mode_of(key: &str) -> &str {
    key.split(':').next().unwrap_or_default()
}

/// What is said of an exit of the position of `leg` that sent the smaller of
/// the two sizes its broker states (`LegPosition::AtLeast`): nobody can say
/// that it is closed. The trader closes the rest at the broker, and the stop
/// must not send for it as well.
pub(super) fn more_may_be_open(leg: &ExitLeg) -> String {
    let broker = display_name(&leg.owner.broker);
    format!(
        "{broker}'s two position lists show different sizes for this position, so more of it may still be open. Check it in {broker}'s app and close there what is still open. {REMOVE_IT_FIRST}"
    )
}

/// More is held than the exit orders under way, or just filled, were for:
/// that part waits until they have ended and the position book has caught up,
/// which the trader cannot see. `sl`: the stop, or the target, that was hit.
pub(super) fn waiting_part(
    (key, sl): (&str, &SlState),
    a: &ExitAttempt,
    waiting: i64,
    (held, now): (LegPosition, DateTime<Utc>),
) -> Option<Alert> {
    if waiting <= 0 {
        return None;
    }
    let net = held.shown().unwrap_or_default();
    // Without the position before the orders nobody can say what was added.
    let is_known = a.expected().is_some();
    let added = if is_known {
        net.abs() - a.most(net.signum())
    } else {
        0
    };
    let ended = a.settled_at.filter(|_| a.ended());
    let guard = Guard::of_reached(sl);
    let what = if added > 0 {
        format!(
            "the position is now {}, {} more than its exit is for. The {} closes the added {}",
            held.amount(),
            added,
            guard.noun(),
            added
        )
    } else if ended.is_some_and(|t| (now - t).num_milliseconds() >= LATE_MS) {
        format!(
            "its exit has filled, but the position book still shows {}. {}",
            held.amount(),
            if is_known {
                format!(
                    "If you added to the position, the {} closes that part",
                    guard.noun()
                )
            } else {
                format!("If that is still open, the {} closes it", guard.noun())
            }
        )
    } else {
        return None;
    };
    let message = format!(
        "{}: {} about half a minute after that exit has ended, if the price is still beyond {}.",
        subject_of(key, sl),
        what,
        guard.either()
    );
    Some(Alert::new(key, format!("added {}", a.id), message))
}

impl RiskMonitor {
    /// Send trader notices here (set once, by the app).
    pub fn set_alert_sink(&self, sink: MonitorAlert) {
        let _ = self.alert.set(sink);
    }

    pub(super) fn tell(&self, notice: StopNotice) {
        if notice.needs_trader {
            tracing::error!("{}", notice.text);
        } else if !notice.is_quiet() {
            tracing::info!("{}", notice.text);
        }
        if let Some(tell) = self.alert.get() {
            tell(notice);
        }
    }

    /// Raise a trader alert once per leg and reason.
    pub(super) fn alert_once(&self, key: &str, reason: &str, message: String) {
        self.raise([Alert::new(key, reason, message)]);
    }

    /// Raise each of these alerts, unless it was raised before.
    pub(super) fn raise(&self, alerts: impl IntoIterator<Item = Alert>) {
        for alert in alerts {
            let is_new = self.inner.lock().notes(&alert);
            if is_new {
                self.tell(notice(&alert.key, alert.text, true));
            }
        }
    }

    /// Tell the trader something about every stop: a problem, or that it is
    /// over.
    pub(super) fn tell_of_all(&self, message: &str, needs_trader: bool) {
        self.tell(StopNotice {
            text: message.to_string(),
            needs_trader,
            ..StopNotice::default()
        });
    }

    /// The position of a leg is closed. Said when the trader was alerted
    /// about it since the start (`alerted`); an alert from before it, which
    /// the Health page still lists, ends without a word.
    pub(super) fn tell_closed(&self, key: &str, alerted: bool) {
        let mut over = notice(key, String::new(), false);
        if alerted {
            over.text = format!(
                "{}: the position is closed. Nothing more is sent for it.",
                on_leg("Scalping position in", key)
            );
        }
        self.tell(over);
    }

    /// Forget that the trader was told of the order `akey` itself, not of an
    /// exit without an answer (`tell_answered`). Answers whether they were.
    pub(super) fn forget_order_told(&self, key: &str, akey: &str) -> bool {
        let mut inner = self.inner.lock();
        let before = inner.alerted.len();
        for kind in OF_AN_ORDER {
            inner.alerted.remove(&format!("{}|{} {}", key, kind, akey));
        }
        inner.alerted.len() < before
    }

    /// The order `akey` of `by`, told of as held for the trader, is settled:
    /// `how`, in whole sentences.
    pub(super) fn tell_order_over(&self, key: &str, (by, akey): (SentBy, &str), how: &str) {
        if self.forget_order_told(key, akey) {
            self.tell_over(key, by, how);
        }
    }

    /// What the trader was told of an order of `by` is over: `how`, in whole
    /// sentences.
    pub(super) fn tell_over(&self, key: &str, by: SentBy, how: &str) {
        let subject = {
            let mut inner = self.inner.lock();
            inner.troubled.remove(key);
            inner.subject(key, by)
        };
        self.tell(notice(key, format!("{}: {}", subject, how), false));
    }

    /// An exit did not get through: told once per `cause`, and at most
    /// `CAUSES_TOLD` of them until a fill or a changed stop. Numbers do not
    /// make another cause (a broker's text can carry the time or the price).
    fn tell_cause(&self, key: &str, cause: &str, message: String) {
        let numberless = |c: &char| !c.is_ascii_digit();
        let cause: String = cause.chars().filter(numberless).take(120).collect();
        let reason = format!("refused {}", cause.trim().to_lowercase());
        let mine = format!("{}|refused ", key);
        let told = {
            let inner = self.inner.lock();
            let causes = inner.alerted.iter().filter(|a| a.starts_with(&mine));
            causes.count()
        };
        if told < CAUSES_TOLD {
            self.alert_once(key, &reason, message);
        }
    }

    /// An exit order of `by` was refused, or could not be sent: `what`
    /// happened, for `cause`, just after the position book showed the position.
    pub(super) fn tell_not_closed(&self, key: &str, by: SentBy, cause: &str, what: &str) {
        let message = self.inner.lock().not_closed(key, by, what, true);
        self.tell_cause(key, cause, message);
    }

    /// The same when nobody has looked at the position since: it may have been
    /// closed elsewhere, which is why some of them are refused.
    pub(super) fn tell_not_through(&self, key: &str, by: SentBy, cause: &str, what: &str) {
        let message = self.inner.lock().not_closed(key, by, what, false);
        self.tell_cause(key, cause, message);
    }

    /// The stop or the target `sl` was hit and the position book could not be
    /// read: whether the position is still open is not known.
    pub(super) fn tell_book_unread(&self, key: &str, sl: &SlState, why: &str) {
        let message = format!(
            "{}: the position book could not be read, so no exit was sent: {}. The position may still be open. The exit is {}. Check the position yourself.",
            subject_of(key, sl),
            quoted(why),
            Guard::of_reached(sl).tried_again()
        );
        self.tell_cause(key, why, message);
    }

    /// The broker refused a Close after the trader was told that it had no
    /// answer: whoever pressed it may not be looking at the page any more.
    pub(super) fn tell_late_refusal(&self, key: &str, why: &str) {
        if self.inner.lock().troubled.contains(key) {
            let what = format!("{} refused it: {}", taker(key), why);
            self.tell_not_through(key, SentBy::Close, why, &what);
        }
    }

    /// What the stop of the leg `key` waits for before it sends anything: an
    /// order placed a while ago that may still close the position. None while
    /// it acts at its price.
    pub fn waits_for(&self, key: &str) -> Option<String> {
        let now = self.clock.now();
        self.inner.lock().waits_for(key, now)
    }

    /// The look at every second: who is signed in first, while an order is
    /// open, as what is said of a position depends on it.
    pub(super) async fn look_at_unanswered(self: Arc<Self>) {
        let is_open = |e: &LegExit| !e.attempt.ended();
        let any_open = self.inner.lock().attempts.values().any(is_open);
        if any_open {
            self.ask_who().await;
        }
        self.tell_unanswered();
    }

    /// Tell the trader of orders the broker has not answered for a while, not
    /// when the same order was told of already, and of what is left of a
    /// position when that has changed since they were told. Done every second
    /// and after each pass, so also while the order book cannot be read.
    pub(super) fn tell_unanswered(&self) {
        let now = self.clock.now();
        let late = self.inner.lock().unanswered(now);
        self.raise(late);
        let changed = self.inner.lock().rest_changed(now);
        self.raise(changed);
    }

    /// Once no order of the leg is without a definite answer any more: if
    /// the trader was told of one, how it ended. A refusal and a closed
    /// position have messages of their own.
    pub(super) fn tell_answered(&self, key: &str) {
        let now = self.clock.now();
        let said = {
            let mut inner = self.inner.lock();
            let Some(e) = inner.attempts.get(key) else {
                inner.forget_told(key, UNANSWERED);
                return;
            };
            let a = &e.attempt;
            if !inner.was_told(key, UNANSWERED) || self.unsettled(key, a).is_some() {
                return;
            }
            // Another exit of the leg says nothing of those without an answer.
            let those = inner.told_unanswered(key, a);
            let by = those.last().map_or(SentBy::Stop, |c| c.by);
            let filled: i64 = those.iter().map(|c| c.filled.max(0)).sum();
            let how = if those.iter().any(|c| !c.terminal()) {
                let open = those.iter().filter(|c| c.open_qty() > 0);
                let named = named(open.copied());
                Some(format!("{} has confirmed it as {}.", taker(key), named))
            } else if filled > 0 {
                (a.expected() != Some(0))
                    .then(|| format!("the order was found: {} filled.", filled))
            } else if those.iter().any(|c| c.order_id.is_some()) {
                None
            } else {
                let side = inner.held_side(key, a);
                let left = inner.left_after(key, side, now);
                Some(format!(
                    "the order without an answer was not placed.{}",
                    left
                ))
            };
            inner.forget_told(key, UNANSWERED);
            how.map(|how| (by, how))
        };
        if let Some((by, how)) = said {
            self.tell_over(key, by, &how);
        }
    }

    /// The answer to an order was a refusal, which has a message of its own.
    /// Had the trader been told that there was no answer yet, it is said
    /// even when the same refusal was told before: they wait for it.
    pub(super) fn refused_after_all(&self, key: &str) {
        let mut inner = self.inner.lock();
        if inner.forget_told(key, UNANSWERED) {
            inner.forget_told(key, &["refused"]);
        }
    }

    /// The exit order of the leg that waits for a definite answer, or is
    /// held for the trader without one.
    pub(super) fn unsettled<'a>(&self, key: &str, a: &'a ExitAttempt) -> Option<&'a ExitChild> {
        let mut each = a.children.iter().enumerate();
        let open = |i: usize, c: &ExitChild| {
            let held = || self.absence.held_key(&child_key(key, &a.id, i)).is_some();
            c.state == ChildState::Unconfirmed || (!c.change_refused && held())
        };
        each.find(|(i, c)| c.by != SentBy::Entry && !c.terminal() && open(*i, c))
            .map(|(_, c)| c)
    }

    /// A stop saved after an exit order that is now held for the trader does
    /// not fire until that order is settled: said once per saved stop. One with
    /// neither level fires at no price.
    pub(super) fn held_back(&self, inner: &Inner, key: &str, sl: &SlState) -> Option<Alert> {
        Guard::of(sl)?;
        let gen = (sl.id, sl.version);
        let e = inner.attempts.get(key).filter(|_| inner.covered(key, sl))?;
        let reason = format!("held_back {}", gen.1);
        // Its own exit: the held order's alert says so.
        if e.attempt.stop == Some(gen) || inner.raised(key, &reason) {
            return None;
        }
        // The sandbox holds no list of such orders: only the alert knows.
        let unclear = inner.raised(key, "ambiguous");
        let held = |i: usize, c: &ExitChild| {
            let id = child_key(key, &e.attempt.id, i);
            (unclear && c.state == ChildState::Unconfirmed) || self.absence.held_key(&id).is_some()
        };
        let mut each = e.attempt.children.iter().enumerate();
        let (_, order) = each.find(|(i, c)| !c.terminal() && held(*i, c))?;
        let message = match order.order_id.as_deref().filter(|_| order.change_refused) {
            Some(id) => format!(
                "{}: no exit is sent for this position until order {} is settled. The broker refused a cancel or a change of that order, and it may still close the position. Check it at your broker. If it has ended, mark it as not placed on the Health page. Until then, watch this position yourself.",
                subject_of(key, sl), id
            ),
            None => format!(
                "{}: no exit is sent for this position until an earlier order is settled. There was no clear answer to an order of {} for this contract, and it may still fill. Check the order book. Until it is settled, watch this position yourself.",
                subject_of(key, sl), order.qty
            ),
        };
        let side = protected_side(sl);
        Some(Alert::new(key, reason, message).leaves(side, Rest::nothing(side)))
    }

    /// The stop `sl` is reached beside orders that nobody has confirmed: what
    /// the trader is told, by the position book as it was read last.
    pub(super) fn reached(
        &self,
        inner: &Inner,
        key: &str,
        sl: &SlState,
        now: DateTime<Utc>,
    ) -> Vec<Alert> {
        let alerts = [
            inner.close_unanswered(key, sl, now),
            inner.page_order_unanswered(key, now),
            self.held_back(inner, key, sl),
        ];
        alerts.into_iter().flatten().collect()
    }

    /// The same of the stop `gen`, which has just read the position book to
    /// decide its exit, and noted who is signed in (`exit_blocked`).
    pub(super) fn tell_reached(&self, key: &str, gen: Gen, sl: &SlState) {
        let now = self.clock.now();
        let alerts = {
            let inner = self.inner.lock();
            if inner.states.get(key).is_none_or(|l| l.gen != gen) {
                return;
            }
            self.reached(&inner, key, sl, now)
        };
        self.raise(alerts);
    }

    /// Say it of every stop at once (after a stop was saved).
    pub(super) fn tell_held_back(&self) {
        let alerts: Vec<Alert> = {
            let inner = self.inner.lock();
            let legs = inner.states.iter();
            legs.filter_map(|(key, l)| self.held_back(&inner, key, &l.sl))
                .collect()
        };
        self.raise(alerts);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scalping::monitor::held_orders::held_kind;
    use crate::scalping::monitor::slkey;

    /// Once a held order is settled the trader is told, and can be told of
    /// another one: every kind of alert about it is in the list that is
    /// forgotten then.
    #[test]
    fn every_alert_of_a_held_order_ends_with_it() {
        for unread in [false, true] {
            assert!(OF_AN_ORDER.contains(&held_kind(SentBy::Entry, unread)));
            for by in [SentBy::Stop, SentBy::Close] {
                assert!(UNANSWERED.contains(&held_kind(by, unread)));
            }
        }
    }

    #[test]
    fn a_notice_names_the_leg_its_key_does() {
        let key = slkey(MODE_LIVE, "NIFTY06OCT2622000CE", "NFO", "MIS");
        let n = notice(&key, "Hello".into(), true);
        assert_eq!(
            (n.symbol.as_str(), n.exchange.as_str()),
            ("NIFTY06OCT2622000CE", "NFO")
        );
        assert_eq!((n.mode.as_str(), n.product.as_str()), (MODE_LIVE, "MIS"));
        assert_eq!(n.leg().as_deref(), Some(key.as_str()));
        assert_eq!(StopNotice::default().leg(), None);
    }
}
