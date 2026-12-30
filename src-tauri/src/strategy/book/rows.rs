//! The book's rows: legs with the figures that count in one mode, and order
//! tags.
//!
//! A row says `undecided` of its mode when nobody knows it: one from before
//! Live and Sandbox were kept apart (`super::undecided`).

use super::super::dispatch::RunMode;
use super::figures::{Contract, Figures};
use super::BookOrder;
use rusqlite::{params, Connection, OptionalExtension, Row};
use serde_json::{Map, Value};
use std::collections::HashSet;

/// A strategy's leg, with its figures in the mode it was read for.
#[derive(Debug, Clone)]
pub(super) struct Leg {
    pub id: i64,
    pub contract: Contract,
    /// `None` for an undecided leg.
    pub mode: Option<RunMode>,
    pub figures: Figures,
    pub updated_at: String,
}

impl Leg {
    pub fn undecided(&self) -> bool {
        self.mode.is_none()
    }

    /// Store the figures of a leg read for `mode`. An undecided leg stays as
    /// it was left: the row that follows it in the mode takes them.
    pub fn save(&self, conn: &Connection, mode: RunMode, now: &str) -> rusqlite::Result<()> {
        if self.undecided() {
            return save_carried(conn, self.id, mode, &self.figures, now);
        }
        let f = &self.figures;
        conn.execute(
            "UPDATE strategy_positions SET quantity = ?2, average_price = ?3, realized_pnl = ?4, \
             today_realized_pnl = ?5, trade_date = ?6, traded_on = ?7, session_start_quantity = ?8, \
             updated_at = ?9 WHERE id = ?1",
            params![
                self.id,
                f.quantity,
                f.average_price,
                f.realized_pnl,
                f.today_realized_pnl,
                f.trade_date,
                f.traded_on,
                f.session_start_quantity,
                now
            ],
        )?;
        Ok(())
    }
}

/// Store what an undecided leg has come to in `mode`.
pub(super) fn save_carried(
    conn: &Connection,
    leg_id: i64,
    mode: RunMode,
    f: &Figures,
    now: &str,
) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT INTO strategy_carried_legs (leg_id, mode, quantity, average_price, realized_pnl, \
         today_realized_pnl, trade_date, traded_on, session_start_quantity, updated_at) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10) \
         ON CONFLICT(leg_id, mode) DO UPDATE SET quantity = excluded.quantity, \
         average_price = excluded.average_price, realized_pnl = excluded.realized_pnl, \
         today_realized_pnl = excluded.today_realized_pnl, trade_date = excluded.trade_date, \
         traded_on = excluded.traded_on, session_start_quantity = excluded.session_start_quantity, \
         updated_at = excluded.updated_at",
        params![
            leg_id,
            mode.as_str(),
            f.quantity,
            f.average_price,
            f.realized_pnl,
            f.today_realized_pnl,
            f.trade_date,
            f.traded_on,
            f.session_start_quantity,
            now
        ],
    )?;
    Ok(())
}

/// Start the row that follows each undecided leg of `legs` in `mode`, where
/// there is none.
pub(super) fn follow_undecided(
    conn: &Connection,
    legs: &[Leg],
    mode: RunMode,
    now: &str,
) -> rusqlite::Result<()> {
    for leg in legs.iter().filter(|leg| leg.undecided()) {
        conn.execute(
            "INSERT OR IGNORE INTO strategy_carried_legs (leg_id, mode, quantity, average_price, \
             realized_pnl, today_realized_pnl, trade_date, traded_on, session_start_quantity, \
             updated_at) SELECT id, ?2, quantity, average_price, realized_pnl, \
             today_realized_pnl, trade_date, traded_on, session_start_quantity, ?3 \
             FROM strategy_positions WHERE id = ?1",
            params![leg.id, mode.as_str(), now],
        )?;
    }
    Ok(())
}

/// The columns of a leg read for one mode: an undecided one has the figures
/// of the row that follows it there, if it has one.
const LEG: &str = "SELECT p.id, p.user_id, p.strategy, p.symbol, p.exchange, p.product, p.mode, \
     COALESCE(c.quantity, p.quantity), COALESCE(c.average_price, p.average_price), \
     COALESCE(c.realized_pnl, p.realized_pnl), \
     COALESCE(c.today_realized_pnl, p.today_realized_pnl), \
     CASE WHEN c.id IS NULL THEN p.trade_date ELSE c.trade_date END, \
     CASE WHEN c.id IS NULL THEN p.traded_on ELSE c.traded_on END, \
     CASE WHEN c.id IS NULL THEN p.session_start_quantity ELSE c.session_start_quantity END, \
     COALESCE(c.updated_at, p.updated_at) \
     FROM strategy_positions p LEFT JOIN strategy_carried_legs c \
     ON c.leg_id = p.id AND c.mode = ?1 AND p.mode = 'undecided'";

/// The same legs as they were left, an undecided one without what came
/// after.
const LEG_AS_LEFT: &str = "SELECT id, user_id, strategy, symbol, exchange, product, mode, \
     quantity, average_price, realized_pnl, today_realized_pnl, trade_date, traded_on, \
     session_start_quantity, updated_at FROM strategy_positions p";

