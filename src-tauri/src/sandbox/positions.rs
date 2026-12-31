//! Positions: fill netting, the session's positions with MTM, and closing a
//! position (web `sandbox/position_manager.py`,
//! `execution_engine._update_position`). The books' replies are built in
//! `books`; expired contracts are settled in `expiry`.

use super::clock::{parse_ts, ts};
use super::config::SandboxConfig;
use super::contract_size::{contract_size, FillSizes};
use super::core::{blocking, Core};
use super::db::{OrderRow, PositionRow};
use super::events::SQUARE_OFF;
use super::expiry::{is_contract_expired_now, settle_expired};
use super::funds;
use super::locks::PositionKey;
use super::replies::OrderMessage;
use super::session;
use super::types::{
    dec_to_db, Action, PriceType, Product, SandboxError, SbResult, SymbolKey, AVG_DIGITS, AVG_DP,
    CRYPTO, MARGIN_DP, PCT_DP,
};
use crate::quantity::Quantity;
use rusqlite::{params, Connection, OptionalExtension};
use rust_decimal::{Decimal, RoundingStrategy};
use std::collections::HashMap;
use std::sync::Arc;

// ---------------------------------------------------------------------------
// SQL
// ---------------------------------------------------------------------------

pub fn get(
    conn: &Connection,
    user: &str,
    symbol: &str,
    exchange: &str,
    product: &str,
) -> rusqlite::Result<Option<PositionRow>> {
    conn.query_row(
        &format!(
            "SELECT {} FROM sandbox_positions WHERE user_id = ?1 AND symbol = ?2 AND exchange = ?3 AND product = ?4",
            PositionRow::COLUMNS
        ),
        params![user, symbol, exchange, product],
        PositionRow::from_row,
    )
    .optional()
}

pub fn get_by_id(conn: &Connection, id: i64) -> rusqlite::Result<Option<PositionRow>> {
    conn.query_row(
        &format!(
            "SELECT {} FROM sandbox_positions WHERE id = ?1",
            PositionRow::COLUMNS
        ),
        params![id],
        PositionRow::from_row,
    )
    .optional()
}

pub fn list_user(conn: &Connection, user: &str) -> rusqlite::Result<Vec<PositionRow>> {
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT {} FROM sandbox_positions WHERE user_id = ?1 ORDER BY id",
        PositionRow::COLUMNS
    ))?;
    let rows = stmt.query_map(params![user], PositionRow::from_row)?;
    rows.collect()
}

/// Every open position (all users), optionally of one product.
pub fn list_open(
    conn: &Connection,
    product: Option<Product>,
) -> rusqlite::Result<Vec<PositionRow>> {
    let sql = match product {
        Some(_) => format!(
            "SELECT {} FROM sandbox_positions WHERE quantity != 0 AND product = ?1 ORDER BY id",
            PositionRow::COLUMNS
        ),
        None => format!(
            "SELECT {} FROM sandbox_positions WHERE quantity != 0 ORDER BY id",
            PositionRow::COLUMNS
        ),
    };
    let mut stmt = conn.prepare_cached(&sql)?;
    let rows = match product {
        Some(p) => stmt.query_map(params![p.as_str()], PositionRow::from_row)?,
        None => stmt.query_map([], PositionRow::from_row)?,
    };
    rows.collect()
}

fn insert(conn: &Connection, p: &PositionRow) -> rusqlite::Result<i64> {
    conn.execute(
        "INSERT INTO sandbox_positions (user_id, symbol, exchange, product, quantity, average_price,
           ltp, pnl, pnl_percent, accumulated_realized_pnl, today_realized_pnl, margin_blocked,
           contract_value, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
        params![
            p.user_id,
            p.symbol,
            p.exchange,
            p.product.as_str(),
            p.quantity,
            dec_to_db(p.average_price),
            p.ltp.map(dec_to_db),
            dec_to_db(p.pnl),
            dec_to_db(p.pnl_percent),
            dec_to_db(p.accumulated_realized_pnl),
            dec_to_db(p.today_realized_pnl),
            dec_to_db(p.margin_blocked),
            p.contract_value.map(dec_to_db),
            p.created_at,
            p.updated_at
        ],
    )?;
    Ok(conn.last_insert_rowid())
}

