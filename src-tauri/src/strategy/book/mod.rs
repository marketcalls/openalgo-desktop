//! The per-strategy position book (web `database/strategy_book_db.py` and
//! `subscribers/strategy_book_subscriber.py`).
//!
//! The broker nets positions per contract and knows nothing about which
//! strategy opened them. This keeps a parallel book keyed by the `strategy`
//! tag, fed entirely from the event bus, so the order path is untouched:
//!
//! * `order.placed` (and the batch completion events, whose legs publish no
//!   per-leg `order.placed`) record `orderid -> strategy`; an order without
//!   one is OpenAlgo's own ([`NO_STRATEGY`]), so it is not taken for a trade
//!   made elsewhere;
//! * `gtt.triggered` records the same of the order a sandbox GTT placed. The
//!   order a broker places for its own GTT is not announced, so it has no
//!   strategy here;
//! * `order.update` fills book the UNSEEN portion of each fill (the applied
//!   quantity and notional are watermarked per order, so duplicates and
//!   partials are exact), also of an order that was cut short or is still
//!   open (`fills`);
//! * an owner that reads its own order (a strategy run, an OpenScript run:
//!   the order reconciler, a status read) tells the book what it found
//!   (`catch_up`), because no update announces that.
//!
//! **Live and Sandbox are two books.** Every row carries the mode its order
//! was sent in, and every read names one: a strategy tried in the sandbox
//! and then run Live under the same name would otherwise answer one figure
//! mixed from both, and an exit would act on it with real money. An order is
//! known by its id and its mode together, because a sandbox id has the form
//! some brokers use. A leg from before the two were kept apart may be
//! undecided (`undecided`).
//!
//! **A leg is in its position.** A Live order is kept under the product that
//! the broker's books show for it, which may not be the one it was sent with
//! (`products`).
//!
//! **A leg ends with its position.** An intraday leg is flat from the next
//! exchange day on, delivery shares are holdings from then on (`figures`),
//! and an order that closes a whole position ends what every leg held in it
//! (`closes`).
//!
//! A fill that beats its tag (a sandbox MARKET order fills before
//! `order.placed` is published) is buffered and drained when the tag lands;
//! buffered fills expire after 10 minutes and tags after 30 days, so neither
//! table grows without bound. Tagging and booking share one lock, so the two
//! orderings are the only possible ones and both are handled.
//!
//! OpenAlgo Desktop has one trader, so the web's filters by owner are not
//! here: every row is theirs, whichever name it was stored under.

mod closes;
mod figures;
mod fills;
mod products;
mod read;
mod rows;
mod schema;
mod sorting;
mod subscriber;
mod undecided;

#[cfg(test)]
mod tests;

pub use figures::{
    is_carried, nearer_to_zero, net_fill, new_part, position_contract, total, without_speck,
};
pub use read::{FilledOrder, OpenBook, StrategyLeg, TaggedOrder, UnfilledOrder};
pub use schema::{migrate, migrate_modes};
pub use sorting::sort_undecided;
pub use subscriber::{register, SCALPING_EXIT};

use super::dispatch::{OrderGateway, RunMode};
use crate::db::sqlite::symbol_renames::{rename_rows, RenameTally, SavedNames, SymbolRename};
use crate::db::sqlite::SqliteDb;
use crate::error::Result;
use crate::events::ClosingOrder;
use chrono::{DateTime, Duration, Utc};
use closes::CloseFill;
use figures::{Contract, Figures, Today};
use parking_lot::Mutex;
use rusqlite::{params, Connection, Transaction, TransactionBehavior};
use std::sync::Arc;

/// The strategy of an order that OpenAlgo placed without the name of one.
pub const NO_STRATEGY: &str = "(no strategy)";

pub const TAG_RETENTION_DAYS: i64 = 30;
pub const PENDING_FILL_TTL_MINUTES: i64 = 10;

/// The book, over the main database.
pub struct StrategyBook {
    db: Arc<SqliteDb>,
    clock: Arc<dyn crate::clock::Clock>,
    session: (u32, u32),
    /// Who knows the products of the broker's books (`products`).
    gateway: Option<Arc<dyn OrderGateway>>,
    /// Serialises the watermark read-modify-write and the tag/drain pair.
    /// Crash atomicity of each fold comes from its transaction, not this.
    lock: Mutex<()>,
}

/// An order as the book remembers it.
#[derive(Debug, Clone, Copy)]
pub struct BookOrder<'a> {
    pub orderid: &'a str,
    /// The mode it was sent in.
    pub mode: RunMode,
    pub user_id: &'a str,
    pub strategy: &'a str,
    pub symbol: &'a str,
    pub exchange: &'a str,
    pub product: &'a str,
}