fn leg(r: &Row) -> rusqlite::Result<Leg> {
    Ok(Leg {
        id: r.get(0)?,
        contract: Contract {
            user_id: r.get(1)?,
            strategy: r.get(2)?,
            symbol: r.get(3)?,
            exchange: r.get(4)?,
            product: r.get(5)?,
        },
        mode: RunMode::parse(&r.get::<_, String>(6)?),
        figures: Figures {
            quantity: r.get(7)?,
            average_price: r.get(8)?,
            realized_pnl: r.get(9)?,
            today_realized_pnl: r.get(10)?,
            trade_date: r.get(11)?,
            traded_on: r.get(12)?,
            session_start_quantity: r.get(13)?,
        },
        updated_at: r.get(14)?,
    })
}

/// The legs of `mode` and the undecided ones, as each counts there,
/// optionally of one strategy.
pub(super) fn legs(
    conn: &Connection,
    mode: RunMode,
    strategy: Option<&str>,
) -> rusqlite::Result<Vec<Leg>> {
    conn.prepare(&format!(
        "{LEG} WHERE p.mode IN (?1, 'undecided') AND (?2 IS NULL OR p.strategy = ?2) ORDER BY p.id"
    ))?
    .query_map(params![mode.as_str(), strategy], leg)?
    .collect()
}

/// [`legs`], an undecided one as it was left.
pub(super) fn legs_as_left(conn: &Connection, mode: RunMode) -> rusqlite::Result<Vec<Leg>> {
    conn.prepare(&format!(
        "{LEG_AS_LEFT} WHERE p.mode IN (?1, 'undecided') ORDER BY p.id"
    ))?
    .query_map([mode.as_str()], leg)?
    .collect()
}

/// The legs a mode's figures are made of. An undecided leg stands for its
/// whole contract: the row that follows it holds the mode's own fills too.
pub(super) fn counted_legs(
    conn: &Connection,
    mode: RunMode,
    strategy: Option<&str>,
) -> rusqlite::Result<Vec<Leg>> {
    let mut found = legs(conn, mode, strategy)?;
    let undecided: HashSet<Contract> = found
        .iter()
        .filter(|leg| leg.undecided())
        .map(|leg| leg.contract.clone())
        .collect();
    found.retain(|leg| leg.undecided() || !undecided.contains(&leg.contract));
    Ok(found)
}

/// One strategy's legs in one contract that count in `mode`.
pub(super) fn legs_of(
    conn: &Connection,
    contract: &Contract,
    mode: RunMode,
) -> rusqlite::Result<Vec<Leg>> {
    conn.prepare(&format!(
        "{LEG} WHERE p.mode IN (?1, 'undecided') AND p.user_id = ?2 AND p.strategy = ?3 \
         AND p.symbol = ?4 AND p.exchange = ?5 AND p.product = ?6 ORDER BY p.id"
    ))?
    .query_map(
        params![
            mode.as_str(),
            contract.user_id,
            contract.strategy,
            contract.symbol,
            contract.exchange,
            contract.product
        ],
        leg,
    )?
    .collect()
}

/// Every strategy's legs in one contract that count in `mode`: in all its
/// products where `product` is empty.
///
/// A leg without a product is in no position: an older version booked the
/// sandbox's Close as such a trade.
pub(super) fn legs_in(
    conn: &Connection,
    (symbol, exchange, product): &(String, String, String),
    mode: RunMode,
) -> rusqlite::Result<Vec<Leg>> {
    conn.prepare(&format!(
        "{LEG} WHERE p.mode IN (?1, 'undecided') AND p.symbol = ?2 AND p.exchange = ?3 \
         AND CASE ?4 WHEN '' THEN p.product <> '' ELSE p.product = ?4 END ORDER BY p.id"
    ))?
    .query_map(params![mode.as_str(), symbol, exchange, product], leg)?
    .collect()
}

/// A strategy's first leg in a contract and mode.
pub(super) fn insert_leg(
    conn: &Connection,
    contract: &Contract,
    mode: RunMode,
    f: &Figures,
    now: &str,
) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT INTO strategy_positions (user_id, strategy, symbol, exchange, product, mode, \
         quantity, average_price, realized_pnl, today_realized_pnl, trade_date, traded_on, \
         session_start_quantity, updated_at) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
        params![
            contract.user_id,
            contract.strategy,
            contract.symbol,
            contract.exchange,
            contract.product,
            mode.as_str(),
            f.quantity,
            f.average_price,
            f.realized_pnl,
            f.today_realized_pnl,
            f.trade_date,
            f.traded_on,
            f.session_start_quantity,
            now
        ],
    )?;
    Ok(())
}

/// What a position held of each leg when its close was recorded, by leg id,
/// less what was booked since. `None` for a leg whose part is not known.
pub(super) type LegsAtClose = Vec<(i64, Option<f64>)>;

