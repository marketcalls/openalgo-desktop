//! Which mode the legs and orders of an older version were in (web
//! `database/strategy_book_migration.py`).
//!
//! The rows already there say nothing about the mode, so it is worked out
//! from what OpenAlgo recorded elsewhere, and a row is given a mode only when
//! every trace of it points the same way:
//!
//! * the sandbox's own orders: an id found there is a Sandbox order;
//! * the form of the id: a sandbox id is always 14 digits, the date first
//!   (YYMMDD), so an id of any other form is a broker's. The reverse proves
//!   nothing, because some brokers number their orders the same way;
//! * the order logs, which are two tables, one per mode, and outlive both a
//!   sandbox reset and the book's own order tags.
//!
//! The rest stay undecided (`super::undecided`): an update must not change
//! what a strategy reads about a position it holds, or its exit would stop
//! firing, or its entry would buy a second time.
//!
//! The logs and the sandbox are files of their own, so this cannot be part of
//! the migration. It runs once, after the start, and looks only at what was
//! recorded before the migration. If any of it cannot be read nothing is
//! decided, so no leg is ever taken to be Live for want of the sandbox's
//! orders, and the next start tries again.
//!
//! Known limit, as on the web: sandbox trades older than the tag retention
//! are missed when both the sandbox was reset and the analyzer log was
//! cleared since.

use super::super::dispatch::RunMode;
use super::figures::Contract;
use super::rows;
use super::undecided::settle_leg;
use super::StrategyBook;
use crate::db::sqlite::logs::LogsDb;
use crate::db::sqlite::migrations::{is_applied, mark_applied};
use crate::error::{AppError, Result};
use crate::sandbox::SandboxDb;
use crate::state::AppState;
use chrono::NaiveDate;
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

/// Recorded in `migrations` once the rows were looked at.
const SORTED: &str = "111_strategy_book_modes_sorted";
/// The migration that left them undecided.
const MIGRATION: &str = "111_strategy_book_modes";

/// The logged calls that place orders. Others name an order id too, and one
/// of them (a status query) is answered in whichever mode OpenAlgo is in, not
/// the mode the order was sent in.
const PLACING: &str = "api_type IN ('placeorder', 'placesmartorder', 'basketorder', 'splitorder', \
     'optionsorder', 'optionsmultiorder')";

/// The modes something is known from.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Known {
    live: bool,
    sandbox: bool,
}

impl Known {
    fn add(&mut self, mode: RunMode) {
        match mode {
            RunMode::Live => self.live = true,
            RunMode::Sandbox => self.sandbox = true,
        }
    }

    /// The one mode every trace points to.
    fn only(self) -> Option<RunMode> {
        match (self.live, self.sandbox) {
            (true, false) => Some(RunMode::Live),
            (false, true) => Some(RunMode::Sandbox),
            _ => None,
        }
    }
}

/// An order tag the book does not know the mode of.
struct Order {
    id: i64,
    orderid: String,
    contract: Contract,
    booked: bool,
}

/// What there is to decide, and the traces of it.
#[derive(Default)]
struct Evidence {
    strategies: HashSet<String>,
    orders: HashMap<String, Known>,
    /// By strategy and symbol.
    contracts: HashMap<(String, String), Known>,
}

impl Evidence {
    fn of(undecided_orders: &[Order], strategies: HashSet<String>) -> Self {
        Self {
            strategies,
            orders: undecided_orders
                .iter()
                .map(|order| (order.orderid.clone(), Known::default()))
                .collect(),
            contracts: HashMap::new(),
        }
    }

    fn saw_order(&mut self, orderid: &str, mode: RunMode) {
        if let Some(known) = self.orders.get_mut(orderid) {
            known.add(mode);
        }
    }

    fn saw_contract(&mut self, strategy: &str, symbol: &str, mode: RunMode) {
        if self.strategies.contains(strategy) {
            let key = (strategy.to_string(), symbol.to_string());
            self.contracts.entry(key).or_default().add(mode);
        }
    }

    /// Take in one logged call.
    fn saw_call(&mut self, request: &Value, response: &Value, mode: RunMode) {
        let mut placed = Vec::new();
        values(response, "orderid", &mut placed);
        if placed.is_empty() || !request.is_object() {
            return;
        }
        for orderid in &placed {
            self.saw_order(orderid, mode);
        }
        let strategy = request["strategy"].as_str().unwrap_or_default().trim();
        let mut symbols = Vec::new();
        values(request, "symbol", &mut symbols);
        values(response, "symbol", &mut symbols);
        for symbol in &symbols {
            self.saw_contract(strategy, symbol, mode);
        }
    }

