//! The connectors as they are saved: one `ag_mcp_server` row each (the
//! web's table and column names, less the per-tool permissions and views
//! the desktop does not have yet), and the header values, sealed in
//! `ag_secret` (`headers::secret_name`) and never in the row.
//!
//! - A module's server has a row only once the trader has tested or
//!   switched it; the row holds the switch and the test, nothing of what
//!   the module says about itself.
//! - **`config_rev` moves with every change to an address or a header
//!   value**, in the same transaction. A test counts only while
//!   `tested_rev` equals it, and every switch or test result is written
//!   only while the revision is still the one it was decided on, so a test
//!   that finished after an edit cannot switch the edited connector on.
//! - Header values are read together with the revision they belong to
//!   ([`credentials`]), so a key saved for a new address is never sent to
//!   the old one.

use super::headers::{secret_name, Credentials, Given, Header};
use super::modules;
use super::registry::Source;
use crate::agent::conversations::store::stamp;
use crate::agent::models::{error_kind, secrets};
use crate::agent::reply::Refusal;
use crate::db::sqlite::write_transaction;
use crate::error::{AppError, Result};
use crate::security::{Secret, SecurityManager};
use crate::state::AppState;
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Map, Value};

/// The most connectors a trader may add.
pub const MAX_CUSTOM: i64 = 20;
const MAX_TEST_MESSAGE_CHARS: usize = 500;

const NOT_SAVED: &str = "OpenAlgo could not save the connector. Try again.";
pub const GONE: &str = "That connector is not there any more.";

/// How a connector the trader added proves who it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthMethod {
    Header,
    None,
}

impl AuthMethod {
    pub fn as_str(self) -> &'static str {
        match self {
            AuthMethod::Header => "header",
            AuthMethod::None => "none",
        }
    }
}

/// One saved connector.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub key: String,
    pub source: Source,
    pub title: String,
    pub url: String,
    pub description: String,
    pub use_for: String,
    pub enabled: bool,
    pub header_names: Vec<String>,
    pub config_rev: i64,
    pub tested_rev: Option<i64>,
    pub last_test_ok: Option<bool>,
    pub last_tested_at: Option<String>,
    pub last_test_message: Option<String>,
    /// The tools its last passing test listed, as `manage::tool_row` wrote
    /// them.
    pub tools: Vec<Value>,
    pub server_info: Map<String, Value>,
}

impl Row {
    /// The last test passed against the address and headers saved now.
    pub fn test_current(&self) -> bool {
        self.last_test_ok == Some(true) && self.tested_rev == Some(self.config_rev)
    }
}

/// Migration `123_agent_mcp_connectors`.
pub fn migrate(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS ag_mcp_server (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            key TEXT NOT NULL UNIQUE,
            source TEXT NOT NULL,
            title TEXT,
            url TEXT,
            description TEXT,
            use_for TEXT,
            enabled INTEGER NOT NULL DEFAULT 0,
            header_names TEXT,
            server_info TEXT,
            auth_method TEXT,
            config_rev INTEGER NOT NULL DEFAULT 0,
            tested_rev INTEGER,
            last_test_ok INTEGER,
            last_tested_at TEXT,
            last_test_message TEXT,
            last_test_tools TEXT,
            created_at TEXT NOT NULL,
            updated_at TEXT NOT NULL
        );",
    )?;
    Ok(())
}

const COLUMNS: &str =
    "key, source, title, url, description, use_for, enabled, header_names, config_rev,
    tested_rev, last_test_ok, last_tested_at, last_test_message, last_test_tools, server_info";

fn row_of(r: &rusqlite::Row<'_>) -> rusqlite::Result<Row> {
    let text = |name: &str| -> rusqlite::Result<String> {
        Ok(r.get::<_, Option<String>>(name)?.unwrap_or_default())
    };
    Ok(Row {
        key: r.get("key")?,
        source: match text("source")?.as_str() {
            "custom" => Source::Custom,
            _ => Source::Builtin,
        },
        title: text("title")?,
        url: text("url")?,
        description: text("description")?,
        use_for: text("use_for")?,
        enabled: r.get("enabled")?,
        header_names: serde_json::from_str(&text("header_names")?).unwrap_or_default(),
        config_rev: r.get("config_rev")?,
        tested_rev: r.get("tested_rev")?,
        last_test_ok: r.get("last_test_ok")?,
        last_tested_at: r.get("last_tested_at")?,
        last_test_message: r.get("last_test_message")?,
        tools: serde_json::from_str(&text("last_test_tools")?).unwrap_or_default(),
        server_info: serde_json::from_str(&text("server_info")?).unwrap_or_default(),
    })
}

