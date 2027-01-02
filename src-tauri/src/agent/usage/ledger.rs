//! The usage ledger, `ag_usage` (migration `118_agent_usage`): what each
//! answer used, one row, written when the answer ends from its last usage
//! frame, and what each summary of a long chat used. A row outlives its
//! chat, so deleting or editing one leaves the month's total as it was.
//!
//! A month is the calendar month in IST, the month a trader in India counts
//! in. Only `metered` usage is money paid per token; an answer on a ChatGPT
//! plan is booked with its tokens and no cost.

use crate::agent::contract::frames::{Billing, Usage};
use crate::agent::conversations::store::stamp;
use crate::clock::ist_offset;
use crate::error::Result;
use crate::state::AppState;
use chrono::{DateTime, Datelike, TimeZone, Utc};
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use std::collections::BTreeMap;
use std::sync::Arc;

/// The kind of an answer's row.
pub const TURN: &str = "turn";

/// The kind of the row of a summary of a chat's earlier turns
/// ([`crate::agent::long_chats`]).
pub const COMPACTION: &str = "compaction";

/// The kind of the row of a noticing pass ([`crate::agent::bots::notice`]).
pub const MEMORY: &str = "memory";

/// The kind of the row of an AI engine's safety test
/// ([`crate::agent::engines`]).
#[cfg(feature = "desktop")]
pub const SAFETY_TEST: &str = "safety_test";

/// Migration `118_agent_usage`. No foreign key: a deleted chat keeps its
/// rows.
pub fn migrate(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS ag_usage (
            id INTEGER PRIMARY KEY,
            ts TEXT NOT NULL,
            kind TEXT NOT NULL,
            billing TEXT NOT NULL,
            model TEXT,
            conversation_id INTEGER,
            run_id TEXT,
            input_tokens INTEGER NOT NULL DEFAULT 0,
            output_tokens INTEGER NOT NULL DEFAULT 0,
            cached_tokens INTEGER NOT NULL DEFAULT 0,
            reasoning_tokens INTEGER NOT NULL DEFAULT 0,
            cost_usd REAL,
            user_id TEXT,
            bot_id INTEGER,
            source TEXT
        );
        CREATE INDEX IF NOT EXISTS ix_ag_usage_ts ON ag_usage (ts);
        CREATE INDEX IF NOT EXISTS ix_ag_usage_owner_ts ON ag_usage (user_id, ts);
        CREATE INDEX IF NOT EXISTS ix_ag_usage_conversation ON ag_usage (conversation_id);
        CREATE INDEX IF NOT EXISTS ix_ag_usage_run ON ag_usage (run_id);",
    )?;
    Ok(())
}

/// Who or what started an answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    You,
    Routine,
    ChatApp,
    Bot,
}

impl Source {
    /// Every source, in the order a week lists them.
    pub const ALL: [Source; 4] = [Source::You, Source::Routine, Source::ChatApp, Source::Bot];

    pub fn as_str(self) -> &'static str {
        match self {
            Source::You => "you",
            Source::Routine => "routine",
            Source::ChatApp => "chat_app",
            Source::Bot => "bot",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Source::You => "You",
            Source::Routine => "Routines",
            Source::ChatApp => "Chat apps",
            Source::Bot => "Bots",
        }
    }
}

/// How a booked piece of work names its source.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    /// It was started by this source.
    Asked(Source),
    /// It goes on with other work, a run after its approval or a summary
    /// nobody asked for: the source of the run's first booked part, else of
    /// the chat's latest answer (the web's `FOLLOW`).
    Follows,
}

/// One answer, or one summary, to book.
#[derive(Debug, Clone)]
pub struct Booking {
    /// [`TURN`], or another of these.
    pub kind: &'static str,
    /// None for what belongs to no chat.
    pub conversation_id: Option<i64>,
    /// None for a summary, which is no run.
    pub run_id: Option<String>,
    pub user: String,
    pub origin: Origin,
    /// Its last usage frame.
    pub usage: Usage,
}

/// Book what one answer or summary used. It is already in the chat, so a
/// failure is logged and changes nothing for the trader.
pub async fn book_use(app: &Arc<AppState>, booking: Booking) {
    let now = app.now();
    let conversation = booking.conversation_id;
    if let Err(e) = app
        .blocking(move |c| book(&*c.sqlite.conn()?, &booking, now))
        .await
    {
        tracing::error!(
            "Could not book the Agent usage of conversation {:?}: {}",
            conversation,
            e
        );
    }
}

