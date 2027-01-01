//! One SELECT over the records of a connector's answer (the web's
//! `tools/mcp_query.py`, openalgo#2579): to find a few rows of a list of
//! hundreds, instead of reading every page of it.
//!
//! The model writes the SQL, so the database it runs in can reach nothing
//! but the one table [`TABLE`], and can hold nothing up. The web uses DuckDB,
//! some of whose operations can take more than its memory limit (its own
//! documentation says so); SQLite has a limit for each of these:
//!
//! - **No file and no network.** The database is in memory, sorts included,
//!   and is dropped with the answer. What a statement does is named before it
//!   runs ([`may`]): it reads [`TABLE`] and calls the functions of
//!   [`FUNCTIONS`]. Attaching a file, a setting, an extension and every
//!   change are refused, and there is no function here that reads a file.
//! - **Time.** SQLite asks every [`STEPS`] steps whether to go on
//!   ([`watched`]). It stops after [`Limits::time`], and when the trader
//!   stops the answer. One step stays short: no text is longer than
//!   [`MAX_TEXT`], and a sort holds no more than the memory below.
//! - **Memory.** The same question stops a query that took more than
//!   [`Limits::memory`].
//!
//! Two queries run at a time at most, whatever the number of chats
//! (`ExternalData::querying`).

use super::paging::Records;
use rusqlite::config::DbConfig;
use rusqlite::hooks::{AuthAction, AuthContext, Authorization};
use rusqlite::limits::Limit;
use rusqlite::types::{ToSqlOutput, Value as Sql, ValueRef};
use rusqlite::{params_from_iter, Connection, ErrorCode, OpenFlags};
use serde_json::Value;
use std::collections::HashSet;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio_util::sync::CancellationToken;

#[cfg(test)]
mod tests;

/// The table the records are in.
pub const TABLE: &str = "result";
/// The longest query accepted.
const MAX_SQL_CHARS: usize = 2000;
/// The most rows a query answers, before the limit on their characters.
const MAX_ROWS: usize = 200;
/// The longest text, and the largest row, anywhere in a query.
const MAX_TEXT: i32 = 100_000;
/// How many of SQLite's steps are between two looks at the limits.
const STEPS: i32 = 25;

/// Every function a query may call. None reads anything but what it is given.
const FUNCTIONS: &[&str] = &[
    "->",
    "->>",
    "abs",
    "avg",
    "coalesce",
    "concat",
    "concat_ws",
    "count",
    "cume_dist",
    "date",
    "datetime",
    "dense_rank",
    "first_value",
    "format",
    "glob",
    "group_concat",
    "if",
    "ifnull",
    "iif",
    "instr",
    "json",
    "json_array",
    "json_array_length",
    "json_extract",
    "json_object",
    "json_type",
    "json_valid",
    "julianday",
    "lag",
    "last_value",
    "lead",
    "length",
    "like",
    "lower",
    "ltrim",
    "max",
    "min",
    "nth_value",
    "ntile",
    "nullif",
    "percent_rank",
    "printf",
    "rank",
    "replace",
    "round",
    "row_number",
    "rtrim",
    "sign",
    "strftime",
    "string_agg",
    "substr",
    "substring",
    "sum",
    "time",
    "total",
    "trim",
    "typeof",
    "unixepoch",
    "upper",
];

/// What to do about a row that is too long.
const FEWER: &str = "Pick only the columns you need, and a part of a long text with substr.";

/// What one query may take.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    pub time: Duration,
    /// Bytes, the table itself among them.
    pub memory: i64,
}

impl Default for Limits {
    fn default() -> Limits {
        Limits {
            time: Duration::from_secs(5),
            memory: 64 * 1024 * 1024,
        }
    }
}

/// A query that is not run, or gave nothing, in words for the model.
#[derive(Debug, PartialEq, Eq)]
pub struct Refused {
    pub reason: String,
    /// What to send instead.
    pub fix: String,
}

fn refused(reason: impl Into<String>, fix: impl Into<String>) -> Refused {
    Refused {
        reason: reason.into(),
        fix: fix.into(),
    }
}

/// What a query found.
#[derive(Debug, PartialEq)]
pub struct Found {
    pub columns: Vec<String>,
    pub rows: Vec<Vec<Value>>,
    /// More rows matched than are here.
    pub more: bool,
}