/// Every saved connector, oldest first. `None` when they cannot be read,
/// which is not the same as "none saved".
pub fn read(app: &AppState) -> Option<Vec<Row>> {
    app.sqlite
        .conn()
        .and_then(|conn| rows(&conn))
        .inspect_err(|e| tracing::error!("Could not read the connectors: {}", e))
        .ok()
}

fn rows(conn: &Connection) -> Result<Vec<Row>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {} FROM ag_mcp_server ORDER BY id",
        COLUMNS
    ))?;
    let rows = stmt
        .query_map([], row_of)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

fn find(conn: &Connection, key: &str) -> rusqlite::Result<Option<Row>> {
    conn.query_row(
        &format!("SELECT {} FROM ag_mcp_server WHERE key = ?1", COLUMNS),
        [key],
        row_of,
    )
    .optional()
}

/// The keys connectors hold now, a module's servers and the reserved names
/// among them.
pub fn taken_keys(app: &AppState) -> Vec<String> {
    let shipped = modules::all()
        .iter()
        .flat_map(|m| m.servers.iter().map(|s| s.key.clone()));
    let saved = read(app).unwrap_or_default().into_iter().map(|r| r.key);
    shipped.chain(saved).collect()
}

/// A connector's header values, or why there are none to send.
pub enum Keys {
    Ready(Credentials),
    /// The connector was changed since `revision` was read.
    Changed,
    /// A saved value cannot be opened.
    Unreadable,
}

/// The header values a connector sent at `revision`. The revision is read
/// after the values, and every change to a value moves it in the same
/// transaction, so a value that belongs to another address is never
/// answered.
pub fn credentials(app: &AppState, key: &str, names: &[String], revision: i64) -> Keys {
    let Ok(conn) = app.sqlite.conn() else {
        return Keys::Unreadable;
    };
    let values: Option<Vec<(String, Secret)>> = names
        .iter()
        .map(|name| {
            let value = secrets::get(&conn, &app.security, &secret_name(key, name))?;
            Some((name.clone(), value))
        })
        .collect();
    let now: rusqlite::Result<Option<i64>> = conn
        .query_row(
            "SELECT config_rev FROM ag_mcp_server WHERE key = ?1",
            [key],
            |r| r.get(0),
        )
        .optional();
    match (now, values) {
        (Ok(Some(rev)), Some(values)) if rev == revision => Keys::Ready(Credentials::new(values)),
        (Ok(Some(rev)), None) if rev == revision => Keys::Unreadable,
        (Ok(_), _) => Keys::Changed,
        (Err(_), _) => Keys::Unreadable,
    }
}

/// Each header's name, whether a value is saved, and its fingerprint.
/// Never a value.
pub fn header_states(app: &AppState, key: &str, names: &[String]) -> Vec<Value> {
    let secret_names: Vec<String> = names.iter().map(|name| secret_name(key, name)).collect();
    let found = app
        .sqlite
        .conn()
        .and_then(|conn| secrets::describe(&conn, &secret_names))
        .inspect_err(|e| tracing::error!("Could not read the headers of {}: {}", key, e))
        .unwrap_or_default();
    names
        .iter()
        .zip(&secret_names)
        .map(|(name, secret)| {
            let saved = found.get(secret).filter(|s| s.has_value);
            json!({
                "name": name,
                "set": saved.is_some(),
                "fingerprint": saved.map(|s| s.fingerprint.clone()),
            })
        })
        .collect()
}

/// Why a write did not happen: refused, or the database failed.
enum Failure {
    Refused(Refusal),
    Database(AppError),
}

