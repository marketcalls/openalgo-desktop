//! Intraday P&L tracker (web `blueprints/pnltracker.py`
//! `/pnltracker/api/pnl`): the portfolio's mark-to-market through the day,
//! rebuilt from today's trades, open and carried-forward positions and
//! 1-minute candles, with the peak, trough and drawdown series.
//!
//! The web builds this with pandas; this is the same algorithm over plain
//! vectors, quirks included (a BUY against a short opens a new window, the
//! realized P&L of a closed window replaces the column after its exit).
//!
//! Added to the web's `data`: what the figures leave out because it could
//! not be read ([`LeftOut`]). The web leaves it out without a word.

use super::core::round2;
use chrono::{DateTime, NaiveDate, NaiveDateTime, NaiveTime, TimeZone, Utc};
use chrono_tz::{Asia::Kolkata, Tz};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use std::future::Future;

type Ist = DateTime<Tz>;

/// Web `parse_trade_timestamp`: the broker formats it knows, a time of day
/// (today, IST), epoch seconds, or ISO 8601.
pub fn parse_trade_timestamp(v: &Value, today: NaiveDate) -> Option<Ist> {
    match v {
        Value::Number(n) => {
            let secs = n.as_f64()?;
            return Utc
                .timestamp_opt(secs.trunc() as i64, 0)
                .single()
                .map(|t| t.with_timezone(&Kolkata));
        }
        Value::String(_) => {}
        _ => return None,
    }
    let s = v.as_str()?.trim();
    if s.is_empty() {
        return None;
    }
    let local = |n: NaiveDateTime| Kolkata.from_local_datetime(&n).single();
    for fmt in [
        "%d-%b-%Y %H:%M:%S",
        "%H:%M:%S %d-%m-%Y",
        "%d-%m-%Y %H:%M:%S",
        "%Y-%m-%d %H:%M:%S",
        "%Y-%m-%dT%H:%M:%S",
    ] {
        if let Ok(n) = NaiveDateTime::parse_from_str(s, fmt) {
            return local(n);
        }
    }
    if s.contains(':') && !s.contains(' ') {
        let parts: Vec<&str> = s.split(':').collect();
        if parts.len() >= 2 && parts[0].len() <= 2 {
            let h = parts[0].parse::<u32>().ok()?;
            let m = parts[1].parse::<u32>().ok()?;
            let sec = parts
                .get(2)
                .map(|x| x.parse::<u32>())
                .transpose()
                .ok()?
                .unwrap_or(0);
            if let Some(t) = NaiveTime::from_hms_opt(h, m, sec) {
                return local(today.and_time(t));
            }
        }
    }
    if let Ok(t) = DateTime::parse_from_rfc3339(s) {
        return Some(t.with_timezone(&Kolkata));
    }
    for fmt in ["%Y-%m-%d %H:%M:%S%.f", "%Y-%m-%dT%H:%M:%S%.f"] {
        if let Ok(n) = NaiveDateTime::parse_from_str(s, fmt) {
            return local(n);
        }
    }
    None
}

fn num(v: Option<&Value>) -> Option<f64> {
    match v? {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse::<f64>().ok(),
        _ => None,
    }
}

fn text(v: Option<&Value>) -> String {
    v.and_then(Value::as_str).unwrap_or_default().to_string()
}

/// An open position as the tracker reads it.
#[derive(Debug, Clone, Copy, Default)]
pub struct PositionNow {
    pub quantity: f64,
    pub average_price: f64,
    pub pnl: f64,
}

/// One position: a symbol on an exchange under one product. A carried
/// NRML position and an MIS round trip on the same contract are two
/// positions (web cache eval `position-keys-carry-product`, openalgo#2180;
/// the web keys them by symbol and exchange alone and merges them).
#[derive(Debug, Clone, PartialEq)]
struct PositionKey {
    symbol: String,
    exchange: String,
    product: String,
}

impl PositionKey {
    fn of(row: &Value) -> Self {
        Self {
            symbol: text(row.get("symbol")),
            exchange: text(row.get("exchange")),
            product: text(row.get("product")),
        }
    }

    /// The position's column in the P&L frame.
    fn column(&self) -> String {
        format!("{}_{}_{}_pnl", self.symbol, self.exchange, self.product)
    }
}

/// Position book rows by position, in book order.
fn positions_from(rows: &[Value]) -> Vec<(PositionKey, PositionNow)> {
    rows.iter()
        .map(|p| {
            let key = PositionKey::of(p);
            let all = (
                num(p.get("quantity")),
                num(p.get("average_price")),
                num(p.get("ltp")),
                num(p.get("pnl")),
            );
            let pos = match all {
                (Some(q), Some(a), Some(_), Some(pl)) => PositionNow {
                    quantity: q,
                    average_price: a,
                    pnl: pl,
                },
                _ => PositionNow::default(),
            };
            (key, pos)
        })
        .collect()
}

#[derive(Debug, Clone)]
struct Trade {
    action: String,
    qty: f64,
    price: f64,
    time: Option<Ist>,
}