/// Write every mutable column of a position.
pub fn save(conn: &Connection, p: &PositionRow) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE sandbox_positions SET quantity = ?1, average_price = ?2, ltp = ?3, pnl = ?4,
           pnl_percent = ?5, accumulated_realized_pnl = ?6, today_realized_pnl = ?7,
           margin_blocked = ?8, contract_value = ?9, updated_at = ?10
         WHERE id = ?11",
        params![
            p.quantity,
            dec_to_db(p.average_price),
            p.ltp.map(dec_to_db),
            dec_to_db(p.pnl),
            dec_to_db(p.pnl_percent),
            dec_to_db(p.accumulated_realized_pnl),
            dec_to_db(p.today_realized_pnl),
            dec_to_db(p.margin_blocked),
            p.contract_value.map(dec_to_db),
            p.updated_at,
            p.id
        ],
    )?;
    Ok(())
}

/// Claim a position row for settlement if it still holds `quantity` (web
/// `claim_position_for_settlement`). Inside the engine's transactions this is
/// a re-check; it is kept so settlement never acts on a row that moved.
pub fn claim_for_settlement(
    conn: &Connection,
    id: i64,
    quantity: Quantity,
) -> rusqlite::Result<bool> {
    let n = conn.execute(
        "UPDATE sandbox_positions SET quantity = quantity WHERE id = ?1 AND quantity = ?2",
        params![id, quantity],
    )?;
    Ok(n == 1)
}

// ---------------------------------------------------------------------------
// P&L arithmetic
// ---------------------------------------------------------------------------

/// Realized P&L of closing `close_qty` of a position of sign `old_qty`.
pub fn realized_pnl(
    old_qty: Quantity,
    avg: Decimal,
    close_qty: Quantity,
    price: Decimal,
    cv: Decimal,
) -> Decimal {
    let q = Decimal::from(close_qty.abs());
    if old_qty > 0 {
        (price - avg) * q * cv
    } else {
        (avg - price) * q * cv
    }
}

/// Unrealized P&L of an open position at `ltp`.
pub fn unrealized_pnl(qty: Quantity, avg: Decimal, ltp: Decimal, cv: Decimal) -> Decimal {
    (ltp - avg) * Decimal::from(qty) * cv
}

/// Directional P&L percentage at `ltp`.
pub fn pnl_percent(qty: Quantity, avg: Decimal, ltp: Decimal) -> Decimal {
    if avg <= Decimal::ZERO {
        return Decimal::ZERO;
    }
    let p = (ltp - avg) / avg * Decimal::ONE_HUNDRED;
    let p = if qty >= 0 { p } else { -p };
    p.round_dp(PCT_DP)
}

/// The price an order's margin was computed at.
pub fn margin_price(order: &OrderRow) -> Decimal {
    match order.price_type {
        PriceType::Market | PriceType::Limit => order.price.unwrap_or(Decimal::ZERO),
        PriceType::Sl | PriceType::SlM => order.trigger_price.unwrap_or(Decimal::ZERO),
    }
}

/// Margin the position needs from filling `order` against a position of
/// `position_qty`: the part of the order that opens or adds exposure, priced
/// as the order's margin is priced. Zero for the part that reduces the
/// position and for an order that blocks no margin (a CNC sale).
///
/// An exit placed against a position blocks nothing; if another order has
/// closed that position by the time the exit fills, the exit opens a new one
/// and this is what that position must hold.
pub fn margin_needed_at_fill(
    cfg: &SandboxConfig,
    order: &OrderRow,
    position_qty: Quantity,
    cv: Decimal,
) -> Decimal {
    if !funds::blocks_margin(&order.symbol, &order.exchange, order.product, order.action) {
        return Decimal::ZERO;
    }
    let signed = order.action.signed(order.quantity);
    let opening = if position_qty == 0 || position_qty.signum() == signed.signum() {
        signed.abs()
    } else {
        (signed.abs() - position_qty.abs()).max(Quantity::ZERO)
    };
    if opening == 0 {
        return Decimal::ZERO;
    }
    funds::margin_required(
        cfg,
        &order.symbol,
        &order.exchange,
        order.product,
        order.action,
        funds::notional(opening, margin_price(order), cv),
    )
}