/// An order a strategy placed, or one that closes a whole position.
#[derive(Debug, Clone)]
pub(super) struct Tag {
    pub id: i64,
    pub orderid: String,
    pub contract: Contract,
    /// It has no leg of its own: its fill ends the legs the strategies hold
    /// in its contract.
    pub closes_position: bool,
    pub legs_at_close: LegsAtClose,
    pub applied_quantity: f64,
    pub applied_notional: f64,
    pub created_at: String,
}

const TAG: &str = "SELECT id, orderid, user_id, strategy, symbol, exchange, product, \
     closes_position, legs_at_close, applied_quantity, applied_notional, created_at \
     FROM strategy_order_tags";

fn tag(r: &Row) -> rusqlite::Result<Tag> {
    Ok(Tag {
        id: r.get(0)?,
        orderid: r.get(1)?,
        contract: Contract {
            user_id: r.get(2)?,
            strategy: r.get(3)?,
            symbol: r.get(4)?,
            exchange: r.get(5)?,
            product: r.get(6)?,
        },
        closes_position: r.get(7)?,
        legs_at_close: read_legs_at_close(r.get::<_, Option<String>>(8)?.as_deref()),
        applied_quantity: r.get(9)?,
        applied_notional: r.get(10)?,
        created_at: r.get(11)?,
    })
}

/// Remember an order, unless its id is known in that mode. `ends` is what a
/// close has to end.
pub(super) fn insert_tag(
    conn: &Connection,
    order: &BookOrder,
    ends: Option<&LegsAtClose>,
    now: &str,
) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT OR IGNORE INTO strategy_order_tags (orderid, mode, user_id, strategy, symbol, \
         exchange, product, closes_position, legs_at_close, applied_quantity, applied_notional, \
         created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, 0, 0, ?10)",
        params![
            order.orderid,
            order.mode.as_str(),
            order.user_id,
            order.strategy,
            order.symbol,
            order.exchange,
            order.product,
            ends.is_some(),
            ends.map(legs_at_close_json),
            now
        ],
    )?;
    Ok(())
}

/// The tag of the order this id names in `mode`, or else an undecided one.
pub(super) fn order_tag(
    conn: &Connection,
    orderid: &str,
    mode: RunMode,
) -> rusqlite::Result<Option<Tag>> {
    conn.query_row(
        &format!(
            "{TAG} WHERE orderid = ?1 AND mode IN (?2, 'undecided') \
             ORDER BY mode = 'undecided' LIMIT 1"
        ),
        [orderid, mode.as_str()],
        tag,
    )
    .optional()
}

/// The orders of a mode that may have filled without the book: those it saw
/// no fill for, and the closes. One in no contract is only a name.
pub(super) fn unfilled_tags(conn: &Connection, mode: RunMode) -> rusqlite::Result<Vec<Tag>> {
    conn.prepare(&format!(
        "{TAG} WHERE mode = ?1 AND (applied_quantity = 0 OR closes_position) AND symbol <> '' \
         ORDER BY id"
    ))?
    .query_map([mode.as_str()], tag)?
    .collect()
}

/// The orders these ids name in `mode`, one from before Live and Sandbox were
/// kept apart under its undecided tag. An order's own mode comes last.
pub(super) fn tags_of(
    conn: &Connection,
    mode: RunMode,
    orderids: &[String],
) -> rusqlite::Result<Vec<Tag>> {
    let asked = Value::from(orderids).to_string();
    conn.prepare(&format!(
        "{TAG} WHERE mode IN (?1, 'undecided') \
         AND orderid IN (SELECT value FROM json_each(?2)) ORDER BY mode = ?1"
    ))?
    .query_map([mode.as_str(), asked.as_str()], tag)?
    .collect()
}

/// The orders of `strategies` in `symbols` that something was booked of, and
/// every close there, newest first.
pub(super) fn filled_tags(
    conn: &Connection,
    mode: RunMode,
    strategies: &[&str],
    symbols: &[&str],
) -> rusqlite::Result<Vec<Tag>> {
    let list = |names: &[&str]| Value::from(names.to_vec()).to_string();
    conn.prepare(&format!(
        "{TAG} WHERE mode = ?1 AND applied_quantity > 0 \
         AND symbol IN (SELECT value FROM json_each(?2)) \
         AND (closes_position OR strategy IN (SELECT value FROM json_each(?3))) ORDER BY id DESC"
    ))?
    .query_map(params![mode.as_str(), list(symbols), list(strategies)], tag)?
    .collect()
}

/// `legs_at_close` as it is stored: the web's object, leg id to quantity.
pub(super) fn legs_at_close_json(legs: &LegsAtClose) -> String {
    let object: Map<String, Value> = legs
        .iter()
        .map(|(id, part)| (id.to_string(), Value::from(*part)))
        .collect();
    Value::Object(object).to_string()
}

fn read_legs_at_close(text: Option<&str>) -> LegsAtClose {
    let read = text.and_then(|t| serde_json::from_str::<Map<String, Value>>(t).ok());
    let mut legs: LegsAtClose = read
        .unwrap_or_default()
        .iter()
        .filter_map(|(id, part)| Some((id.parse().ok()?, part.as_f64())))
        .collect();
    legs.sort_by_key(|(id, _)| *id);
    legs
}