#[derive(Debug, Clone)]
struct Window {
    start: Option<Ist>,
    end: Option<Ist>,
    qty: f64,
    price: f64,
    buy: bool,
    exit_price: Option<f64>,
}

/// A candle series: (epoch seconds, close).
pub type Candles = Vec<(i64, f64)>;

/// The portfolio frame: time -> column -> value (outer join, NaN = absent).
#[derive(Default)]
struct Frame {
    cols: Vec<String>,
    rows: BTreeMap<i64, HashMap<String, f64>>,
}

impl Frame {
    fn has(&self, c: &str) -> bool {
        self.cols.iter().any(|x| x == c)
    }

    /// pandas `join` refuses an overlapping column.
    fn join(&mut self, col: &str, series: &[(i64, f64)]) -> bool {
        if self.has(col) {
            tracing::warn!(
                "P&L tracker: {} already tracked, skipping a second series",
                col
            );
            return false;
        }
        self.cols.push(col.to_string());
        for (t, v) in series {
            self.rows.entry(*t).or_default().insert(col.to_string(), *v);
        }
        true
    }

    fn drop(&mut self, col: &str) {
        self.cols.retain(|c| c != col);
        for r in self.rows.values_mut() {
            r.remove(col);
        }
    }

    /// `ffill().fillna(0)` then the row sums.
    fn totals(&self) -> Vec<(i64, f64)> {
        let mut last: HashMap<&str, f64> = HashMap::new();
        self.rows
            .iter()
            .map(|(t, r)| {
                let mut sum = 0.0;
                for c in &self.cols {
                    if let Some(v) = r.get(c) {
                        last.insert(c, *v);
                    }
                    sum += last.get(c.as_str()).copied().unwrap_or(0.0);
                }
                (*t, sum)
            })
            .collect()
    }
}

fn ist_of(ts: i64) -> Option<Ist> {
    Utc.timestamp_opt(ts, 0)
        .single()
        .map(|t| t.with_timezone(&Kolkata))
}

fn at_915(t: Ist) -> Option<Ist> {
    Kolkata
        .from_local_datetime(&t.date_naive().and_hms_opt(9, 15, 0)?)
        .single()
}

fn zero() -> Value {
    json!({"status": "success", "data": {
        "current_mtm": 0, "max_mtm": 0, "max_mtm_time": null, "min_mtm": 0,
        "min_mtm_time": null, "max_drawdown": 0, "pnl_series": [], "drawdown_series": [],
    }})
}

/// The contracts whose candles could not be read, so their P&L is in none of
/// the figures.
#[derive(Default)]
struct LeftOut(parking_lot::Mutex<Vec<(String, String)>>);

impl LeftOut {
    fn note(&self, symbol: String, exchange: String) {
        let contract = (symbol, exchange);
        let mut list = self.0.lock();
        if !list.contains(&contract) {
            list.push(contract);
        }
    }

    /// The figures were taken from the position book's own P&L, so what is
    /// in it is counted after all.
    fn counted_from_book(&self, book: &[(PositionKey, PositionNow)]) {
        self.0
            .lock()
            .retain(|(s, e)| !book.iter().any(|(k, _)| k.symbol == *s && k.exchange == *e));
    }

    fn json(&self) -> Value {
        self.0
            .lock()
            .iter()
            .map(|(symbol, exchange)| json!({"symbol": symbol, "exchange": exchange}))
            .collect()
    }
}

/// Candles from market open (09:15 of the first candle's day) to now.
fn from_open(c: &Candles, now: Ist) -> Vec<(i64, f64)> {
    let Some(open) = c.first().and_then(|(t, _)| ist_of(*t)).and_then(at_915) else {
        return Vec::new();
    };
    c.iter()
        .filter(|(t, _)| ist_of(*t).is_some_and(|x| x >= open && x <= now))
        .copied()
        .collect()
}

/// A trade's time field: the first of `timestamp`, `fill_timestamp` and
/// `fill_time` that is set.
fn trade_stamp(t: &Value) -> Option<Value> {
    ["timestamp", "fill_timestamp", "fill_time"]
        .iter()
        .find_map(|k| t.get(*k).filter(|v| !v.is_null() && *v != "").cloned())
}

/// The earliest trade time, else 09:15 today (or now).
fn first_trade(trades: &[Value], today: NaiveDate, now: Ist) -> Ist {
    let mut first: Option<Ist> = None;
    for t in trades {
        if let Some(tt) = trade_stamp(t).and_then(|v| parse_trade_timestamp(&v, today)) {
            if first.is_none_or(|f| tt < f) {
                first = Some(tt);
            }
        }
    }
    first.unwrap_or_else(|| at_915(now).unwrap_or(now))
}

/// A position's trades.
type TradeGroup = (PositionKey, Vec<Trade>);