    fn mode_of_order(&self, orderid: &str) -> Option<RunMode> {
        let mut known = self.orders.get(orderid).copied().unwrap_or_default();
        if !may_be_sandbox_id(orderid) {
            known.add(RunMode::Live);
        }
        known.only()
    }

    /// `booked` are the modes of the orders known to have filled into the
    /// leg, `None` for one that is not known itself.
    fn mode_of_leg(&self, contract: &Contract, booked: &[Option<RunMode>]) -> Option<RunMode> {
        let key = (contract.strategy.clone(), contract.symbol.clone());
        let mut known = self.contracts.get(&key).copied().unwrap_or_default();
        for mode in booked {
            known.add((*mode)?);
        }
        known.only()
    }
}

/// Every non-empty text or number under `key`, at any depth of a logged
/// payload.
fn values(payload: &Value, key: &str, found: &mut Vec<String>) {
    match payload {
        Value::Object(fields) => {
            match fields.get(key) {
                Some(Value::String(text)) if !text.is_empty() => found.push(text.clone()),
                Some(Value::Number(number)) => found.push(number.to_string()),
                _ => {}
            }
            fields.values().for_each(|value| values(value, key, found));
        }
        Value::Array(items) => items.iter().for_each(|value| values(value, key, found)),
        _ => {}
    }
}

/// Whether the sandbox could have issued this id. A broker could have too.
fn may_be_sandbox_id(orderid: &str) -> bool {
    orderid.len() == 14
        && orderid.bytes().all(|b| b.is_ascii_digit())
        && NaiveDate::parse_from_str(&orderid[..6], "%y%m%d").is_ok()
}

impl StrategyBook {
    /// Decide the mode of every leg and order an older version left, where
    /// what is recorded elsewhere proves it. Once for a data folder.
    pub fn sort_undecided(&self, logs: &LogsDb, sandbox: &SandboxDb) -> Result<()> {
        let (orders, strategies, before) = {
            let conn = self.db.conn()?;
            if is_applied(&conn, SORTED)? {
                return Ok(());
            }
            let orders = undecided_orders(&conn)?;
            let mut strategies = undecided_strategies(&conn)?;
            strategies.extend(orders.iter().map(|order| order.contract.strategy.clone()));
            let before: Option<String> = conn
                .query_row(
                    "SELECT applied_at FROM migrations WHERE name = ?1",
                    [MIGRATION],
                    |r| r.get(0),
                )
                .optional()?;
            (orders, strategies, before.unwrap_or_default())
        };
        let mut evidence = Evidence::of(&orders, strategies);
        if !evidence.strategies.is_empty() {
            sandbox_orders(sandbox, &before, &mut evidence)?;
            let conn = logs.conn()?;
            logged_orders(&conn, "order_logs", RunMode::Live, &before, &mut evidence)?;
            logged_orders(
                &conn,
                "analyzer_logs",
                RunMode::Sandbox,
                &before,
                &mut evidence,
            )?;
        }
        let left = self.write(|tx| {
            decide(tx, &orders, &evidence)?;
            mark_applied(tx, SORTED)?;
            Ok(undecided_strategies(tx)?)
        })?;
        if !left.is_empty() {
            let mut names: Vec<String> = left.into_iter().collect();
            names.sort();
            tracing::warn!(
                "Strategy book: {}: positions from before Live and Sandbox were kept apart count in both, as they did before. The Positions page asks which one they were",
                names.join(", ")
            );
        }
        Ok(())
    }
}

fn undecided_orders(conn: &Connection) -> rusqlite::Result<Vec<Order>> {
    conn.prepare(
        "SELECT id, orderid, user_id, strategy, symbol, exchange, product, applied_quantity > 0 \
         FROM strategy_order_tags WHERE mode = 'undecided' ORDER BY id",
    )?
    .query_map([], |r| {
        Ok(Order {
            id: r.get(0)?,
            orderid: r.get(1)?,
            contract: Contract {
                user_id: r.get(2)?,
                strategy: r.get(3)?,
                symbol: r.get(4)?,
                exchange: r.get(5)?,
                product: r.get(6)?,
            },
            booked: r.get(7)?,
        })
    })?
    .collect()
}