impl Failure {
    /// What the trader is told; the database's reason goes to the log, its
    /// kind only.
    fn refusal(self, action: &str) -> Refusal {
        match self {
            Failure::Refused(refusal) => refusal,
            Failure::Database(e) => {
                let kind = match &e {
                    AppError::Database(e) => error_kind(e),
                    _ => "pool".to_string(),
                };
                tracing::error!("Could not {} a connector: {}", action, kind);
                Refusal::new(500, NOT_SAVED, None)
            }
        }
    }
}

impl From<Refusal> for Failure {
    fn from(refusal: Refusal) -> Self {
        Failure::Refused(refusal)
    }
}

impl From<rusqlite::Error> for Failure {
    fn from(e: rusqlite::Error) -> Self {
        Failure::Database(e.into())
    }
}

impl From<AppError> for Failure {
    fn from(e: AppError) -> Self {
        Failure::Database(e)
    }
}

/// Run `work` in one writing transaction, committed only when it succeeds,
/// and have the connectors read again.
fn write<T>(
    app: &AppState,
    action: &str,
    work: impl FnOnce(&Connection) -> std::result::Result<T, Failure>,
) -> std::result::Result<T, Refusal> {
    let attempt = || -> std::result::Result<T, Failure> {
        let conn = app.sqlite.conn()?;
        let tx = write_transaction(&conn)?;
        let done = work(&tx)?;
        tx.commit()?;
        Ok(done)
    };
    let done = attempt();
    app.agent.mcp().reload();
    done.map_err(|failure| failure.refusal(action))
}

/// A test's outcome as it is saved.
#[derive(Debug, Clone, Default)]
pub struct Tested {
    pub ok: bool,
    pub message: String,
    pub tools: Vec<Value>,
    pub server_info: Map<String, Value>,
}

/// A connector the trader is adding, every field checked
/// (`adding::draft`).
pub struct Draft {
    pub key: String,
    pub title: String,
    pub url: String,
    pub description: String,
    pub use_for: String,
    pub headers: Vec<(String, Secret)>,
    pub auth_method: AuthMethod,
}

fn taken(key: &str) -> Refusal {
    Refusal::new(
        409,
        format!("A connector called {} already exists.", key),
        None,
    )
}

/// Whether another connector may be added under `key`.
fn room_for(conn: &Connection, key: &str) -> std::result::Result<(), Failure> {
    if find(conn, key)?.is_some() {
        return Err(taken(key).into());
    }
    let custom: i64 = conn.query_row(
        "SELECT COUNT(*) FROM ag_mcp_server WHERE source = 'custom'",
        [],
        |r| r.get(0),
    )?;
    if custom >= MAX_CUSTOM {
        let full = format!("OpenAlgo keeps at most {} connectors you add.", MAX_CUSTOM);
        return Err(Refusal::new(409, full, None).into());
    }
    Ok(())
}

/// [`room_for`] before the server is contacted.
pub fn check_room(app: &AppState, key: &str) -> std::result::Result<(), Refusal> {
    let checked = app
        .sqlite
        .conn()
        .map_err(Failure::from)
        .and_then(|conn| room_for(&conn, key));
    checked.map_err(|failure| failure.refusal("check"))
}

fn put_header(
    conn: &Connection,
    security: &SecurityManager,
    key: &str,
    (name, value): &(String, Secret),
) -> std::result::Result<(), Failure> {
    secrets::set(conn, security, &secret_name(key, name), value.expose())
        .map_err(|_| Refusal::new(500, NOT_SAVED, None).into())
}

fn as_json<T: serde::Serialize>(value: &T) -> String {
    serde_json::to_string(value).unwrap_or_default()
}