/// Trades grouped by position, first-seen order, each group in time
/// order. A missing quantity is read from the trade value.
fn group_trades(trades: &[Value], today: NaiveDate) -> Vec<TradeGroup> {
    let mut groups: Vec<TradeGroup> = Vec::new();
    for t in trades {
        let key = PositionKey::of(t);
        if key.symbol.is_empty() || key.exchange.is_empty() {
            continue;
        }
        let price = num(t.get("average_price")).unwrap_or(0.0);
        let mut qty = num(t.get("quantity")).unwrap_or(0.0);
        if qty == 0.0 && price > 0.0 {
            let value = num(t.get("trade_value")).unwrap_or(0.0);
            if value == price {
                qty = 1.0;
            } else if value > 0.0 {
                qty = value / price;
            }
        }
        let trade = Trade {
            action: text(t.get("action")),
            qty,
            price,
            time: trade_stamp(t).and_then(|v| parse_trade_timestamp(&v, today)),
        };
        match groups.iter_mut().find(|g| g.0 == key) {
            Some(g) => g.1.push(trade),
            None => groups.push((key, vec![trade])),
        }
    }
    for (_, list) in groups.iter_mut() {
        list.sort_by_key(|t| t.time);
    }
    groups
}

/// Units of the position `key` that today's trades already draw under
/// another product of the same contract: what those trades opened that the
/// book no longer shows there. A trader converts a position (MIS bought,
/// converted to CNC) and its trades keep the product they were made with;
/// some brokers name the two books' products differently (Delta Exchange:
/// NRML trades, CNC spot positions) or give trades none. Without this the
/// position is drawn twice, once from its trades and once as carried
/// forward. Signed: positive for a long position.
fn moved_in(
    key: &PositionKey,
    groups: &[TradeGroup],
    current: &[(PositionKey, PositionNow)],
) -> f64 {
    groups
        .iter()
        .filter(|(other, _)| {
            other.symbol == key.symbol
                && other.exchange == key.exchange
                && other.product != key.product
        })
        .map(|(other, list)| {
            let traded: f64 = list
                .iter()
                .map(|t| if t.action == "BUY" { t.qty } else { -t.qty })
                .sum();
            let row = current.iter().find(|(k, _)| k == other).map(|(_, p)| *p);
            let left = row.unwrap_or_default();
            // A carried position these trades closed is flat for that
            // reason, not because it moved; so is one whose book is past
            // what was traded, or on the other side of it.
            let closed_carried =
                left.quantity == 0.0 && left.pnl != 0.0 && closed_leg(list, left.pnl).is_some();
            let still_there = left.quantity * traded.signum();
            if closed_carried || still_there < 0.0 || still_there >= traded.abs() {
                0.0
            } else {
                traded - left.quantity
            }
        })
        .sum()
}

/// The part of `quantity` that `moved` does not account for.
fn beyond_moved(quantity: f64, moved: f64) -> f64 {
    if quantity * moved <= 0.0 {
        return quantity;
    }
    let rest = quantity.abs() - moved.abs();
    // Fractional crypto sizes do not subtract exactly.
    if rest <= quantity.abs() * 1e-9 {
        0.0
    } else {
        rest * quantity.signum()
    }
}

/// A symbol's position windows from its trades, by start time: a buy
/// opens a long window, a sell closes long windows first in first out
/// (splitting one it closes in part) or, with none open, opens a short one.
fn windows_of(list: &[Trade]) -> Vec<Window> {
    let mut net = 0.0;
    let mut windows: Vec<Window> = Vec::new();
    for t in list.iter() {
        if t.qty <= 0.0 {
            continue;
        }
        if t.action == "BUY" {
            windows.push(Window {
                start: t.time,
                end: None,
                qty: t.qty,
                price: t.price,
                buy: true,
                exit_price: None,
            });
            net += t.qty;
        } else if net > 0.0 {
            let mut remaining = t.qty;
            let mut i = 0;
            while i < windows.len() {
                if windows[i].buy && windows[i].end.is_none() && remaining > 0.0 {
                    let close = windows[i].qty.min(remaining);
                    if close == windows[i].qty {
                        windows[i].end = t.time;
                        windows[i].exit_price = Some(t.price);
                    } else {
                        windows[i].qty -= close;
                        let mut closed = windows[i].clone();
                        closed.qty = close;
                        closed.end = t.time;
                        closed.exit_price = Some(t.price);
                        windows.push(closed);
                    }
                    remaining -= close;
                }
                i += 1;
            }
            net -= t.qty;
        } else {
            windows.push(Window {
                start: t.time,
                end: None,
                qty: t.qty,
                price: t.price,
                buy: false,
                exit_price: None,
            });
            net -= t.qty;
        }
    }
    windows.sort_by_key(|w| w.start);
    windows
}

/// The candles from the first trade to now, with their IST time.
fn bars_between(candles: &Candles, first: Ist, now: Ist) -> Vec<(Ist, i64, f64)> {
    candles
        .iter()
        .filter_map(|(t, c)| ist_of(*t).map(|i| (i, *t, *c)))
        .filter(|(i, _, _)| *i >= first && *i <= now)
        .collect()
}