// ---------------------------------------------------------------------------
// Netting
// ---------------------------------------------------------------------------

/// What a fill did to the position and the funds.
#[derive(Debug, Clone, PartialEq)]
pub struct FillEffect {
    pub position: PositionRow,
    pub realized_pnl: Decimal,
    /// Margin returned to available cash by this fill.
    pub released: Decimal,
}

/// A new position opened by a fill, holding `margin` and keeping the
/// contract size `size`.
fn new_position(
    order: &OrderRow,
    signed: Quantity,
    price: Decimal,
    (margin, size): (Decimal, Option<Decimal>),
    now: &str,
) -> PositionRow {
    PositionRow {
        id: 0,
        user_id: order.user_id.clone(),
        symbol: order.symbol.clone(),
        exchange: order.exchange.clone(),
        product: order.product,
        quantity: signed,
        average_price: price,
        ltp: Some(price),
        pnl: Decimal::ZERO,
        pnl_percent: Decimal::ZERO,
        accumulated_realized_pnl: Decimal::ZERO,
        today_realized_pnl: Decimal::ZERO,
        margin_blocked: margin,
        contract_value: size,
        created_at: now.to_string(),
        updated_at: now.to_string(),
    }
}

/// An average as a position keeps it: to eight places, and on a crypto
/// exchange to fifteen digits, since a coin's whole price can lie behind the
/// eighth place.
fn average(price: Decimal, exchange: &str) -> Decimal {
    if exchange == CRYPTO {
        price.round_sf(AVG_DIGITS).unwrap_or(price)
    } else {
        price.round_dp(AVG_DP)
    }
}

/// Nets a fill into an existing position (reopen, full close, add, reduce
/// or reverse; see `apply_fill`). Answers the realized P&L and the margin
/// the closed part gives up; `opened` is what the rest takes.
fn net_fill(
    p: &mut PositionRow,
    order: &OrderRow,
    price: Decimal,
    sizes: &FillSizes,
    opened: Decimal,
) -> (Decimal, Decimal) {
    let signed = order.action.signed(order.quantity);
    let mut realized = Decimal::ZERO;
    let old = p.quantity;
    let fin = old + signed;
    let reduces = old != 0 && old.signum() != signed.signum();
    let mut closed = Decimal::ZERO;
    if old == 0 {
        p.margin_blocked = Decimal::ZERO;
    }
    if reduces {
        let closing = old.abs().min(signed.abs());
        realized = realized_pnl(old, p.average_price, closing, price, sizes.closed());
        p.accumulated_realized_pnl += realized;
        p.today_realized_pnl += realized;
        closed = if closing == old.abs() {
            p.margin_blocked
        } else {
            (p.margin_blocked * Decimal::from(closing) / Decimal::from(old.abs()))
                .round_dp_with_strategy(MARGIN_DP, RoundingStrategy::MidpointAwayFromZero)
        };
    } else if old != 0 {
        let total_qty = Decimal::from(old.abs() + signed.abs());
        let value =
            Decimal::from(old.abs()) * p.average_price + Decimal::from(signed.abs()) * price;
        p.average_price = average(value / total_qty, &p.exchange);
    }
    // Reopened or reversed: the average and the size start again with this
    // fill.
    let starts_anew = old == 0 || (reduces && signed.abs() > old.abs());
    if starts_anew {
        p.average_price = price;
    }
    if starts_anew || p.contract_value.is_none() {
        p.contract_value = sizes.kept();
    }
    p.quantity = fin;
    p.margin_blocked += opened - closed;
    if fin == 0 {
        p.pnl = p.today_realized_pnl;
        p.pnl_percent = Decimal::ZERO;
    }
    (realized, closed)
}

/// Releases a fill's margin and books its realized P&L (never releasing
/// more than is reserved). Answers the margin released, zero when the
/// funds could not be settled.
fn settle_fill_funds(
    conn: &Connection,
    cfg: &SandboxConfig,
    user: &str,
    now: &str,
    (release_amount, realized): (Decimal, Decimal),
) -> rusqlite::Result<Decimal> {
    let mut released = Decimal::ZERO;
    if release_amount > Decimal::ZERO || realized != Decimal::ZERO {
        let capital = cfg.starting_capital;
        let outcome = funds::apply(conn, user, capital, now, |f| {
            let amount = if release_amount > f.used_margin {
                tracing::error!(
                    "Sandbox fill tried to release {} with only {} reserved; releasing what is reserved",
                    release_amount,
                    f.used_margin
                );
                f.used_margin
            } else {
                release_amount
            };
            funds::release(f, amount.max(Decimal::ZERO), realized, true)
        })?;
        match outcome {
            Ok(_) => released = release_amount,
            Err(r) => tracing::error!("Sandbox fill could not settle funds: {}", r.0),
        }
    }
    Ok(released)
}