/// A close of the whole position in a contract, sent as one order or in
/// parts.
#[derive(Debug, Clone, Copy)]
pub struct BookClose<'a> {
    pub mode: RunMode,
    /// The name its orders carry.
    pub placed_by: &'a str,
    pub symbol: &'a str,
    pub exchange: &'a str,
    pub product: &'a str,
    pub orders: &'a [ClosingOrder],
}

/// A fill as an order update reports it: cumulative, so it may be reported
/// again.
#[derive(Debug, Clone, Copy)]
pub struct BookFill<'a> {
    pub orderid: &'a str,
    pub mode: RunMode,
    pub filled_quantity: f64,
    pub average_price: f64,
    pub action: &'a str,
    /// Whether it leaves nothing of the order open. It matters for an order
    /// that closes a whole position.
    pub completes_order: bool,
}

/// What booking a fill did to its strategy's leg.
#[derive(Debug, Clone, PartialEq)]
pub struct Booked {
    pub strategy: String,
    pub symbol: String,
    pub quantity: f64,
    pub average_price: f64,
    pub today_realized_pnl: f64,
}

impl StrategyBook {
    pub fn new(
        db: Arc<SqliteDb>,
        clock: Arc<dyn crate::clock::Clock>,
        session: (u32, u32),
    ) -> Self {
        Self {
            db,
            clock,
            session,
            gateway: None,
            lock: Mutex::new(()),
        }
    }

    fn now(&self) -> DateTime<Utc> {
        self.clock.now()
    }

    fn today(&self) -> Today {
        Today::at(self.now(), self.session)
    }

    fn stamp(&self) -> String {
        super::store::ts(self.now())
    }

    /// One change of the book: under its lock, in one transaction.
    fn write<T>(&self, change: impl FnOnce(&Transaction) -> Result<T>) -> Result<T> {
        let _g = self.lock.lock();
        let mut conn = self.db.conn()?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let done = change(&tx)?;
        tx.commit()?;
        Ok(done)
    }

    /// Move legs and order tags saved under a symbol the master renamed
    /// (`db::sqlite::symbol_renames`, web openalgo#2463), so an exit under
    /// the current symbol nets against the leg instead of opening a second
    /// one beside it. One transaction under the book's lock: a fill is
    /// booked wholly before the move or after it.
    pub(crate) fn rename_symbols(&self, renames: &[SymbolRename]) -> Result<RenameTally> {
        self.write(|tx| {
            let mut tally = rename_rows(tx, "strategy_positions", renames)?;
            tally.add(rename_rows(tx, "strategy_order_tags", renames)?);
            Ok(tally)
        })
    }

    /// The names AliceBlue's master gave BSE contracts that legs and order
    /// tags are still saved under (`db::sqlite::symbol_renames`, #273). A leg
    /// has only the time of its last fill.
    pub(crate) fn ordinal_date_names(&self) -> Result<SavedNames> {
        let tables = [
            ("strategy_positions", "updated_at"),
            ("strategy_order_tags", "created_at"),
        ];
        let conn = self.db.conn()?;
        Ok(SavedNames::read(&conn, &tables)?)
    }

    /// Drop tags past retention and buffered fills past their TTL.
    pub fn prune(&self) -> Result<()> {
        let tags = super::store::ts(self.now() - Duration::days(TAG_RETENTION_DAYS));
        self.write(|tx| {
            tx.execute(
                "DELETE FROM strategy_order_tags WHERE created_at < ?1",
                [tags],
            )?;
            self.prune_pending_fills(tx)
        })
    }

    /// Drop buffered fills whose tag never arrived: ordinary orders placed
    /// outside any strategy.
    fn prune_pending_fills(&self, conn: &Connection) -> Result<()> {
        let expired = self.now() - Duration::minutes(PENDING_FILL_TTL_MINUTES);
        conn.execute(
            "DELETE FROM strategy_pending_fills WHERE created_at < ?1",
            [super::store::ts(expired)],
        )?;
        Ok(())
    }

    /// Remember which strategy placed an order (ignores duplicates), then
    /// apply any fills that arrived before the tag.
    pub fn record_order(&self, order: &BookOrder) -> Result<bool> {
        if order.orderid.is_empty() || order.strategy.is_empty() {
            return Ok(false);
        }
        let kept = self.kept(order.mode, order.exchange, order.product);
        let order = &BookOrder {
            product: &kept.product,
            ..*order
        };
        let _g = self.lock.lock();
        let mut conn = self.db.conn()?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        self.gather(&tx, (order.symbol, order.exchange), &kept, order.mode)?;
        rows::insert_tag(&tx, order, None, &self.stamp())?;
        tx.commit()?;
        self.drain_pending_fills(&mut conn, order.orderid, order.mode)?;
        Ok(true)
    }