/// The type of the column that holds every value as it is, `TEXT` otherwise.
fn sql_type<'a>(values: impl Iterator<Item = &'a Value>) -> &'static str {
    let mut found: Option<&'static str> = None;
    for value in values {
        let this = match value {
            Value::Null => continue,
            Value::Bool(_) => "BOOLEAN",
            Value::Number(n) if n.is_i64() => "INTEGER",
            Value::Number(n) if n.is_f64() => "REAL",
            _ => return "TEXT",
        };
        found = match (found, this) {
            (None, this) => Some(this),
            (Some(known), this) if known == this => Some(this),
            (Some("INTEGER" | "REAL"), "INTEGER" | "REAL") => Some("REAL"),
            _ => return "TEXT",
        };
    }
    found.unwrap_or("TEXT")
}

/// The longest name of a column that is used as it came.
const MAX_NAME: usize = 64;

/// Whether the answer's own name for a column may stand in the table's
/// definition: letters, digits, spaces and a few signs. None of them ends a
/// quoted name or a statement.
fn is_plain_name(name: &str) -> bool {
    let is_part = |c: char| c.is_alphanumeric() || " _-./%()&+:#$₹,".contains(c);
    !name.is_empty() && name.chars().count() <= MAX_NAME && name.chars().all(is_part)
}

/// The table's columns as a query sees them, and their types: names that
/// differ without regard to case, which SQLite does not look at. SECURITY:
/// they are the only text of a connector that becomes a part of an SQL
/// statement, so one that is not plain ([`is_plain_name`]) gets a name made
/// here (`column_3`).
pub fn columns(records: &Records) -> Vec<(String, &'static str)> {
    let mut taken = HashSet::new();
    let named = records.columns.iter().enumerate().map(|(index, column)| {
        let base = match column.trim() {
            name if is_plain_name(name) => name.to_string(),
            _ => format!("column_{}", index + 1),
        };
        let (mut name, mut next) = (base.clone(), 2);
        while !taken.insert(name.to_lowercase()) {
            name = format!("{}_{}", base, next);
            next += 1;
        }
        let values = records.rows.iter().filter_map(|row| row.get(index));
        (name, sql_type(values))
    });
    named.collect()
}

/// A column's name as SQL writes it.
pub fn quoted(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

/// A value as its column keeps it: what is no text of its own goes in as
/// JSON.
struct Cell<'a>(&'a Value, &'static str);

impl rusqlite::ToSql for Cell<'_> {
    fn to_sql(&self) -> rusqlite::Result<ToSqlOutput<'_>> {
        let Cell(value, sql_type) = self;
        let owned = |v: Sql| Ok(ToSqlOutput::Owned(v));
        match (value, *sql_type) {
            (Value::Null, _) => owned(Sql::Null),
            (Value::String(text), _) => Ok(ToSqlOutput::Borrowed(ValueRef::Text(text.as_bytes()))),
            (Value::Bool(on), "BOOLEAN") => owned(Sql::Integer(i64::from(*on))),
            (Value::Number(n), "INTEGER") if n.is_i64() => {
                owned(Sql::Integer(n.as_i64().unwrap_or_default()))
            }
            (Value::Number(n), "REAL") => owned(n.as_f64().map_or(Sql::Null, Sql::Real)),
            _ => owned(Sql::Text(value.to_string())),
        }
    }
}