/// Each bar's P&L from the windows: the open P&L of every window the bar
/// falls in, and after a window closes, the P&L realized so far.
fn bars_pnl(bars: &[(Ist, i64, f64)], windows: &[Window], now: Ist) -> Vec<f64> {
    let mut pnl = vec![0.0f64; bars.len()];
    let mut realized = 0.0;
    for w in windows {
        let Some(start) = w.start else {
            continue;
        };
        let end = w.end.unwrap_or(now);
        let in_window: Vec<usize> = (0..bars.len())
            .filter(|i| bars[*i].0 >= start && bars[*i].0 <= end)
            .collect();
        let closed = w.end.is_some() && w.exit_price.is_some();
        if in_window.is_empty() && !closed {
            continue;
        }
        for i in &in_window {
            let px = bars[*i].2;
            pnl[*i] += if w.buy {
                (px - w.price) * w.qty
            } else {
                (w.price - px) * w.qty
            };
        }
        if let (true, Some(exit)) = (closed, w.exit_price) {
            realized += if w.buy {
                (exit - w.price) * w.qty
            } else {
                (w.price - exit) * w.qty
            };
        }
        if let Some(e) = w.end {
            let future: Vec<usize> = (0..bars.len()).filter(|i| bars[*i].0 > e).collect();
            if !future.is_empty() {
                for i in future {
                    pnl[i] = realized;
                }
            } else if realized != 0.0 {
                if let Some(last) = pnl.last_mut() {
                    *last = realized;
                }
            }
        }
    }
    pnl
}

/// An open position's P&L at each candle from market open.
fn open_position_series(c: &Candles, now: Ist, pos: &PositionNow) -> Vec<(i64, f64)> {
    from_open(c, now)
        .into_iter()
        .map(|(t, px)| {
            let v = if pos.quantity > 0.0 {
                (px - pos.average_price) * pos.quantity
            } else {
                (pos.average_price - px) * pos.quantity.abs()
            };
            (t, v)
        })
        .collect()
}

/// A carried position that today's trades closed, all on one side: its
/// side, quantity, entry (from the book's P&L) and close time.
struct ClosedLeg {
    was_long: bool,
    total_qty: f64,
    entry: f64,
    close_time: Option<Ist>,
}

/// The closed carried position behind a symbol's trades, when they are all
/// on one side and have a quantity.
fn closed_leg(list: &[Trade], pnl: f64) -> Option<ClosedLeg> {
    if list.is_empty() {
        return None;
    }
    let buys = list.iter().any(|t| t.action == "BUY");
    let sells = list.iter().any(|t| t.action == "SELL");
    if buys && sells {
        return None;
    }
    let was_long = if list.iter().all(|t| t.action == "SELL") {
        true
    } else if list.iter().all(|t| t.action == "BUY") {
        false
    } else {
        return None;
    };
    let total_qty: f64 = list.iter().map(|t| t.qty).sum();
    if total_qty == 0.0 {
        return None;
    }
    let exit = list.iter().map(|t| t.price * t.qty).sum::<f64>() / total_qty;
    let entry = if was_long {
        exit - pnl / total_qty
    } else {
        exit + pnl / total_qty
    };
    Some(ClosedLeg {
        was_long,
        total_qty,
        entry,
        close_time: list.last().and_then(|t| t.time),
    })
}

/// A closed carried position's P&L at each candle from market open: open
/// P&L until it closed, then the book's P&L.
fn closed_leg_series(leg: &ClosedLeg, c: &Candles, now: Ist, pnl: f64) -> Vec<(i64, f64)> {
    from_open(c, now)
        .into_iter()
        .map(|(t, px)| {
            let before = leg
                .close_time
                .is_none_or(|ct| ist_of(t).is_some_and(|x| x <= ct));
            let v = if before {
                if leg.was_long {
                    (px - leg.entry) * leg.total_qty
                } else {
                    (leg.entry - px) * leg.total_qty
                }
            } else {
                pnl
            };
            (t, v)
        })
        .collect()
}

/// A flat line at the current P&L, minute by minute from 09:00 to now (at
/// least one minute).
fn flat_line(
    current: &[(PositionKey, PositionNow)],
    today: NaiveDate,
    now: Ist,
) -> Vec<(i64, f64)> {
    let total: f64 = current.iter().map(|(_, p)| p.pnl).sum();
    let start = Kolkata
        .from_local_datetime(&today.and_hms_opt(9, 0, 0).unwrap_or_default())
        .single()
        .unwrap_or(now);
    let end = if now <= start {
        start + chrono::Duration::minutes(1)
    } else {
        now
    };
    let mut out = Vec::new();
    let mut t = start;
    while t <= end {
        out.push((t.timestamp(), total));
        t += chrono::Duration::minutes(1);
    }
    out
}

/// Zero rows for every minute from 09:15 up to (not including) the first
/// trade, so the chart starts at the open.
fn pad_before_first(frame: &mut Frame, first: Ist) {
    if let Some(open) = at_915(first) {
        if first > open {
            let mut t = open;
            let mut pre = Vec::new();
            while t <= first {
                pre.push(t.timestamp());
                t += chrono::Duration::minutes(1);
            }
            pre.pop();
            for ts in pre {
                let row = frame.rows.entry(ts).or_default();
                for c in &frame.cols {
                    row.entry(c.clone()).or_insert(0.0);
                }
            }
        }
    }
}