    /// Remember the orders of a close (ignores duplicates). Each ends its
    /// share of what the legs in that contract and mode hold now, once it has
    /// filled completely: all of it, when the close is one order.
    ///
    /// Refused when any part of the contract is not known, because the legs
    /// it ended could then be another position's.
    pub fn record_close(&self, close: &BookClose) -> Result<bool> {
        if close.symbol.is_empty() || close.exchange.is_empty() || close.product.is_empty() {
            tracing::warn!(
                "Strategy book: a close order does not name its position (symbol={:?} exchange={:?} product={:?}), so it ends no leg",
                close.symbol,
                close.exchange,
                close.product
            );
            return Ok(false);
        }
        let kept = self.kept(close.mode, close.exchange, close.product);
        let _g = self.lock.lock();
        let mut conn = self.db.conn()?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let now = self.stamp();
        self.gather(&tx, (close.symbol, close.exchange), &kept, close.mode)?;
        let contract = position_contract(close.symbol, close.exchange, &kept.product, close.mode);
        let held = closes::held_in(&tx, &contract, close.mode, &self.today(), &now)?;
        let shares = closes::shares(&held, close.orders);
        let sent = close.orders.iter().zip(&shares);
        for (order, share) in sent.filter(|(order, _)| !order.orderid.is_empty()) {
            let tag = BookOrder {
                orderid: &order.orderid,
                mode: close.mode,
                user_id: "",
                strategy: close.placed_by,
                symbol: close.symbol,
                exchange: close.exchange,
                product: &kept.product,
            };
            rows::insert_tag(&tx, &tag, Some(share), &now)?;
        }
        tx.commit()?;
        for order in close.orders {
            self.drain_pending_fills(&mut conn, &order.orderid, close.mode)?;
        }
        Ok(true)
    }

    /// Remember only who sent these orders (ignores duplicates), all of them
    /// or none. What the strategies hold stays as it is when they fill: each
    /// is kept as a close in no contract, which has no leg of its own and
    /// ends none.
    pub fn record_order_names(
        &self,
        orderids: &[String],
        mode: RunMode,
        placed_by: &str,
    ) -> Result<()> {
        let _g = self.lock.lock();
        let mut conn = self.db.conn()?;
        let now = self.stamp();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        for orderid in orderids.iter().filter(|id| !id.is_empty()) {
            let order = BookOrder {
                orderid,
                mode,
                user_id: "",
                strategy: placed_by,
                symbol: "",
                exchange: "",
                product: "",
            };
            rows::insert_tag(&tx, &order, Some(&Vec::new()), &now)?;
        }
        tx.commit()?;
        for orderid in orderids {
            self.drain_pending_fills(&mut conn, orderid, mode)?;
        }
        Ok(())
    }