fn load(
    conn: &Connection,
    columns: &[(String, &'static str)],
    records: &Records,
) -> rusqlite::Result<()> {
    let declared = columns.iter().map(|(name, t)| {
        // A text that reads as a number stays a text.
        let kept_as = if *t == "TEXT" { "TEXT" } else { "" };
        format!("{} {}", quoted(name), kept_as)
    });
    let declared: Vec<String> = declared.collect();
    let marks = vec!["?"; columns.len()].join(", ");
    // One statement and no more: `execute` refuses a second.
    conn.execute(
        &format!("CREATE TABLE {} ({})", TABLE, declared.join(", ")),
        [],
    )?;
    let mut insert = conn.prepare(&format!("INSERT INTO {} VALUES ({})", TABLE, marks))?;
    for row in &records.rows {
        let cells = row
            .iter()
            .zip(columns)
            .map(|(value, (_, t))| Cell(value, t));
        insert.execute(params_from_iter(cells))?;
    }
    Ok(())
}

/// What a statement may do: read the table and call a known function. A read
/// of no column is a count of something named in the query itself.
fn may(asked: AuthContext<'_>) -> Authorization {
    let allowed = match asked.action {
        AuthAction::Select => true,
        AuthAction::Read {
            table_name,
            column_name,
        } => column_name.is_empty() || table_name.eq_ignore_ascii_case(TABLE),
        AuthAction::Function { function_name } => {
            FUNCTIONS.contains(&function_name.to_ascii_lowercase().as_str())
        }
        _ => false,
    };
    match allowed {
        true => Authorization::Allow,
        false => Authorization::Deny,
    }
}

/// Why a query was stopped.
const WENT_ON: u8 = 0;
const TOO_LONG: u8 = 1;
const TOO_MUCH: u8 = 2;
const STOPPED: u8 = 3;

/// The bytes SQLite holds, of every database of the app.
fn held() -> i64 {
    // SAFETY: it reads one counter of the library and takes no argument.
    unsafe { rusqlite::ffi::sqlite3_memory_used() }
}

/// Stop the query at its limits, and say which it was.
fn watched(
    conn: &mut Connection,
    limits: Limits,
    before: i64,
    stop: CancellationToken,
) -> rusqlite::Result<Arc<AtomicU8>> {
    let why = Arc::new(AtomicU8::new(WENT_ON));
    let (until, told) = (Instant::now() + limits.time, why.clone());
    let look = move || {
        let over = if stop.is_cancelled() {
            STOPPED
        } else if Instant::now() >= until {
            TOO_LONG
        } else if held().saturating_sub(before) > limits.memory {
            TOO_MUCH
        } else {
            return false;
        };
        told.store(over, Ordering::Relaxed);
        true
    };
    conn.progress_handler(STEPS, Some(look))?;
    Ok(why)
}

/// A database that holds the records and lets a query do nothing else.
fn sealed(records: &Records, columns: &[(String, &'static str)]) -> rusqlite::Result<Connection> {
    let flags = OpenFlags::SQLITE_OPEN_READ_WRITE
        | OpenFlags::SQLITE_OPEN_CREATE
        | OpenFlags::SQLITE_OPEN_MEMORY
        | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let mut conn = Connection::open_in_memory_with_flags(flags)?;
    conn.set_limit(Limit::SQLITE_LIMIT_LENGTH, MAX_TEXT)?;
    conn.execute_batch("PRAGMA journal_mode = OFF; PRAGMA temp_store = MEMORY;")?;
    conn.execute_batch("BEGIN")?;
    load(&conn, columns, records)?;
    conn.execute_batch("COMMIT; PRAGMA query_only = ON;")?;
    conn.set_db_config(DbConfig::SQLITE_DBCONFIG_DEFENSIVE, true)?;
    for (limit, most) in [
        (Limit::SQLITE_LIMIT_SQL_LENGTH, MAX_SQL_CHARS as i32 * 4),
        (Limit::SQLITE_LIMIT_ATTACHED, 0),
        (Limit::SQLITE_LIMIT_EXPR_DEPTH, 100),
        (Limit::SQLITE_LIMIT_COMPOUND_SELECT, 20),
        (Limit::SQLITE_LIMIT_COLUMN, 256),
        (Limit::SQLITE_LIMIT_LIKE_PATTERN_LENGTH, 200),
        (Limit::SQLITE_LIMIT_WORKER_THREADS, 0),
    ] {
        conn.set_limit(limit, most)?;
    }
    conn.authorizer(Some(may))?;
    Ok(conn)
}

/// A value as JSON; what JSON has no form for is null.
fn plain(value: ValueRef<'_>) -> Value {
    match value {
        ValueRef::Integer(n) => n.into(),
        ValueRef::Real(n) => serde_json::Number::from_f64(n).map_or(Value::Null, Value::Number),
        ValueRef::Text(text) => String::from_utf8_lossy(text).into(),
        ValueRef::Null | ValueRef::Blob(_) => Value::Null,
    }
}

fn chars(value: &impl serde::Serialize) -> usize {
    serde_json::to_string(value).map_or(0, |text| text.chars().count())
}

enum Failed {
    /// It explains, or answers no rows.
    NoSelect,
    /// Its first row alone is longer than the answer may be.
    LongRow,
    Sql(rusqlite::Error),
}

impl From<rusqlite::Error> for Failed {
    fn from(e: rusqlite::Error) -> Failed {
        Failed::Sql(e)
    }
}

fn select(conn: &Connection, sql: &str, max_chars: usize) -> Result<Found, Failed> {
    let mut statement = conn.prepare(sql)?;
    if !statement.readonly() || statement.is_explain() != 0 || statement.column_count() == 0 {
        return Err(Failed::NoSelect);
    }
    let columns: Vec<String> = statement.column_names().map(str::to_string).collect();
    let (many, mut used) = (columns.len(), chars(&columns));
    let mut found = Found {
        columns,
        rows: Vec::new(),
        more: false,
    };
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let values = (0..many).map(|index| row.get_ref(index).map(plain));
        let values: Vec<Value> = values.collect::<rusqlite::Result<_>>()?;
        let cost = chars(&values) + 1;
        if found.rows.is_empty() && used + cost > max_chars {
            return Err(Failed::LongRow);
        }
        if found.rows.len() == MAX_ROWS || used + cost > max_chars {
            found.more = true;
            break;
        }
        used += cost;
        found.rows.push(values);
    }
    Ok(found)
}

/// Why a query gave nothing, in words for the model.
fn told(e: Failed, why: u8, limits: Limits, columns: &[(String, &'static str)]) -> Refused {
    let less = format!(
        "Ask for less: filter with WHERE and do not join {} to itself.",
        TABLE
    );
    let e = match e {
        Failed::NoSelect => {
            let one = format!("Send one SELECT over {}.", TABLE);
            return refused("only a SELECT runs here.", one);
        }
        Failed::LongRow => {
            return refused("a row of it is longer than an answer may be.", FEWER);
        }
        Failed::Sql(e) => e,
    };
    let code = e.sqlite_error_code();
    match (why, code) {
        (TOO_LONG, _) => {
            let seconds = limits.time.as_secs_f32();
            return refused(format!("it ran past {} seconds.", seconds), less);
        }
        (TOO_MUCH, _) | (_, Some(ErrorCode::OutOfMemory)) => {
            return refused("it needed more memory than a query may use.", less);
        }
        (STOPPED, _) => return refused("the answer was stopped.", "Do not send it again."),
        (_, Some(ErrorCode::TooBig)) => {
            return refused(
                format!("a text or a row in it is over {} bytes.", MAX_TEXT),
                FEWER,
            );
        }
        (_, Some(ErrorCode::AuthorizationForStatementDenied)) => {
            return refused(
                format!(
                    "it does more than read the table {} with SQLite's own functions.",
                    TABLE
                ),
                format!("Send one SELECT over {}, with no recursion.", TABLE),
            );
        }
        _ => {}
    }
    if matches!(e, rusqlite::Error::MultipleStatement) {
        return refused(
            "it holds more than one statement.",
            "Send exactly one SELECT.",
        );
    }
    let known = columns.iter().map(|(name, t)| format!("{} {}", name, t));
    let known: Vec<String> = known.collect();
    let text = e.to_string();
    let line: String = text
        .lines()
        .next()
        .unwrap_or_default()
        .chars()
        .take(300)
        .collect();
    refused(
        format!("it failed: {}", line),
        format!("The table {} has columns: {}.", TABLE, known.join(", ")),
    )
}

/// Run one SELECT over `records`; the rows are at most `max_chars`
/// characters. Blocking, at most about [`Limits::time`].
pub fn run(
    records: &Records,
    sql: &str,
    max_chars: usize,
    limits: Limits,
    stop: CancellationToken,
) -> Result<Found, Refused> {
    let sql = sql.trim().trim_end_matches(';').trim();
    if sql.is_empty() {
        return Err(refused(
            "it is empty.",
            format!("Send one SELECT over {}.", TABLE),
        ));
    }
    if sql.chars().count() > MAX_SQL_CHARS {
        return Err(refused(
            format!("it is longer than {} characters.", MAX_SQL_CHARS),
            "Send a shorter SELECT.",
        ));
    }
    let columns = columns(records);
    let before = held();
    let mut conn = match sealed(records, &columns) {
        Ok(conn) => conn,
        Err(e) => {
            tracing::warn!("A connector's answer could not be queried: {}", e);
            return Err(refused(
                "this answer's records cannot be queried.",
                "Read it by page instead.",
            ));
        }
    };
    let why = watched(&mut conn, limits, before, stop)
        .map_err(|e| told(Failed::Sql(e), WENT_ON, limits, &columns))?;
    let found = select(&conn, sql, max_chars);
    found.map_err(|e| told(e, why.load(Ordering::Relaxed), limits, &columns))
}