/// The reply for a total P&L series: the latest, best and worst marks
/// with their times, the maximum drawdown, and both series.
fn summary(totals: &[(i64, f64)]) -> Value {
    let mut peak = f64::NEG_INFINITY;
    let mut pnl_series = Vec::with_capacity(totals.len());
    let mut dd_series = Vec::with_capacity(totals.len());
    let (mut max, mut min, mut max_dd) = (f64::NEG_INFINITY, f64::INFINITY, f64::INFINITY);
    let (mut max_t, mut min_t) = (totals[0].0, totals[0].0);
    for (t, v) in totals {
        peak = peak.max(*v);
        let dd = v - peak;
        if *v > max {
            max = *v;
            max_t = *t;
        }
        if *v < min {
            min = *v;
            min_t = *t;
        }
        max_dd = max_dd.min(dd);
        pnl_series.push(json!({"time": t * 1000, "value": round2(*v)}));
        dd_series.push(json!({"time": t * 1000, "value": round2(dd)}));
    }
    let hm = |t: i64| ist_of(t).map(|x| x.format("%H:%M").to_string());
    let latest = totals.last().map(|x| x.1).unwrap_or(0.0);
    json!({"status": "success", "data": {
        "current_mtm": round2(latest),
        "max_mtm": round2(max),
        "max_mtm_time": hm(max_t),
        "min_mtm": round2(min),
        "min_mtm_time": hm(min_t),
        "max_drawdown": round2(max_dd),
        "pnl_series": pnl_series,
        "drawdown_series": dd_series,
    }})
}

/// The open positions' P&L from market open, one column each (a
/// position without candles is left out).
async fn open_positions_frame<F, Fut>(
    current: &[(PositionKey, PositionNow)],
    history: &F,
    date: NaiveDate,
    now: Ist,
) -> Frame
where
    F: Fn(String, String, NaiveDate) -> Fut,
    Fut: Future<Output = Option<Candles>>,
{
    let mut frame2 = Frame::default();
    for (key, pos) in current {
        if pos.quantity == 0.0 {
            continue;
        }
        let Some(c) = history(key.symbol.clone(), key.exchange.clone(), date).await else {
            continue;
        };
        frame2.join(&key.column(), &open_position_series(&c, now, pos));
    }
    frame2
}

/// Join the positions carried into today: those still open that no trade of
/// today explains, and those today's trades closed (their column replaces
/// the one drawn from the trades alone). Whether any was joined.
async fn join_carried<F, Fut>(
    frame: &mut Frame,
    groups: &[TradeGroup],
    current: &[(PositionKey, PositionNow)],
    history: &F,
    (date, now): (NaiveDate, Ist),
) -> bool
where
    F: Fn(String, String, NaiveDate) -> Fut,
    Fut: Future<Output = Option<Candles>>,
{
    let mut carried = false;
    for (key, pos) in current {
        let col = key.column();
        let traded = groups.iter().find(|g| &g.0 == key);
        let moved = moved_in(key, groups, current);
        if pos.quantity != 0.0 && traded.is_none() {
            let carried_now = PositionNow {
                quantity: beyond_moved(pos.quantity, moved),
                ..*pos
            };
            if carried_now.quantity == 0.0 {
                continue;
            }
            let Some(c) = history(key.symbol.clone(), key.exchange.clone(), date).await else {
                continue;
            };
            if frame.join(&col, &open_position_series(&c, now, &carried_now)) {
                carried = true;
            }
        } else if pos.quantity == 0.0 && pos.pnl != 0.0 {
            let Some(leg) = traded.and_then(|g| closed_leg(&g.1, pos.pnl)) else {
                continue;
            };
            // Bought today under another product, converted and sold: its
            // two trades already draw it.
            let held = if leg.was_long {
                leg.total_qty
            } else {
                -leg.total_qty
            };
            if beyond_moved(held, moved) == 0.0 {
                continue;
            }
            let Some(c) = history(key.symbol.clone(), key.exchange.clone(), date).await else {
                continue;
            };
            let series = closed_leg_series(&leg, &c, now, pos.pnl);
            if frame.has(&col) {
                frame.drop(&col);
            }
            if frame.join(&col, &series) {
                carried = true;
            }
        }
    }
    carried
}

/// The tracker body. `trades` is the trade book; `positions` the position
/// book, `None` when it could not be read; `history(symbol, exchange,
/// date)` returns 1-minute candles (`None` when the broker had none).
///
/// Beside the web's fields, `data` says what the figures leave out:
/// `positions_read` (without the book, positions carried from earlier days
/// are missing) and `symbols_left_out` (contracts with no candles).
pub async fn compute<F, Fut>(
    trades: &[Value],
    positions: Option<&[Value]>,
    now_utc: DateTime<Utc>,
    history: F,
) -> Value
where
    F: Fn(String, String, NaiveDate) -> Fut,
    Fut: Future<Output = Option<Candles>>,
{
    let left_out = LeftOut::default();
    let watched = |symbol: String, exchange: String, date: NaiveDate| {
        let candles = history(symbol.clone(), exchange.clone(), date);
        let left_out = &left_out;
        async move {
            let candles = candles.await.filter(|c| !c.is_empty());
            if candles.is_none() {
                left_out.note(symbol, exchange);
            }
            candles
        }
    };
    let now = now_utc.with_timezone(&Kolkata);
    let current = positions_from(positions.unwrap_or_default());
    let mut body = tracked(trades, &current, now, watched, &left_out).await;
    body["data"]["positions_read"] = json!(positions.is_some());
    body["data"]["symbols_left_out"] = left_out.json();
    body
}