/// Apply a filled order to its position and to the funds, in the caller's
/// transaction (web `_stage_position`). `opened` is what the part of the
/// order that opens exposure needs ([`margin_needed_at_fill`]), and
/// `order.margin_blocked` already includes anything the fill itself had to
/// block for it.
///
/// The closed part gives up its share of the position's margin, the opened
/// part takes `opened`, and what the order reserved beyond that goes back to
/// the available balance. So after every fill `used_margin` equals the margin
/// the books hold, and a position holds what its own quantity needs.
pub(crate) fn apply_fill(
    conn: &Connection,
    cfg: &SandboxConfig,
    order: &OrderRow,
    price: Decimal,
    (sizes, opened): (&FillSizes, Decimal),
    now: &str,
) -> rusqlite::Result<FillEffect> {
    let user = &order.user_id;
    let signed = order.action.signed(order.quantity);
    let existing = get(
        conn,
        user,
        &order.symbol,
        &order.exchange,
        order.product.as_str(),
    )?;

    let mut realized = Decimal::ZERO;
    let mut closed = Decimal::ZERO;

    let position = match existing {
        None => {
            let mut p = new_position(order, signed, price, (opened, sizes.kept()), now);
            p.id = insert(conn, &p)?;
            p
        }
        Some(mut p) => {
            (realized, closed) = net_fill(&mut p, order, price, sizes, opened);
            p.ltp = Some(price);
            if p.quantity != 0 {
                p.pnl = sizes.mark(&p).map_or(Decimal::ZERO, |size| {
                    unrealized_pnl(p.quantity, p.average_price, price, size)
                });
                p.pnl_percent = pnl_percent(p.quantity, p.average_price, price);
            }
            p.updated_at = now.to_string();
            save(conn, &p)?;
            p
        }
    };

    let unused = order.margin_blocked - opened;
    let released = settle_fill_funds(conn, cfg, user, now, (closed + unused, realized))?;

    Ok(FillEffect {
        position,
        realized_pnl: realized,
        released,
    })
}

// ---------------------------------------------------------------------------
// Position book
// ---------------------------------------------------------------------------

/// Rows of the current session, after the catch-up reset of stale
/// `today_realized_pnl` and expired-contract settlement (web
/// `get_open_positions` before MTM).
fn session_positions(
    conn: &Connection,
    core: &Core,
    cfg: &SandboxConfig,
) -> rusqlite::Result<Vec<PositionRow>> {
    let now = core.now();
    let boundary = session::last_session_expiry(now, core.opts.session_expiry);
    let boundary_s = ts(boundary);
    let mut out = Vec::new();
    for mut p in list_user(conn, core.user())? {
        let updated = parse_ts(&p.updated_at).unwrap_or(now);
        if p.today_realized_pnl != Decimal::ZERO && updated < boundary {
            // Catch-up reset that leaves updated_at alone, so yesterday's
            // closed rows stay hidden.
            conn.execute(
                "UPDATE sandbox_positions SET today_realized_pnl = '0' WHERE id = ?1",
                params![p.id],
            )?;
            p.today_realized_pnl = Decimal::ZERO;
        }
        let include = if p.updated_at.as_str() >= boundary_s.as_str() {
            p.quantity != 0 || p.today_realized_pnl != Decimal::ZERO
        } else {
            p.product == Product::Nrml && p.quantity != 0
        };
        if include {
            out.push(p);
        }
    }
    let now_s = ts(now);
    let mut settled = Vec::with_capacity(out.len());
    for p in out {
        if p.quantity != 0 && is_contract_expired_now(core, &p.symbol, &p.exchange, now, cfg) {
            settle_expired(conn, core, cfg, &p, &now_s)?;
            if let Some(fresh) = get_by_id(conn, p.id)? {
                settled.push(fresh);
                continue;
            }
        }
        settled.push(p);
    }
    Ok(settled)
}

