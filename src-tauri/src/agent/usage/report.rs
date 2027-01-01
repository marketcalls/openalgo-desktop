//! The Agent's usage by IST week (the web's `usage_report.py`): Monday 00:00
//! to the next Monday 00:00, each day by source, each bot, the total.
//!
//! Tokens are input plus output, the cached input included. Usage paid per
//! token has a cost. A ChatGPT plan's tokens are on the trader's plan: they
//! have no cost per token, which is not the same as free, so they are
//! counted apart.

use super::ledger::{self, Month, Source, TURN};
use crate::agent::contract::frames::Billing;
use crate::agent::conversations::store::{stamp, STORED};
use crate::clock::ist_offset;
use crate::error::Result;
use chrono::{DateTime, Datelike, Days, NaiveDate, NaiveDateTime, NaiveTime, TimeZone, Utc};
use rusqlite::Connection;
use serde::Serialize;
use std::collections::{BTreeMap, HashMap, HashSet};

/// How far back a week may lie.
pub const MAX_WEEKS_AGO: u32 = 52;

pub const UNREADABLE: &str = "OpenAlgo could not read the agent's usage. Try again in a moment.";

/// The source of a row that names none.
const UNKNOWN: &str = "unknown";
const UNKNOWN_LABEL: &str = "Not recorded";

/// The chats that belong to no other bot.
const BUILTIN_KEY: &str = "builtin";
const BUILTIN_NAME: &str = "OpenAlgo";
const GONE_BOT: &str = "A deleted bot";

pub fn weeks_refused() -> String {
    format!(
        "Choose a week from 0 (this week) to {} (weeks ago).",
        MAX_WEEKS_AGO
    )
}

/// The query's digits as a count of weeks back; none when it is not a whole
/// number from 0 to [`MAX_WEEKS_AGO`].
pub fn weeks_ago_of(asked: &str) -> Option<u32> {
    let digits = !asked.is_empty() && asked.len() <= 2 && asked.bytes().all(|b| b.is_ascii_digit());
    digits
        .then(|| asked.parse().ok())
        .flatten()
        .filter(|n| *n <= MAX_WEEKS_AGO)
}

/// The Monday of the week `weeks_ago` weeks before the one `now` falls in.
pub fn monday_of(now: DateTime<Utc>, weeks_ago: u32) -> NaiveDate {
    let today = now.with_timezone(&ist_offset()).date_naive();
    let back = u64::from(today.weekday().num_days_from_monday()) + 7 * u64::from(weeks_ago);
    today.checked_sub_days(Days::new(back)).unwrap_or(today)
}

/// The instant an IST day begins.
fn midnight(day: NaiveDate) -> DateTime<Utc> {
    let start = day.and_time(NaiveTime::MIN);
    ist_offset()
        .from_local_datetime(&start)
        .single()
        .map_or_else(|| start.and_utc(), |t| t.with_timezone(&Utc))
}

/// One ledger row, cut to what a week reads.
struct Row {
    ts: DateTime<Utc>,
    kind: String,
    metered: bool,
    source: Option<Source>,
    bot_id: Option<i64>,
    run_id: Option<String>,
    tokens: i64,
    cost_usd: Option<f64>,
}

fn rows_between(conn: &Connection, from: DateTime<Utc>, to: DateTime<Utc>) -> Result<Vec<Row>> {
    let mut st = conn.prepare(
        "SELECT ts, kind, billing, source, bot_id, run_id, input_tokens + output_tokens, cost_usd
         FROM ag_usage WHERE ts >= ?1 AND ts < ?2 ORDER BY ts, id",
    )?;
    let rows = st
        .query_map([stamp(from), stamp(to)], |r| {
            let ts: String = r.get(0)?;
            let source: Option<String> = r.get(3)?;
            Ok(Row {
                ts: NaiveDateTime::parse_from_str(&ts, STORED)
                    .map_or(from, |t: NaiveDateTime| t.and_utc()),
                kind: r.get(1)?,
                metered: r.get::<_, String>(2)? == Billing::Metered.as_str(),
                source: Source::ALL
                    .into_iter()
                    .find(|s| Some(s.as_str()) == source.as_deref()),
                bot_id: r.get(4)?,
                run_id: r.get(5)?,
                tokens: r.get(6)?,
                cost_usd: r.get(7)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

/// What some rows add up to.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Figures {
    pub tokens: i64,
    pub billed_tokens: i64,
    /// On a ChatGPT plan: no cost per token.
    pub plan_tokens: i64,
    pub cost_usd: f64,
    /// Rows paid per token whose model has no published price.
    pub unpriced: i64,
    /// Answers; one that went on after an approval counts once.
    pub runs: i64,
}

fn figures<'a>(rows: impl IntoIterator<Item = &'a Row>) -> Figures {
    let mut f = Figures::default();
    let mut runs: HashSet<&str> = HashSet::new();
    for row in rows {
        f.tokens += row.tokens;
        if row.metered {
            f.billed_tokens += row.tokens;
            match row.cost_usd {
                Some(cost) => f.cost_usd += cost,
                None => f.unpriced += 1,
            }
        } else {
            f.plan_tokens += row.tokens;
        }
        if row.kind == TURN {
            match row.run_id.as_deref().filter(|id| !id.is_empty()) {
                Some(id) => {
                    runs.insert(id);
                }
                None => f.runs += 1,
            }
        }
    }
    f.runs += runs.len() as i64;
    f.cost_usd = (f.cost_usd * 1e6).round() / 1e6;
    f
}

/// One IST day: its tokens by source, only the sources that used any.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Day {
    pub date: NaiveDate,
    pub by_source: BTreeMap<&'static str, i64>,
    pub billed_tokens: i64,
    pub plan_tokens: i64,
    pub cost_usd: f64,
}

/// One source's week.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SourceLine {
    pub source: &'static str,
    pub label: &'static str,
    #[serde(flatten)]
    pub figures: Figures,
}

/// One bot's week: `builtin` or `bot:<id>`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BotLine {
    pub key: String,
    pub name: String,
    #[serde(flatten)]
    pub figures: Figures,
}