    /// Apply the fills that arrived before this order's tag.
    fn drain_pending_fills(
        &self,
        conn: &mut Connection,
        orderid: &str,
        mode: RunMode,
    ) -> Result<()> {
        type Buffered = (i64, f64, f64, String, bool);
        let pending: Vec<Buffered> = conn
            .prepare(
                "SELECT id, filled_quantity, average_price, action, completes_order \
                 FROM strategy_pending_fills WHERE orderid = ?1 AND mode = ?2 ORDER BY id",
            )?
            .query_map([orderid, mode.as_str()], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
            })?
            .collect::<rusqlite::Result<_>>()?;
        for (id, filled_quantity, average_price, action, completes_order) in pending {
            // The position, its watermark and the buffered row move together
            // (DB-02): a failure or crash part-way leaves all three as they
            // were, so the next drain books the fill once, never twice.
            let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let fill = BookFill {
                orderid,
                mode,
                filled_quantity,
                average_price,
                action: &action,
                completes_order,
            };
            self.apply_fill_locked(&tx, &fill)?;
            tx.execute("DELETE FROM strategy_pending_fills WHERE id = ?1", [id])?;
            tx.commit()?;
        }
        Ok(())
    }

    /// Book the unseen portion of a fill. `None` when the order is unknown
    /// (buffered), closes a position, or the fill adds nothing new.
    pub fn apply_fill(&self, fill: &BookFill) -> Result<Option<Booked>> {
        // One transaction for the position and the watermark (DB-02): the
        // process lock orders callers, but only the transaction keeps a crash
        // between the two writes from booking the same fill again on replay.
        self.write(|tx| self.apply_fill_locked(tx, fill))
    }

    /// Fold one fill. Callers run it inside a transaction: the position and
    /// the watermark below must commit together.
    fn apply_fill_locked(&self, conn: &Connection, fill: &BookFill) -> Result<Option<Booked>> {
        let Some(tag) = rows::order_tag(conn, fill.orderid, fill.mode)? else {
            self.buffer_fill(conn, fill)?;
            return Ok(None);
        };
        let filled = fill.filled_quantity.abs();
        let buys = fill.action.eq_ignore_ascii_case("BUY");
        if tag.closes_position {
            let part = CloseFill {
                filled,
                price: fill.average_price,
                buys,
                completes: fill.completes_order,
            };
            closes::end_legs(conn, &tag, part, fill.mode, &self.today(), &self.stamp())?;
            return Ok(None);
        }
        let delta = filled - tag.applied_quantity;
        if delta <= 0.0 {
            return Ok(None);
        }
        // `average_price` is cumulative: price the delta from the change in
        // notional, or partials at different levels corrupt the cost basis.
        let cumulative_notional = filled * fill.average_price;
        let price = (cumulative_notional - tag.applied_notional) / delta;
        let signed = if buys { delta } else { -delta };
        let figures = self.book_into_leg(conn, &tag.contract, fill.mode, signed, price)?;
        conn.execute(
            "UPDATE strategy_order_tags SET mode = ?2, applied_quantity = ?3, \
             applied_notional = ?4 WHERE id = ?1",
            params![tag.id, fill.mode.as_str(), filled, cumulative_notional],
        )?;
        Ok(Some(Booked {
            strategy: tag.contract.strategy,
            symbol: tag.contract.symbol,
            quantity: figures.quantity,
            average_price: figures.average_price,
            today_realized_pnl: figures.today_realized_pnl,
        }))
    }

    /// Net a trade into the strategy's own leg of the mode, and into what an
    /// undecided leg of the contract has come to there.
    fn book_into_leg(
        &self,
        conn: &Connection,
        contract: &Contract,
        mode: RunMode,
        signed: f64,
        price: f64,
    ) -> Result<Figures> {
        let (today, now) = (self.today(), self.stamp());
        let mut own = None;
        for mut leg in rows::legs_of(conn, contract, mode)? {
            leg.figures.book(contract, &today, signed, price, 1.0);
            leg.save(conn, mode, &now)?;
            if !leg.undecided() {
                own = Some(leg.figures);
            }
        }
        if let Some(figures) = own {
            return Ok(figures);
        }
        let mut figures = Figures::default();
        figures.book(contract, &today, signed, price, 1.0);
        rows::insert_leg(conn, contract, mode, &figures, &now)?;
        Ok(figures)
    }

    /// Hold a fill until its order's tag is recorded. Most have none coming:
    /// they are orders placed outside any strategy, and expire.
    fn buffer_fill(&self, conn: &Connection, fill: &BookFill) -> Result<()> {
        if fill.orderid.is_empty() {
            return Ok(());
        }
        self.prune_pending_fills(conn)?;
        conn.execute(
            "INSERT INTO strategy_pending_fills (orderid, mode, filled_quantity, average_price, \
             action, completes_order, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                fill.orderid,
                fill.mode.as_str(),
                fill.filled_quantity.abs(),
                fill.average_price,
                fill.action,
                fill.completes_order,
                self.stamp()
            ],
        )?;
        Ok(())
    }

    /// Forget what the strategies hold in Sandbox, when the sandbox itself is
    /// reset.
    ///
    /// `orders_deleted` says whether the reset removed the sandbox orders
    /// too. If it did, their tags go with them; if not, an order still
    /// resting there keeps its tag and its fill is booked to its strategy.
    ///
    /// An undecided leg is kept, because it may be Live, and no longer counts
    /// in Sandbox.
    pub fn clear_sandbox(&self, orders_deleted: bool) -> Result<()> {
        let sandbox = RunMode::Sandbox;
        self.write(|tx| {
            tx.execute(
                "DELETE FROM strategy_positions WHERE mode = ?1",
                [sandbox.as_str()],
            )?;
            for leg in rows::legs_as_left(tx, sandbox)? {
                rows::save_carried(tx, leg.id, sandbox, &Figures::default(), &self.stamp())?;
            }
            if orders_deleted {
                for table in ["strategy_order_tags", "strategy_pending_fills"] {
                    tx.execute(
                        &format!("DELETE FROM {table} WHERE mode = ?1"),
                        [sandbox.as_str()],
                    )?;
                }
            }
            Ok(())
        })
    }

    pub fn pending_fill_count(&self) -> Result<i64> {
        let conn = self.db.conn()?;
        Ok(
            conn.query_row("SELECT COUNT(*) FROM strategy_pending_fills", [], |r| {
                r.get(0)
            })?,
        )
    }
}
