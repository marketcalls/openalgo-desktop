//! Old lines of the AI client component in `error_logs`, removed once.
//!
//! SECURITY: versions 1.0.4 to 1.0.16 kept its warnings and errors, and some
//! of those repeat a provider's whole answer, which may quote the key it was
//! sent. Since 2.0.0 it writes none (`startup::log_filter`). The lines go
//! with the update and not with their age, which would take 30 days.
//!
//! A line is the component's when its `logger`, the code that wrote it, is the
//! `genai` crate or a module of it ([`ITS_LINES`]). All of them go: which of
//! its texts quoted an answer cannot be told from the text. No other line is
//! touched, and nothing of what was removed is logged, only how many.
//!
//! A failure is harmless: the app starts with the lines still there, and tries
//! again at its next start, as the migration is recorded with the removal.

use super::applied;
use crate::error::Result;
use rusqlite::Connection;

const NAME: &str = "182_remove_ai_client_lines";

/// The case counts, and so do the colons: `genai_tools` is another crate.
const ITS_LINES: &str = "logger = 'genai' OR substr(logger, 1, 7) = 'genai::'";

/// Migration `182_remove_ai_client_lines` of `logs.db`. Never stops the start.
pub fn remove_ai_client_lines(conn: &Connection) {
    match remove_once(conn) {
        Ok(None | Some(0)) => {}
        Ok(Some(gone)) => tracing::info!(
            "Removed {} old log lines of the AI client component: they could hold a model key",
            gone
        ),
        Err(e) => tracing::warn!(
            "The old log lines of the AI client component were not removed. The next start tries again: {}",
            e
        ),
    }
}

/// How many lines went; none when this was done before.
fn remove_once(conn: &Connection) -> Result<Option<usize>> {
    if applied(conn, NAME)? {
        return Ok(None);
    }
    // Without this the text of a removed line stays in the file until its
    // place is used again.
    overwrite_removed(conn, true)?;
    let gone = remove(conn);
    overwrite_removed(conn, false)?;
    let gone = gone?;
    // The write-ahead log may hold the lines from before. Where it is in use
    // it is emptied when the app closes.
    let emptied = conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()));
    if let Err(e) = emptied {
        tracing::debug!("logs.db was not checkpointed after its clean-up: {}", e);
    }
    Ok(Some(gone))
}

/// Whether this connection writes zeros over what it removes.
fn overwrite_removed(conn: &Connection, on: bool) -> Result<()> {
    conn.pragma_update_and_check(None, "secure_delete", on, |_| Ok(()))?;
    Ok(())
}

fn remove(conn: &Connection) -> Result<usize> {
    let tx = crate::db::sqlite::write_transaction(conn)?;
    let gone = tx.execute(&format!("DELETE FROM error_logs WHERE {}", ITS_LINES), [])?;
    tx.execute("INSERT INTO migrations (name) VALUES (?1)", [NAME])?;
    tx.commit()?;
    Ok(gone)
}

#[cfg(test)]
mod tests;
