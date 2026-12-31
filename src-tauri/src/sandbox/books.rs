//! The replies of the position book and the trade book (web
//! `sandbox/position_manager.py` `get_open_positions`, `get_tradebook`).

use super::clock::display_seconds;
use super::contract_size::{contract_size, traded_size, SIZE_UNKNOWN};
use super::core::Core;
use super::db::{PositionRow, TradeRow};
use super::funds;
use super::replies::{
    PositionbookReply, PositionbookRow, TradebookReply, TradebookRow, ANALYZE, SUCCESS,
};
use super::types::{float, money, pct, shown_price};
use rusqlite::{params, Connection};
use rust_decimal::Decimal;

/// Build the web position book from session rows.
pub(crate) fn positionbook_reply(core: &Core, rows: &[PositionRow]) -> PositionbookReply {
    let mut data = Vec::with_capacity(rows.len());
    let mut total_unrealized = Decimal::ZERO;
    let mut total_today_realized = Decimal::ZERO;
    let mut total_pnl_today = Decimal::ZERO;
    for p in rows {
        let unrealized = p.pnl;
        let today = p.today_realized_pnl;
        let pos_total = if p.quantity != 0 {
            total_unrealized += unrealized;
            today + unrealized
        } else {
            today
        };
        total_today_realized += today;
        total_pnl_today += pos_total;
        let size = contract_size(core, p);
        let open = p.quantity != 0;
        let (pct_v, avg) = if open {
            let investment =
                funds::notional(p.quantity, p.average_price, size.unwrap_or_default()).abs();
            let pc = if investment > Decimal::ZERO {
                pos_total / investment * Decimal::ONE_HUNDRED
            } else {
                Decimal::ZERO
            };
            (pc, shown_price(p.average_price, &p.exchange))
        } else {
            (Decimal::ZERO, 0.0)
        };
        data.push(PositionbookRow {
            symbol: p.symbol.clone(),
            exchange: p.exchange.clone(),
            product: p.product.as_str().to_string(),
            quantity: p.quantity,
            average_price: avg,
            ltp: shown_price(p.ltp.unwrap_or_default(), &p.exchange),
            pnl: money(pos_total),
            pnlpercent: pct(pct_v),
            unrealized_pnl: money(unrealized),
            today_realized_pnl: money(today),
            total_pnl_today: money(pos_total),
            lot_size: size.map(float),
            waiting: open && core.symbol(&p.symbol, &p.exchange).is_none(),
            message: if open && size.is_none() {
                SIZE_UNKNOWN
            } else {
                ""
            },
        });
    }
    PositionbookReply {
        status: SUCCESS,
        data,
        total_pnl: money(total_pnl_today),
        total_unrealized_pnl: money(total_unrealized),
        total_today_realized_pnl: money(total_today_realized),
        total_pnl_today: money(total_pnl_today),
        mode: ANALYZE,
    }
}

/// The user's trades from `since` on, newest first.
pub(crate) fn trades_since(
    conn: &Connection,
    user: &str,
    since: &str,
) -> rusqlite::Result<Vec<TradeRow>> {
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT {} FROM sandbox_trades WHERE user_id = ?1 AND trade_timestamp >= ?2
         ORDER BY trade_timestamp DESC, id DESC",
        TradeRow::COLUMNS
    ))?;
    let rows = stmt.query_map(params![user, since], TradeRow::from_row)?;
    rows.collect()
}

/// The trade book. Trade value is the trade's notional, contract value
/// included.
pub(crate) fn tradebook_reply(core: &Core, trades: &[TradeRow]) -> TradebookReply {
    let data = trades
        .iter()
        .map(|t| {
            let price = shown_price(t.price, &t.exchange);
            let size =
                traded_size(t).unwrap_or_else(|| core.contract_value(&t.symbol, &t.exchange));
            TradebookRow {
                tradeid: t.tradeid.clone(),
                orderid: t.orderid.clone(),
                symbol: t.symbol.clone(),
                exchange: t.exchange.clone(),
                action: t.action.clone(),
                quantity: t.quantity,
                average_price: price,
                price,
                trade_value: money(funds::notional(t.quantity, t.price, size)),
                product: t.product.clone(),
                strategy: t.strategy.clone().unwrap_or_default(),
                timestamp: display_seconds(&t.trade_timestamp),
            }
        })
        .collect();
    TradebookReply {
        status: SUCCESS,
        data,
        mode: ANALYZE,
    }
}