/// Save a new connector that has just passed its test, switched on, its
/// header values and its test with it.
pub fn create(app: &AppState, draft: &Draft, tested: &Tested) -> std::result::Result<(), Refusal> {
    write(app, "add", |conn| {
        room_for(conn, &draft.key)?;
        let names: Vec<&str> = draft
            .headers
            .iter()
            .map(|(name, _)| name.as_str())
            .collect();
        let now = stamp(app.now());
        conn.execute(
            "INSERT INTO ag_mcp_server (key, source, title, url, description, use_for, enabled,
                 header_names, auth_method, config_rev, created_at, updated_at)
             VALUES (?1, 'custom', ?2, ?3, ?4, ?5, 1, ?6, ?7, 0, ?8, ?8)",
            params![
                draft.key,
                draft.title,
                draft.url,
                draft.description,
                draft.use_for,
                as_json(&names),
                draft.auth_method.as_str(),
                now,
            ],
        )?;
        for header in &draft.headers {
            put_header(conn, &app.security, &draft.key, header)?;
        }
        write_test(app, conn, &draft.key, 0, tested)?;
        Ok(())
    })
}

/// Write a test's outcome while the row is still at `revision`; true when
/// it was. The tools and the server's own words are kept only from a
/// passing test.
fn write_test(
    app: &AppState,
    conn: &Connection,
    key: &str,
    revision: i64,
    tested: &Tested,
) -> rusqlite::Result<bool> {
    let message: String = tested
        .message
        .chars()
        .take(MAX_TEST_MESSAGE_CHARS)
        .collect();
    let written = conn.execute(
        "UPDATE ag_mcp_server
            SET tested_rev = ?2, last_test_ok = ?3, last_tested_at = ?4, last_test_message = ?5,
                last_test_tools = CASE WHEN ?3 THEN ?6 ELSE last_test_tools END,
                server_info = CASE WHEN ?3 THEN ?7 ELSE server_info END,
                updated_at = ?4
          WHERE key = ?1 AND config_rev = ?2",
        params![
            key,
            revision,
            tested.ok,
            stamp(app.now()),
            message,
            as_json(&tested.tools),
            as_json(&tested.server_info),
        ],
    )?;
    Ok(written == 1)
}

/// The row of a module's server, made on the first change to it with the
/// module's own default for its switch.
fn module_row(app: &AppState, conn: &Connection, key: &str) -> rusqlite::Result<()> {
    if let Some((module, _)) = modules::server(key) {
        conn.execute(
            "INSERT INTO ag_mcp_server (key, source, enabled, created_at, updated_at)
             VALUES (?1, 'builtin', ?2, ?3, ?3) ON CONFLICT(key) DO NOTHING",
            params![key, module.default_enabled, stamp(app.now())],
        )?;
    }
    Ok(())
}

/// Record a test begun at `revision`. Nothing is written when the
/// connector was changed or deleted meanwhile.
pub fn record_test(
    app: &AppState,
    key: &str,
    revision: i64,
    tested: &Tested,
) -> std::result::Result<bool, Refusal> {
    write(app, "record the test of", |conn| {
        module_row(app, conn, key)?;
        Ok(write_test(app, conn, key, revision, tested)?)
    })
}

/// Switch a connector on or off. A connector the trader added goes on only
/// while its last test passed against what is saved now, checked in the
/// write itself.
pub fn set_enabled(app: &AppState, key: &str, enabled: bool) -> std::result::Result<(), Refusal> {
    write(app, "switch", |conn| {
        module_row(app, conn, key)?;
        let row = find(conn, key)?.ok_or_else(|| Refusal::new(404, GONE, None))?;
        if enabled && row.source == Source::Custom && !row.test_current() {
            let untested = format!("Test {} and see it pass before switching it on.", row.title);
            return Err(Refusal::new(409, untested, None).into());
        }
        conn.execute(
            "UPDATE ag_mcp_server SET enabled = ?2, updated_at = ?3 WHERE key = ?1",
            params![key, enabled, stamp(app.now())],
        )?;
        Ok(())
    })
}

/// A connector the trader added, or why it cannot be `verb`.
fn custom(conn: &Connection, key: &str, verb: &str) -> std::result::Result<Row, Failure> {
    let builtin = || {
        let words = format!(
            "This connector is part of OpenAlgo, so it cannot be {}. You can switch it off.",
            verb
        );
        Refusal::new(409, words, None)
    };
    if modules::server(key).is_some() {
        return Err(builtin().into());
    }
    let row = find(conn, key)?.ok_or_else(|| Refusal::new(404, GONE, None))?;
    match row.source {
        Source::Custom => Ok(row),
        Source::Builtin => Err(builtin().into()),
    }
}

