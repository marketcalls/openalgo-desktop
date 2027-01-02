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
//! Lines that went with their age before this left their bytes in the file,
//! so it is rebuilt as well ([`rebuild`]), and only then is this done.
//!
//! A failure is harmless: the app starts, and what is not done is tried again
//! at its next start.

mod rebuild;

use super::applied;
use crate::error::Result;
use rebuild::{Limits, Rebuild};
use rusqlite::Connection;
use std::path::Path;

const NAME: &str = "182_remove_ai_client_lines";

/// The case counts, and so do the colons: `genai_tools` is another crate.
const ITS_LINES: &str = "logger = 'genai' OR substr(logger, 1, 7) = 'genai::'";

/// Migration `182_remove_ai_client_lines` of `logs.db`, the file at `path`.
/// `is_new`: this start has made it. Never stops the start.
pub fn remove_ai_client_lines(conn: &Connection, path: &Path, is_new: bool) {
    match remove_once(conn, is_new, &Limits::of(path)) {
        Ok(None) => {}
        Ok(Some(rebuilt)) => rebuilt.say(),
        Err(e) => tracing::warn!(
            "The old log lines of the AI client component were not removed. The next start tries again: {}",
            e
        ),
    }
}

/// What became of the file once the lines are out of it; none when all of
/// this was done before.
fn remove_once(conn: &Connection, is_new: bool, limits: &Limits<'_>) -> Result<Option<Rebuild>> {
    if applied(conn, NAME)? {
        return Ok(None);
    }
    // Without this the text of a removed line stays in the file until it is
    // rebuilt, which may be never.
    overwrite_removed(conn, true)?;
    let removed = remove(conn);
    overwrite_removed(conn, false)?;
    let gone = removed?;
    if gone > 0 {
        tracing::info!(
            "Removed {} old log lines of the AI client component: they could hold a model key",
            gone
        );
    }
    if is_new {
        conn.execute("INSERT INTO migrations (name) VALUES (?1)", [NAME])?;
        return Ok(None);
    }
    rebuild::once(conn, NAME, limits).map(Some)
}

/// Whether this connection writes zeros over what it removes.
fn overwrite_removed(conn: &Connection, on: bool) -> Result<()> {
    conn.pragma_update_and_check(None, "secure_delete", on, |_| Ok(()))?;
    Ok(())
}

fn remove(conn: &Connection) -> Result<usize> {
    let tx = crate::db::sqlite::write_transaction(conn)?;
    let gone = tx.execute(&format!("DELETE FROM error_logs WHERE {}", ITS_LINES), [])?;
    tx.commit()?;
    Ok(gone)
}

#[cfg(test)]
mod tests;