/// Write the row; false when nothing was reported. A cost that is no price
/// is booked as unknown.
pub fn book(conn: &Connection, booking: &Booking, now: DateTime<Utc>) -> Result<bool> {
    let u = &booking.usage;
    let cost = u.cost_usd.filter(|c| c.is_finite() && *c >= 0.0);
    let counts = [
        u.input_tokens,
        u.output_tokens,
        u.cached_tokens,
        u.reasoning_tokens,
    ];
    if counts.iter().all(|n| *n == 0) && cost.unwrap_or(0.0) == 0.0 {
        return Ok(false);
    }
    let [input, output, cached, reasoning] = counts.map(|n| i64::try_from(n).unwrap_or(i64::MAX));
    let bot: Option<i64> = conn
        .query_row(
            "SELECT bot_id FROM ag_conversation WHERE id = ?1",
            [booking.conversation_id],
            |r| r.get(0),
        )
        .optional()?
        .flatten();
    let source = match booking.origin {
        Origin::Asked(source) => Some(source.as_str().to_string()),
        Origin::Follows => {
            followed_source(conn, booking.conversation_id, booking.run_id.as_deref())?
        }
    };
    conn.execute(
        "INSERT INTO ag_usage (ts, kind, billing, model, conversation_id, run_id, input_tokens,
             output_tokens, cached_tokens, reasoning_tokens, cost_usd, user_id, bot_id, source)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
        params![
            stamp(now),
            booking.kind,
            u.billing.as_str(),
            u.model,
            booking.conversation_id,
            booking.run_id,
            input,
            output,
            cached,
            reasoning,
            cost,
            booking.user,
            bot,
            source,
        ],
    )?;
    Ok(true)
}

/// The source of the run's first booked part, else of the chat's latest
/// answer; none when neither is booked (it reads as not recorded).
fn followed_source(
    conn: &Connection,
    conversation: Option<i64>,
    run_id: Option<&str>,
) -> Result<Option<String>> {
    let first: Option<String> = conn
        .query_row(
            "SELECT source FROM ag_usage WHERE run_id = ?1 AND source IS NOT NULL
             ORDER BY id LIMIT 1",
            [run_id],
            |r| r.get(0),
        )
        .optional()?;
    if first.is_some() {
        return Ok(first);
    }
    Ok(conn
        .query_row(
            "SELECT source FROM ag_usage
             WHERE conversation_id = ?1 AND kind = ?2 AND source IS NOT NULL
             ORDER BY id DESC LIMIT 1",
            params![conversation, TURN],
            |r| r.get(0),
        )
        .optional()?)
}

/// One kind of billing's rows, added up.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Totals {
    pub rows: i64,
    /// How many of them have no cost.
    pub unpriced: i64,
    pub input_tokens: i64,
    pub output_tokens: i64,
    /// The costs that are known.
    pub cost_usd: f64,
}

/// One IST calendar month of the ledger.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Month {
    /// `YYYY-MM`.
    pub month: String,
    /// What the answers and summaries paid per token cost: the money spent.
    pub spent_usd: f64,
    /// Answers and summaries paid per token whose model has no price:
    /// missing from `spent_usd`.
    pub unpriced: i64,
    pub by_billing: BTreeMap<String, Totals>,
}

/// The first instant of the IST month `now` falls in.
pub fn month_start(now: DateTime<Utc>) -> DateTime<Utc> {
    let ist = ist_offset();
    let local = now.with_timezone(&ist);
    ist.with_ymd_and_hms(local.year(), local.month(), 1, 0, 0, 0)
        .single()
        .map_or(now, |start| start.with_timezone(&Utc))
}

/// The ledger for the IST month `now` falls in.
pub fn month(conn: &Connection, now: DateTime<Utc>) -> Result<Month> {
    let mut st = conn.prepare(
        "SELECT billing, COUNT(id), COUNT(cost_usd), COALESCE(SUM(input_tokens), 0),
                COALESCE(SUM(output_tokens), 0), COALESCE(SUM(cost_usd), 0.0)
         FROM ag_usage WHERE ts >= ?1 GROUP BY billing",
    )?;
    let by_billing = st
        .query_map([stamp(month_start(now))], |r| {
            let (rows, priced): (i64, i64) = (r.get(1)?, r.get(2)?);
            Ok((
                r.get::<_, String>(0)?,
                Totals {
                    rows,
                    unpriced: rows - priced,
                    input_tokens: r.get(3)?,
                    output_tokens: r.get(4)?,
                    cost_usd: r.get(5)?,
                },
            ))
        })?
        .collect::<rusqlite::Result<BTreeMap<_, _>>>()?;
    let metered = by_billing.get(Billing::Metered.as_str());
    Ok(Month {
        month: now.with_timezone(&ist_offset()).format("%Y-%m").to_string(),
        spent_usd: metered.map_or(0.0, |t| t.cost_usd),
        unpriced: metered.map_or(0, |t| t.unpriced),
        by_billing,
    })
}