/// Write MTM for open positions from `quotes` and set funds unrealized P&L
/// to the total over the given open rows. Leaves `updated_at` alone.
fn write_mtm(
    conn: &Connection,
    core: &Core,
    cfg: &SandboxConfig,
    rows: &mut [PositionRow],
    quotes: &HashMap<SymbolKey, Decimal>,
    set_funds: bool,
) -> rusqlite::Result<()> {
    let mut total = Decimal::ZERO;
    for p in rows.iter_mut() {
        if p.quantity == 0 {
            continue;
        }
        if let Some(ltp) = quotes.get(&SymbolKey::new(p.symbol.clone(), p.exchange.clone())) {
            // A position whose contract size is not known keeps its last mark.
            let size = contract_size(core, p).filter(|_| *ltp > Decimal::ZERO);
            if let Some(size) = size {
                p.ltp = Some(*ltp);
                p.pnl = unrealized_pnl(p.quantity, p.average_price, *ltp, size);
                p.pnl_percent = pnl_percent(p.quantity, p.average_price, *ltp);
                conn.execute(
                    "UPDATE sandbox_positions SET ltp = ?1, pnl = ?2, pnl_percent = ?3 WHERE id = ?4",
                    params![dec_to_db(*ltp), dec_to_db(p.pnl), dec_to_db(p.pnl_percent), p.id],
                )?;
            }
        }
        total += p.pnl;
    }
    if set_funds {
        let now = core.now_ts();
        let _ = funds::apply(conn, core.user(), cfg.starting_capital, &now, |f| {
            Ok(funds::set_unrealized(f, total))
        })?;
    }
    Ok(())
}

/// Update MTM for every open position on one symbol from a tick (all
/// users); funds unrealized is recomputed for the affected users.
pub(crate) fn mtm_from_tick(
    conn: &Connection,
    core: &Core,
    key: &SymbolKey,
    ltp: Decimal,
) -> rusqlite::Result<usize> {
    let cfg = super::config::SandboxConfig::load(conn)?;
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT {} FROM sandbox_positions WHERE symbol = ?1 AND exchange = ?2 AND quantity != 0",
        PositionRow::COLUMNS
    ))?;
    let mut rows: Vec<PositionRow> = stmt
        .query_map(params![key.symbol, key.exchange], PositionRow::from_row)?
        .collect::<rusqlite::Result<_>>()?;
    drop(stmt);
    if rows.is_empty() {
        return Ok(0);
    }
    let mut quotes = HashMap::new();
    quotes.insert(key.clone(), ltp);
    write_mtm(conn, core, &cfg, &mut rows, &quotes, false)?;
    let now = core.now_ts();
    let users: std::collections::BTreeSet<String> =
        rows.iter().map(|p| p.user_id.clone()).collect();
    for user in users {
        let all = list_user(conn, &user)?;
        let total: Decimal = all.iter().filter(|p| p.quantity != 0).map(|p| p.pnl).sum();
        let _ = funds::apply(conn, &user, cfg.starting_capital, &now, |f| {
            Ok(funds::set_unrealized(f, total))
        })?;
    }
    Ok(rows.len())
}

/// The session's positions, priced (web `get_open_positions(update_mtm)`).
pub(crate) async fn open_positions(
    core: &Arc<Core>,
    update_mtm: bool,
) -> SbResult<(Vec<PositionRow>, SandboxConfig)> {
    let (rows, cfg) = blocking(core, |c| {
        c.db.with_tx(|tx| {
            let cfg = SandboxConfig::load(tx)?;
            let rows = session_positions(tx, c, &cfg)?;
            Ok::<_, SandboxError>((rows, cfg))
        })
    })
    .await?;
    if !update_mtm {
        return Ok((rows, cfg));
    }
    let keys: Vec<SymbolKey> = {
        let mut k: Vec<SymbolKey> = rows
            .iter()
            .filter(|p| p.quantity != 0)
            .map(|p| SymbolKey::new(p.symbol.clone(), p.exchange.clone()))
            .collect();
        k.sort();
        k.dedup();
        k
    };
    let quotes: HashMap<SymbolKey, Decimal> = if keys.is_empty() {
        HashMap::new()
    } else {
        core.quotes
            .quotes(&keys)
            .await
            .into_iter()
            .map(|(k, q)| (k, q.ltp))
            .collect()
    };
    let rows = blocking(core, move |c| {
        c.db.with_tx(|tx| {
            let cfg = SandboxConfig::load(tx)?;
            let mut rows = rows;
            // Re-read so MTM never overwrites a fill that landed meanwhile.
            let mut fresh = Vec::with_capacity(rows.len());
            for p in rows.drain(..) {
                fresh.push(get_by_id(tx, p.id)?.unwrap_or(p));
            }
            write_mtm(tx, c, &cfg, &mut fresh, &quotes, true)?;
            Ok::<_, SandboxError>(fresh)
        })
    })
    .await?;
    Ok((rows, cfg))
}

