//! Rows saved under a symbol the master renamed move to its current symbol
//! (`db::sqlite::symbol_renames`, web openalgo#2463): a holding, position,
//! working order or GTT saved as HFCL-BE could otherwise be neither closed
//! (the master no longer lists HFCL-BE) nor netted (an order for HFCL finds
//! nothing under that name).

use super::core::EngineCmd;
use super::types::SbResult;
use super::Sandbox;
use crate::db::sqlite::symbol_renames::{rename_rows, RenameTally, SavedNames, SymbolRename};

/// Every sandbox table that names an instrument by symbol and exchange, with
/// the column that says when a row was saved.
const TABLES: [(&str, &str); 5] = [
    ("sandbox_orders", "order_timestamp"),
    ("sandbox_trades", "trade_timestamp"),
    ("sandbox_positions", "created_at"),
    ("sandbox_holdings", "created_at"),
    ("sandbox_gtt", "created_at"),
];

impl Sandbox {
    /// The names AliceBlue's master gave BSE contracts that rows are still
    /// saved under (`db::sqlite::symbol_renames`, #273).
    pub(crate) fn ordinal_date_names(&self) -> SbResult<SavedNames> {
        Ok(self.core().db.with_conn(|c| SavedNames::read(c, &TABLES))?)
    }

    /// Move every table's rows in one transaction, so an engine decision
    /// sees an instrument under one name; then the engine watches the
    /// instruments under their current names.
    pub(crate) fn rename_symbols(&self, renames: &[SymbolRename]) -> SbResult<RenameTally> {
        let tally = self.core().db.with_tx(|tx| -> rusqlite::Result<_> {
            let mut tally = RenameTally::default();
            for (table, _) in TABLES {
                tally.add(rename_rows(tx, table, renames)?);
            }
            Ok(tally)
        })?;
        if tally.moved > 0 {
            self.core().notify_engine(EngineCmd::Rebuild);
        }
        Ok(tally)
    }
}