fn undecided_strategies(conn: &Connection) -> rusqlite::Result<HashSet<String>> {
    conn.prepare("SELECT DISTINCT strategy FROM strategy_positions WHERE mode = 'undecided'")?
        .query_map([], |r| r.get(0))?
        .collect()
}

/// The sandbox's orders. It stores IST; the migration's time is UTC.
fn sandbox_orders(sandbox: &SandboxDb, before: &str, evidence: &mut Evidence) -> Result<()> {
    sandbox
        .with_conn(|conn| -> rusqlite::Result<()> {
            let mut stmt = conn.prepare(
                "SELECT orderid, COALESCE(strategy, ''), symbol FROM sandbox_orders \
                 WHERE datetime(order_timestamp, '-5 hours', '-30 minutes') <= ?1",
            )?;
            let mut rows = stmt.query([before])?;
            while let Some(row) = rows.next()? {
                let (orderid, strategy, symbol): (String, String, String) =
                    (row.get(0)?, row.get(1)?, row.get(2)?);
                evidence.saw_order(&orderid, RunMode::Sandbox);
                evidence.saw_contract(strategy.trim(), &symbol, RunMode::Sandbox);
            }
            Ok(())
        })
        .map_err(AppError::from)
}

/// The orders one of the two logs has, read row by row: a log has no bound.
fn logged_orders(
    conn: &Connection,
    log: &'static str,
    mode: RunMode,
    before: &str,
    evidence: &mut Evidence,
) -> Result<()> {
    let mut stmt = conn.prepare(&format!(
        "SELECT request_data, response_data FROM {log} \
         WHERE {PLACING} AND datetime(created_at) <= ?1"
    ))?;
    let mut rows = stmt.query([before])?;
    while let Some(row) = rows.next()? {
        let (request, response): (String, String) = (row.get(0)?, row.get(1)?);
        let read = |text: &str| serde_json::from_str::<Value>(text).ok();
        let (Some(request), Some(response)) = (read(&request), read(&response)) else {
            tracing::debug!("Strategy book: a logged order that is not JSON was passed over");
            continue;
        };
        evidence.saw_call(&request, &response, mode);
    }
    Ok(())
}

fn decide(conn: &Connection, orders: &[Order], evidence: &Evidence) -> rusqlite::Result<()> {
    let mut booked: HashMap<&Contract, Vec<Option<RunMode>>> = HashMap::new();
    for order in orders {
        let mode = evidence.mode_of_order(&order.orderid);
        if order.booked {
            booked.entry(&order.contract).or_default().push(mode);
        }
        if let Some(mode) = mode {
            conn.execute(
                "UPDATE OR IGNORE strategy_order_tags SET mode = ?2 \
                 WHERE id = ?1 AND mode = 'undecided'",
                params![order.id, mode.as_str()],
            )?;
        }
    }
    for mode in [RunMode::Live, RunMode::Sandbox] {
        for leg in rows::counted_legs(conn, mode, None)? {
            let modes = booked.get(&leg.contract).map_or(&[][..], Vec::as_slice);
            if leg.undecided() && evidence.mode_of_leg(&leg.contract, modes) == Some(mode) {
                settle_leg(conn, &leg, mode, &leg.updated_at)?;
            }
        }
    }
    Ok(())
}

/// Sort them in the background, for the app: what the strategies read does
/// not change by it until a trade of the other mode comes.
pub fn sort_undecided(ctx: &Arc<AppState>) {
    let (book, logs) = (ctx.strategy.book.clone(), ctx.logs.clone());
    let sandbox = ctx.sandbox.db().clone();
    let stopped = ctx.strategy.shutdown_token();
    ctx.strategy.spawn(async move {
        let sorted = tokio::task::spawn_blocking(move || book.sort_undecided(&logs, &sandbox));
        let done = tokio::select! {
            _ = stopped.cancelled() => return,
            done = sorted => done,
        };
        if let Ok(Err(e)) = done {
            tracing::warn!(
                "Strategy book: which positions of an older version were Live and which Sandbox could not be read, so they count in both for now. The next start tries again: {}",
                e
            );
        }
    });
}