/// An edit of a connector the trader added, every field checked.
pub struct Edit {
    pub title: String,
    pub url: String,
    pub description: String,
    pub use_for: String,
    pub headers: Vec<Header>,
    /// A new way to prove who it is; none keeps the one it has.
    pub auth_method: Option<AuthMethod>,
    /// The new settings have already passed a test: the revision they were
    /// tested against, the test, and whether the connector is on.
    pub proven: Option<Proven>,
}

pub struct Proven {
    pub revision: i64,
    pub tested: Tested,
    pub enabled: bool,
}

/// Save an edit. The connector is switched off and has to pass a test
/// again, unless the edit is `proven`; a new address forgets what the old
/// server listed and said.
pub fn update(app: &AppState, key: &str, edit: &Edit) -> std::result::Result<(), Refusal> {
    write(app, "edit", |conn| {
        let row = custom(conn, key, "edited")?;
        if edit
            .proven
            .as_ref()
            .is_some_and(|p| p.revision != row.config_rev)
        {
            let changed = "This connector was changed meanwhile. Try again.";
            return Err(Refusal::new(409, changed, None).into());
        }
        replace_headers(app, conn, &row, &edit.headers)?;
        let names: Vec<&str> = edit.headers.iter().map(|h| h.name.as_str()).collect();
        let revision = row.config_rev + 1;
        let moved = edit.url != row.url;
        conn.execute(
            "UPDATE ag_mcp_server
                SET title = ?2, url = ?3, description = ?4, use_for = ?5, header_names = ?6,
                    auth_method = COALESCE(?7, auth_method), enabled = ?8, config_rev = ?9,
                    tested_rev = NULL, last_test_ok = NULL, last_tested_at = NULL,
                    last_test_message = NULL,
                    last_test_tools = CASE WHEN ?10 THEN NULL ELSE last_test_tools END,
                    server_info = CASE WHEN ?10 THEN NULL ELSE server_info END,
                    updated_at = ?11
              WHERE key = ?1",
            params![
                key,
                edit.title,
                edit.url,
                edit.description,
                edit.use_for,
                as_json(&names),
                edit.auth_method.map(AuthMethod::as_str),
                edit.proven.as_ref().is_some_and(|p| p.enabled),
                revision,
                moved,
                stamp(app.now()),
            ],
        )?;
        if let Some(proven) = &edit.proven {
            write_test(app, conn, key, revision, &proven.tested)?;
        }
        Ok(())
    })
}

/// Seal the new values, keep the ones kept, and delete the rest.
fn replace_headers(
    app: &AppState,
    conn: &Connection,
    row: &Row,
    headers: &[Header],
) -> std::result::Result<(), Failure> {
    let kept = |name: &String| {
        headers
            .iter()
            .any(|h| &h.name == name && matches!(h.value, Given::Kept))
    };
    for name in row.header_names.iter().filter(|name| !kept(name)) {
        secrets::delete(conn, &secret_name(&row.key, name))?;
    }
    for header in headers {
        if let Given::New(value) = &header.value {
            let sent = (header.name.clone(), value.clone());
            put_header(conn, &app.security, &row.key, &sent)?;
        }
    }
    Ok(())
}

/// Delete a connector the trader added and every value saved for it.
pub fn delete(app: &AppState, key: &str) -> std::result::Result<(), Refusal> {
    write(app, "delete", |conn| {
        let row = custom(conn, key, "deleted")?;
        for name in &row.header_names {
            secrets::delete(conn, &secret_name(&row.key, name))?;
        }
        conn.execute("DELETE FROM ag_mcp_server WHERE key = ?1", [key])?;
        Ok(())
    })
}

/// A fresh start or an account reset took every sealed value: a connector
/// that sends one goes off and has to pass a test again once its values are
/// entered.
pub fn forget_values(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE ag_mcp_server
            SET enabled = 0, config_rev = config_rev + 1, tested_rev = NULL, last_test_ok = NULL,
                last_tested_at = NULL, last_test_message = NULL
          WHERE COALESCE(header_names, '[]') <> '[]'",
        [],
    )?;
    Ok(())
}
