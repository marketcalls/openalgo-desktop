//! After a master is installed, rows saved under a symbol it renamed move to
//! the current symbol (`db::sqlite::symbol_renames`): Zerodha's master
//! stores HFCL-BE as HFCL now (web openalgo#2463), Angel's and AliceBlue's
//! carry an option strike as written, EURUSD29DEC261.05CE where they wrote
//! EURUSD29DEC2615CE (web openalgo#2515), AliceBlue's has
//! SENSEX14JAN2775800CE for SENSEX14thJAN2775800CE (#273), and Shoonya's and
//! Zebu's SENSEX5028JAN2728400PE for SENSEX28JAN2728400PE (web openalgo#3001).
//!
//! Moved: what holds a quantity no running owner keeps in memory, so the
//! position can still be closed and netted: the sandbox's orders, trades,
//! positions, holdings and GTTs, and the strategy book's legs and order
//! tags. Not moved: rows a running owner holds in memory as their identity
//! (scalping stops, Strategy module and OpenScript runs, Action Center
//! queued orders) and lists the trader keeps (watchlists, Chartink
//! mappings, Historify); the broker-integration skill names them, with
//! what the trader does about each.
//!
//! Runs after every install, the stored master's included, so a pass that
//! did not finish (the app quit, a store was busy) is made up at the next;
//! and once the download claim is released, so it never holds up the next
//! download.

use crate::db::sqlite::symbol_renames::{
    cut_name_renames, ordinal_date_renames, series_renames, strike_text_renames, RenameTally,
    SavedNames, SymbolRename,
};
use crate::error::{AppError, Result};
use crate::state::AppState;
use std::sync::Arc;

/// Move the saved rows, and keep the size of each crypto contract the sandbox
/// holds, on the blocking pool (`AppState::off_runtime`, so a
/// shutdown waits for a move a logout's abort left running). Never fails
/// the install: a store that could not be moved is logged and tried again
/// next time.
pub(super) async fn carry_over(ctx: &Arc<AppState>) {
    let moved = ctx.off_runtime(|ctx| {
        move_saved_rows(ctx);
        // Under their current names, with analyzer mode on or off.
        ctx.sandbox.keep_contract_sizes();
    });
    if let Err(e) = moved.await {
        tracing::warn!("Moving rows saved under renamed symbols stopped: {}", e);
    }
}

fn move_saved_rows(ctx: &AppState) {
    let renames = match master_renames(ctx) {
        Ok(r) if r.is_empty() => return,
        Ok(r) => r,
        Err(e) => {
            tracing::warn!("Renamed symbols could not be read from the master: {}", e);
            return;
        }
    };
    let sandbox = ctx
        .sandbox
        .rename_symbols(&renames)
        .map_err(|e| AppError::Internal(e.message));
    report("sandbox", sandbox);
    report("strategy book", ctx.strategy.book.rename_symbols(&renames));
}

/// Every rename the stored master implies.
fn master_renames(ctx: &AppState) -> Result<Vec<SymbolRename>> {
    // Read before a connection is held: the strategy book takes its own from
    // the same pool.
    let old_dates = ordinal_date_names(ctx).unwrap_or_else(|e| {
        tracing::warn!(
            "Rows saved under AliceBlue's old BSE names could not be looked for: {}",
            e
        );
        SavedNames::default()
    });
    let conn = ctx.sqlite.conn()?;
    let mut renames = series_renames(&conn)?;
    renames.extend(strike_text_renames(&conn)?);
    renames.extend(cut_name_renames(&conn)?);
    renames.extend(ordinal_date_renames(&conn, &old_dates)?);
    Ok(renames)
}

/// The names AliceBlue's master gave BSE contracts, in either store. Both or
/// none: the year a name was first saved in decides whether it moves.
fn ordinal_date_names(ctx: &AppState) -> Result<SavedNames> {
    let mut names = ctx.strategy.book.ordinal_date_names()?;
    let sandbox = ctx.sandbox.ordinal_date_names();
    names.extend(sandbox.map_err(|e| AppError::Internal(e.message))?);
    Ok(names)
}

fn report(store: &str, moved: Result<RenameTally>) {
    match moved {
        Ok(t) => {
            if t.moved > 0 {
                tracing::info!(
                    "Moved {} {} rows saved under a renamed symbol to its current symbol",
                    t.moved,
                    store
                );
            }
            for kept in t.kept {
                tracing::warn!(
                    "Kept {} rows under the old symbol ({}): the current symbol already has the same position",
                    store,
                    kept
                );
            }
        }
        Err(e) => tracing::warn!(
            "{} rows saved under renamed symbols were not moved: {}",
            store,
            e
        ),
    }
}

#[cfg(test)]
mod tests;