/// The web's reply from the books and the candles.
async fn tracked<F, Fut>(
    trades: &[Value],
    current: &[(PositionKey, PositionNow)],
    now: Ist,
    history: F,
    left_out: &LeftOut,
) -> Value
where
    F: Fn(String, String, NaiveDate) -> Fut,
    Fut: Future<Output = Option<Candles>>,
{
    let today = now.date_naive();
    if trades.is_empty() && current.is_empty() {
        return zero();
    }
    let first = first_trade(trades, today, now);
    let date = first.date_naive();
    let groups = group_trades(trades, today);

    let mut frame = Frame::default();
    for (key, list) in &groups {
        let windows = windows_of(list);
        let Some(candles) = history(key.symbol.clone(), key.exchange.clone(), date).await else {
            continue;
        };
        let bars = bars_between(&candles, first, now);
        let pnl = bars_pnl(&bars, &windows, now);
        let series: Vec<(i64, f64)> = bars.iter().zip(&pnl).map(|(b, p)| (b.1, *p)).collect();
        frame.join(&key.column(), &series);
    }

    let carried = join_carried(&mut frame, &groups, current, &history, (date, now)).await;

    let totals: Vec<(i64, f64)> = if frame.cols.is_empty() && !current.is_empty() {
        let frame2 = open_positions_frame(current, &history, date, now).await;
        if frame2.cols.is_empty() {
            left_out.counted_from_book(current);
            flat_line(current, today, now)
        } else {
            frame2.totals()
        }
    } else if !frame.cols.is_empty() {
        if !trades.is_empty() && !carried {
            pad_before_first(&mut frame, first);
        }
        frame.totals()
    } else {
        return zero();
    };
    if totals.is_empty() {
        return zero();
    }
    summary(&totals)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ist(h: u32, m: u32) -> i64 {
        Kolkata
            .with_ymd_and_hms(2026, 10, 5, h, m, 0)
            .unwrap()
            .timestamp()
    }

    #[test]
    fn timestamps_parse_in_the_broker_formats() {
        let d = NaiveDate::from_ymd_opt(2026, 10, 5).unwrap();
        let want = Kolkata.with_ymd_and_hms(2025, 12, 17, 10, 54, 3).unwrap();
        assert_eq!(
            parse_trade_timestamp(&json!("17-Dec-2025 10:54:03"), d),
            Some(want)
        );
        assert_eq!(
            parse_trade_timestamp(&json!("10:54:03 17-12-2025"), d),
            Some(want)
        );
        assert_eq!(
            parse_trade_timestamp(&json!("10:30:52"), d)
                .unwrap()
                .date_naive(),
            d
        );
        assert_eq!(
            parse_trade_timestamp(&json!(want.timestamp()), d),
            Some(want)
        );
        assert_eq!(parse_trade_timestamp(&json!("junk"), d), None);
    }

    #[tokio::test]
    async fn round_trip_mtm_then_realized() {
        let now = Kolkata
            .with_ymd_and_hms(2026, 10, 5, 9, 25, 0)
            .unwrap()
            .with_timezone(&Utc);
        let trades = vec![
            json!({"symbol": "SBIN", "exchange": "NSE", "action": "BUY", "quantity": 10,
                   "average_price": 100.0, "timestamp": "2026-10-05 09:17:00"}),
            json!({"symbol": "SBIN", "exchange": "NSE", "action": "SELL", "quantity": 10,
                   "average_price": 103.0, "timestamp": "2026-10-05 09:20:00"}),
        ];
        let candles: Candles = (17..=24)
            .map(|m| (ist(9, m), 100.0 + f64::from(m - 17)))
            .collect();
        let v = compute(&trades, Some(&[]), now, |_, _, _| {
            let c = candles.clone();
            async move { Some(c) }
        })
        .await;
        let d = &v["data"];
        // 09:15 and 09:16 are zero-filled before the first trade.
        assert_eq!(d["pnl_series"][0]["time"], ist(9, 15) * 1000);
        assert_eq!(d["pnl_series"][0]["value"], 0.0);
        // 09:20 mark: (103-100)*10; afterwards realized 30.
        assert_eq!(d["current_mtm"], 30.0);
        assert_eq!(d["max_mtm"], 30.0);
        assert_eq!(d["max_drawdown"], 0.0);
    }

    /// Web cache eval `position-keys-carry-product` (openalgo#2180): a
    /// carried NRML position and an MIS round trip on one contract are two
    /// positions. Keyed by symbol and exchange alone, the round trip's
    /// trades were taken for the carried position's, which then was not
    /// drawn, and its 50 of P&L went missing from the curve.
    #[tokio::test]
    async fn a_carried_position_and_an_intraday_trip_are_two_positions() {
        let now = Kolkata
            .with_ymd_and_hms(2026, 10, 5, 9, 25, 0)
            .unwrap()
            .with_timezone(&Utc);
        let trades = vec![
            json!({"symbol": "SBIN", "exchange": "NSE", "product": "MIS", "action": "BUY",
                   "quantity": 10, "average_price": 100.0, "timestamp": "2026-10-05 09:17:00"}),
            json!({"symbol": "SBIN", "exchange": "NSE", "product": "MIS", "action": "SELL",
                   "quantity": 10, "average_price": 103.0, "timestamp": "2026-10-05 09:20:00"}),
        ];
        let positions = vec![
            json!({"symbol": "SBIN", "exchange": "NSE", "product": "NRML", "quantity": 5,
                   "average_price": 97.0, "ltp": 107.0, "pnl": 50.0}),
            json!({"symbol": "SBIN", "exchange": "NSE", "product": "MIS", "quantity": 0,
                   "average_price": 0.0, "ltp": 107.0, "pnl": 30.0}),
        ];
        let candles: Candles = (15..=25)
            .map(|m| (ist(9, m), 100.0 + f64::from(m.saturating_sub(17))))
            .collect();
        let v = compute(&trades, Some(&positions), now, |_, _, _| {
            let c = candles.clone();
            async move { Some(c) }
        })
        .await;
        // At 09:25 the close is 108: the carried 5 from 97 are worth 55,
        // and the round trip realized 30.
        assert_eq!(v["data"]["current_mtm"], 85.0, "{}", v);
    }

    /// The tracker's last mark at 09:25 for one contract, whose close is 100
    /// until 09:17 and a rupee more each minute after, to 108.
    async fn mark_at_0925(trades: Vec<Value>, positions: Vec<Value>) -> Value {
        let now = Kolkata
            .with_ymd_and_hms(2026, 10, 5, 9, 25, 0)
            .unwrap()
            .with_timezone(&Utc);
        let candles: Candles = (15..=25)
            .map(|m| (ist(9, m), 100.0 + f64::from(m.saturating_sub(17))))
            .collect();
        let v = compute(&trades, Some(&positions), now, |_, _, _| {
            let c = candles.clone();
            async move { Some(c) }
        })
        .await;
        v["data"]["current_mtm"].clone()
    }

    fn traded(product: &str, action: &str, qty: i64, price: f64, at: &str) -> Value {
        json!({"symbol": "SBIN", "exchange": "NSE", "product": product, "action": action,
               "quantity": qty, "average_price": price,
               "timestamp": format!("2026-10-05 {}", at)})
    }

    fn held(product: &str, quantity: i64, average: f64, pnl: f64) -> Value {
        json!({"symbol": "SBIN", "exchange": "NSE", "product": product, "quantity": quantity,
               "average_price": average, "ltp": 108.0, "pnl": pnl})
    }

    /// A converted position's trades keep the product they were made with,
    /// so the position looked carried forward and was drawn a second time:
    /// 10 bought at 100 and worth 80 at 108 showed as 160.
    #[tokio::test]
    async fn a_converted_position_is_drawn_once() {
        let bought = || traded("MIS", "BUY", 10, 100.0, "09:17:00");
        // Converted whole: the old row is gone, or stays with nothing in it.
        let whole = held("CNC", 10, 100.0, 80.0);
        assert_eq!(
            mark_at_0925(vec![bought()], vec![whole.clone()]).await,
            80.0
        );
        let emptied = held("MIS", 0, 0.0, 0.0);
        assert_eq!(
            mark_at_0925(vec![bought()], vec![emptied, whole]).await,
            80.0
        );
        // Converted in part.
        let halves = vec![held("MIS", 5, 100.0, 40.0), held("CNC", 5, 100.0, 40.0)];
        assert_eq!(mark_at_0925(vec![bought()], halves).await, 80.0);
        // Converted, then sold at 103 under the new product: 30 realized.
        let sold = traded("CNC", "SELL", 10, 103.0, "09:20:00");
        let flat = vec![held("CNC", 0, 0.0, 30.0)];
        assert_eq!(mark_at_0925(vec![bought(), sold], flat).await, 30.0);
    }

    /// Delta Exchange names its trades NRML and its spot positions CNC, as
    /// the web's adapter does: what was bought today is drawn from its
    /// trade, and only what was there before as carried forward.
    #[tokio::test]
    async fn a_position_named_with_another_product_than_its_trades_is_drawn_once() {
        let bought = traded("NRML", "BUY", 10, 100.0, "09:17:00");
        let today = held("CNC", 10, 100.0, 80.0);
        assert_eq!(mark_at_0925(vec![bought.clone()], vec![today]).await, 80.0);
        let with_earlier = held("CNC", 15, 99.0, 135.0);
        assert_eq!(
            mark_at_0925(vec![bought.clone()], vec![with_earlier]).await,
            125.0
        );
        // Trades a broker gives no product.
        let mut unnamed = bought;
        unnamed["product"] = json!("");
        let mis = held("MIS", 10, 100.0, 80.0);
        assert_eq!(mark_at_0925(vec![unnamed], vec![mis]).await, 80.0);
    }

    /// Two carried positions on one contract, one closed today: the other
    /// did not come from it and is still drawn.
    #[tokio::test]
    async fn a_carried_position_beside_a_closed_one_is_still_drawn() {
        let closed = traded("NRML", "BUY", 10, 103.0, "09:20:00");
        let rows = vec![held("NRML", 0, 0.0, 20.0), held("CNC", 10, 97.0, 110.0)];
        assert_eq!(mark_at_0925(vec![closed], rows).await, 130.0);
    }

    #[tokio::test]
    async fn nothing_to_track_is_zero() {
        let v = compute(&[], Some(&[]), Utc::now(), |_, _, _| async { None }).await;
        assert_eq!(v["data"]["current_mtm"], 0);
        assert_eq!(v["data"]["pnl_series"], json!([]));
    }

    #[tokio::test]
    async fn position_without_history_is_a_flat_line() {
        let now = Kolkata
            .with_ymd_and_hms(2026, 10, 5, 9, 5, 0)
            .unwrap()
            .with_timezone(&Utc);
        let pos = vec![json!({"symbol": "SBIN", "exchange": "NSE", "quantity": 5,
            "average_price": "100.00", "ltp": 101.0, "pnl": 5.0})];
        let v = compute(&[], Some(&pos), now, |_, _, _| async { None }).await;
        assert_eq!(v["data"]["pnl_series"].as_array().unwrap().len(), 6);
        assert_eq!(v["data"]["current_mtm"], 5.0);
        // Its P&L is in the figure, taken from the book.
        assert_eq!(v["data"]["symbols_left_out"], json!([]));
    }

    /// What the figures leave out is said, each contract once: traded today
    /// or carried, with the rest of the day still drawn.
    #[tokio::test]
    async fn a_contract_without_candles_is_named() {
        let now = Kolkata
            .with_ymd_and_hms(2026, 10, 5, 9, 25, 0)
            .unwrap()
            .with_timezone(&Utc);
        let of = |symbol: &str, mut row: Value| {
            row["symbol"] = json!(symbol);
            row
        };
        let trades = vec![
            traded("MIS", "BUY", 10, 100.0, "09:17:00"),
            of("INFY", traded("MIS", "BUY", 10, 100.0, "09:18:00")),
            of("INFY", traded("MIS", "SELL", 10, 90.0, "09:19:00")),
        ];
        let positions = vec![
            held("MIS", 10, 100.0, 80.0),
            of("INFY", held("MIS", 0, 0.0, -100.0)),
            of("TCS", held("NRML", 5, 100.0, -900.0)),
            of("TCS", held("CNC", 5, 100.0, -900.0)),
        ];
        let candles: Candles = (17..=24)
            .map(|m| (ist(9, m), 101.0 + f64::from(m - 17)))
            .collect();
        let read = |readable: &'static [&'static str]| {
            let candles = candles.clone();
            move |symbol: String, _: String, _: NaiveDate| {
                let candles = readable.contains(&symbol.as_str()).then(|| candles.clone());
                // One broker answers with an error, another with no candles.
                let none = (symbol == "TCS").then(Vec::new);
                async move { candles.or(none) }
            }
        };
        let left_out = json!([
            {"symbol": "INFY", "exchange": "NSE"}, {"symbol": "TCS", "exchange": "NSE"},
        ]);
        let v = compute(&trades, Some(&positions), now, read(&["SBIN"])).await;
        assert_eq!(v["data"]["current_mtm"], 80.0, "SBIN is still drawn");
        assert_eq!(v["data"]["symbols_left_out"], left_out);
        assert_eq!(v["data"]["positions_read"], true);

        let v = compute(
            &trades,
            Some(&positions),
            now,
            read(&["SBIN", "INFY", "TCS"]),
        )
        .await;
        assert_eq!(v["data"]["symbols_left_out"], json!([]));

        // Nothing at all to draw, not even a book: a zero that is not one.
        let v = compute(&trades[1..], None, now, read(&[])).await;
        assert_eq!(v["data"]["current_mtm"], 0);
        assert_eq!(
            v["data"]["symbols_left_out"],
            json!([{"symbol": "INFY", "exchange": "NSE"}])
        );
        assert_eq!(v["data"]["positions_read"], false);

        // With no candles at all the figure is the book's: only a contract
        // the book does not hold is left out of it.
        let v = compute(&trades, Some(&positions[..1]), now, read(&[])).await;
        assert_eq!(v["data"]["current_mtm"], 80.0);
        assert_eq!(
            v["data"]["symbols_left_out"],
            json!([{"symbol": "INFY", "exchange": "NSE"}])
        );
    }
}