/// How a request to close a position ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloseOutcome {
    /// The position is flat.
    Filled,
    /// A close order rests until a usable price arrives (no quote, or a
    /// quote outside its own day range).
    Pending,
    /// The close order was refused when it tried to fill.
    Failed,
}

/// A close request's reply and what it did.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct CloseResult {
    pub reply: OrderMessage,
    pub outcome: CloseOutcome,
    /// Whether this request placed a new order (`false` when it returned a
    /// close that was already pending).
    pub placed: bool,
}

/// Resting MARKET orders on `action`'s side of one position: closes that are
/// waiting for a price. Oldest first.
fn pending_market_exits(
    conn: &Connection,
    user: &str,
    symbol: &str,
    exchange: &str,
    product: &str,
    action: Action,
) -> rusqlite::Result<Vec<OrderRow>> {
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT {} FROM sandbox_orders WHERE user_id = ?1 AND symbol = ?2 AND exchange = ?3
           AND product = ?4 AND action = ?5 AND price_type = 'MARKET'
           AND order_status IN ('open','trigger pending') ORDER BY id",
        OrderRow::COLUMNS
    ))?;
    let rows = stmt.query_map(
        params![user, symbol, exchange, product, action.as_str()],
        OrderRow::from_row,
    )?;
    rows.collect()
}

/// Close one position with a MARKET order tagged `AUTO_SQUARE_OFF`, holding
/// the position's lock across the read and the order.
pub(crate) async fn close_position(
    core: &Arc<Core>,
    symbol: &str,
    exchange: &str,
    product: &str,
) -> SbResult<OrderMessage> {
    Ok(close_position_outcome(core, symbol, exchange, product)
        .await?
        .reply)
}

/// The open position and the side that closes it, with the MARKET closes
/// already resting for it; `None` when it is flat or absent.
async fn read_open_position(
    core: &Arc<Core>,
    symbol: &str,
    exchange: &str,
    product: &str,
) -> SbResult<Option<(PositionRow, Action, Vec<OrderRow>)>> {
    let (s, e, p) = (
        symbol.to_string(),
        exchange.to_string(),
        product.to_string(),
    );
    blocking(core, move |c| {
        Ok(c.db.with_conn(|conn| -> rusqlite::Result<_> {
            let Some(pos) = get(conn, c.user(), &s, &e, &p)?.filter(|row| row.quantity != 0) else {
                return Ok(None);
            };
            let action = if pos.quantity > 0 {
                Action::Sell
            } else {
                Action::Buy
            };
            let exits = pending_market_exits(conn, c.user(), &s, &e, &p, action)?;
            Ok(Some((pos, action, exits)))
        })?)
    })
    .await
}

/// Whether the closes that wait for a price cover all of an open position.
pub(super) async fn close_is_pending(
    core: &Arc<Core>,
    symbol: &str,
    exchange: &str,
    product: &str,
) -> SbResult<bool> {
    let read = read_open_position(core, symbol, exchange, product).await?;
    Ok(read.is_some_and(|(pos, _, exits)| in_orders(&exits) >= pos.quantity.abs()))
}

fn in_orders(exits: &[OrderRow]) -> Quantity {
    exits.iter().map(|o| o.quantity).sum()
}