/// One IST week, and the month it is read in.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Week {
    pub weeks_ago: u32,
    pub start: NaiveDate,
    /// Its Sunday.
    pub end: NaiveDate,
    /// Its days as a reader writes them, such as `14 to 20 Dec 2026`.
    pub label: String,
    pub days: Vec<Day>,
    /// The four sources, then not recorded when a row has none.
    pub sources: Vec<SourceLine>,
    /// Each bot that used anything, the largest first.
    pub bots: Vec<BotLine>,
    pub total: Figures,
    pub month: Month,
}

/// The week `weeks_ago` weeks before the one `now` falls in.
pub fn week(conn: &Connection, weeks_ago: u32, now: DateTime<Utc>) -> Result<Week> {
    let start = monday_of(now, weeks_ago);
    let after = |days: u64| start.checked_add_days(Days::new(days)).unwrap_or(start);
    let rows = rows_between(conn, midnight(start), midnight(after(7)))?;
    Ok(Week {
        weeks_ago,
        start,
        end: after(6),
        label: label(start, after(6)),
        days: (0..7).map(|n| day(after(n), &rows)).collect(),
        sources: sources(&rows),
        bots: bots(&rows),
        total: figures(&rows),
        month: ledger::month(conn, now)?,
    })
}

fn label(first: NaiveDate, last: NaiveDate) -> String {
    let opening = if first.year() != last.year() {
        "%-d %b %Y"
    } else if first.month() != last.month() {
        "%-d %b"
    } else {
        "%-d"
    };
    format!("{} to {}", first.format(opening), last.format("%-d %b %Y"))
}

fn source_key(row: &Row) -> &'static str {
    row.source.map_or(UNKNOWN, Source::as_str)
}

fn day(date: NaiveDate, rows: &[Row]) -> Day {
    let of_day: Vec<&Row> = rows
        .iter()
        .filter(|r| r.ts.with_timezone(&ist_offset()).date_naive() == date)
        .collect();
    let mut by_source: BTreeMap<&'static str, i64> = BTreeMap::new();
    for row in &of_day {
        *by_source.entry(source_key(row)).or_default() += row.tokens;
    }
    by_source.retain(|_, tokens| *tokens > 0);
    let f = figures(of_day);
    Day {
        date,
        by_source,
        billed_tokens: f.billed_tokens,
        plan_tokens: f.plan_tokens,
        cost_usd: f.cost_usd,
    }
}

fn sources(rows: &[Row]) -> Vec<SourceLine> {
    let line = |source: Option<Source>| SourceLine {
        source: source.map_or(UNKNOWN, Source::as_str),
        label: source.map_or(UNKNOWN_LABEL, Source::label),
        figures: figures(rows.iter().filter(|r| r.source == source)),
    };
    let mut lines: Vec<SourceLine> = Source::ALL.into_iter().map(|s| line(Some(s))).collect();
    if rows.iter().any(|r| r.source.is_none()) {
        lines.push(line(None));
    }
    lines
}

/// The desktop has one bot, the built-in one; a row of another is a deleted
/// bot's until bots have names here.
fn bots(rows: &[Row]) -> Vec<BotLine> {
    let mut by_bot: HashMap<Option<i64>, Vec<&Row>> = HashMap::new();
    for row in rows {
        by_bot.entry(row.bot_id).or_default().push(row);
    }
    let mut lines: Vec<BotLine> = by_bot
        .into_iter()
        .map(|(bot, rows)| BotLine {
            key: bot.map_or_else(|| BUILTIN_KEY.to_string(), |id| format!("bot:{}", id)),
            name: if bot.is_none() {
                BUILTIN_NAME
            } else {
                GONE_BOT
            }
            .to_string(),
            figures: figures(rows),
        })
        .collect();
    lines.sort_by(|a, b| {
        (b.figures.tokens, &a.name, &a.key).cmp(&(a.figures.tokens, &b.name, &b.key))
    });
    lines
}