/// Resting closes already cover the whole position: the latest one is
/// the answer and nothing more is placed.
fn close_already_pending(
    symbol: &str,
    exchange: &str,
    product: &str,
    exits: &[OrderRow],
) -> CloseResult {
    let orderid = exits.last().map(|o| o.orderid.clone()).unwrap_or_default();
    tracing::info!(
        "Close of {} {} {} is already pending as order {}",
        symbol,
        exchange,
        product,
        orderid
    );
    CloseResult {
        reply: OrderMessage::new(
            orderid,
            format!(
                "Position close order for {symbol} is already placed and fills when a price is available"
            ),
        ),
        outcome: CloseOutcome::Pending,
        placed: false,
    }
}

/// What the close order did: filled (the position is flat), pending
/// (it, or an earlier close, still waits for a price) or failed.
async fn close_outcome(
    core: &Arc<Core>,
    (symbol, exchange, product): (&str, &str, &str),
    id: String,
    covered: Quantity,
) -> SbResult<CloseOutcome> {
    let (s, e, p) = (
        symbol.to_string(),
        exchange.to_string(),
        product.to_string(),
    );
    blocking(core, move |c| {
        Ok(c.db.with_conn(|conn| -> rusqlite::Result<_> {
            let flat = get(conn, c.user(), &s, &e, &p)?
                .map(|row| row.quantity == 0)
                .unwrap_or(true);
            let order = super::orders::get_by_orderid(conn, c.user(), &id)?;
            Ok(if flat {
                CloseOutcome::Filled
            } else if order.map(|o| o.order_status.is_pending()).unwrap_or(false) {
                CloseOutcome::Pending
            } else if covered > 0 {
                // This close filled; an earlier one still waits for a price.
                CloseOutcome::Pending
            } else {
                CloseOutcome::Failed
            })
        })?)
    })
    .await
}

/// [`close_position`], reporting whether the position is flat, still
/// waiting on a close order, or the close was refused.
///
/// A MARKET close rests when there is no usable price. Asking again while it
/// rests returns that close instead of placing another: a second exit for the
/// same quantity would, once prices return, close the position and then open
/// the opposite one. Only the quantity no resting close covers is ordered.
pub(crate) async fn close_position_outcome(
    core: &Arc<Core>,
    symbol: &str,
    exchange: &str,
    product: &str,
) -> SbResult<CloseResult> {
    let guard = core
        .locks
        .lock(PositionKey::new(core.user(), exchange, symbol, product))
        .await;
    let read = read_open_position(core, symbol, exchange, product).await?;
    let Some((pos, action, exits)) = read else {
        return Err(SandboxError::not_found(format!(
            "No open position found for {symbol}"
        )));
    };
    let covered = in_orders(&exits);
    let remaining = pos.quantity.abs() - covered;
    if remaining <= 0 {
        return Ok(close_already_pending(symbol, exchange, product, &exits));
    }
    let req = super::orders::OrderRequest {
        symbol: symbol.to_string(),
        exchange: exchange.to_string(),
        action: action.as_str().to_string(),
        quantity: remaining,
        price: None,
        trigger_price: None,
        price_type: "MARKET".to_string(),
        product: product.to_string(),
        strategy: SQUARE_OFF.to_string(),
    };
    let placed = super::placement::place_locked(core, &guard, req, None, None).await?;
    let outcome = close_outcome(
        core,
        (symbol, exchange, product),
        placed.orderid.clone(),
        covered,
    )
    .await?;
    Ok(CloseResult {
        reply: OrderMessage::new(
            placed.orderid,
            format!("Position close order placed for {symbol}"),
        ),
        outcome,
        placed: true,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_decimal_macros::dec;

    #[test]
    fn pnl_formulas() {
        assert_eq!(
            realized_pnl(10.into(), dec!(100), 4.into(), dec!(110), dec!(1)),
            dec!(40)
        );
        assert_eq!(
            realized_pnl((-10).into(), dec!(100), 4.into(), dec!(110), dec!(1)),
            dec!(-40)
        );
        assert_eq!(
            unrealized_pnl((-10).into(), dec!(100), dec!(90), dec!(1)),
            dec!(100)
        );
        assert_eq!(pnl_percent((-10).into(), dec!(100), dec!(90)), dec!(10));
        assert_eq!(pnl_percent(10.into(), dec!(0), dec!(90)), dec!(0));
    }
}
