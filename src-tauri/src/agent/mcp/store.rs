//! The connectors as they are saved: one `ag_mcp_server` row each (the
//! web's table and column names, less the views the desktop does not have
//! yet), and the header values, sealed in `ag_secret`
//! (`headers::secret_name`) and never in the row.
//!
//! - A module's server has a row only once the trader has tested or
//!   switched it; the row holds the switch and the test, nothing of what
//!   the module says about itself.
//! - **`config_rev` moves with every change to an address or a header
//!   value**, in the same transaction. A test counts only while
//!   `tested_rev` equals it, and an edit or a test result is written only
//!   while the connector is still the one it was decided on, so a test that
//!   finished after an edit cannot switch the edited connector on.
//! - **A key may be taken again after a delete, so it does not name a
//!   connector on its own**: [`Version`] adds the row, which is never used
//!   twice, and every comparison is of both.
//! - **What a tool may do is decided in the write that saves it**, on the row
//!   as it is then ([`set_permissions`]). Adding a connector accepts the
//!   tools its test listed (`tool_accepted`); no later test does, the first
//!   one at a new address included.
//! - Header values are read together with the version they belong to
//!   ([`credentials`]), so a key saved for a new address is never sent to
//!   the old one. Nor does a saved value move to another server with an
//!   edit: [`update`] refuses one that keeps it (the web moves it).

pub mod views;

use super::address::same_server;
use super::headers::{secret_name, Credentials, Given, Header};
use super::modules;
use super::oauth::record::{self, Record, Stored};
use super::oauth::words;
use super::permissions::{all_accepted, Permission, Permissions};
use super::registry::{Connector, McpServerSpec, Source};
use super::saved_tools::with_accepted;
use crate::agent::chatgpt::custody::Began;
use crate::agent::conversations::store::stamp;
use crate::agent::models::{error_kind, secrets};
use crate::agent::reply::Refusal;
use crate::db::sqlite::migrations::add_column;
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
pub(super) const CHANGED: &str = "This connector was changed meanwhile. Try again.";

/// How a connector the trader added proves who it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthMethod {
    Header,
    None,
    /// The trader signs in to it in the browser.
    Browser,
    /// OpenAlgo's own access, for a client ID and secret.
    Auto,
}

impl AuthMethod {
    pub fn as_str(self) -> &'static str {
        match self {
            AuthMethod::Header => "header",
            AuthMethod::None => "none",
            AuthMethod::Browser => "oauth",
            AuthMethod::Auto => "auto",
        }
    }

    /// Whether it sends access of a sign-in (`oauth`).
    pub fn signs_in(self) -> bool {
        matches!(self, AuthMethod::Browser | AuthMethod::Auto)
    }

    fn named(name: &str) -> Option<AuthMethod> {
        [
            AuthMethod::Header,
            AuthMethod::None,
            AuthMethod::Browser,
            AuthMethod::Auto,
        ]
        .into_iter()
        .find(|method| method.as_str() == name)
    }
}

/// One connector as it was saved at one moment: its row and that row's
/// `config_rev`. A module's server has row 0 whether it has a row yet or
/// not: it cannot be deleted, so its key is never taken again.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Version {
    pub row: i64,
    pub revision: i64,
}

/// One saved connector.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    /// The row's own number (`AUTOINCREMENT`), never used again.
    pub id: i64,
    pub key: String,
    pub source: Source,
    pub title: String,
    pub url: String,
    pub description: String,
    pub use_for: String,
    pub enabled: bool,
    pub header_names: Vec<String>,
    /// How it proves who it is; none for a module's server.
    pub auth_method: Option<AuthMethod>,
    /// What each of its tools may do without the trader.
    pub permissions: Permissions,
    pub config_rev: i64,
    pub tested_rev: Option<i64>,
    pub last_test_ok: Option<bool>,
    pub last_tested_at: Option<String>,
    pub last_test_message: Option<String>,
    /// The tools its last passing test listed, as `saved_tools::rows` wrote
    /// them.
    pub tools: Vec<Value>,
    pub server_info: Map<String, Value>,
    /// The chat shows the pages its tools come with ([`views`]).
    pub shows_views: bool,
}

impl Row {
    pub fn version(&self) -> Version {
        Version {
            row: match self.source {
                Source::Builtin => 0,
                Source::Custom => self.id,
            },
            revision: self.config_rev,
        }
    }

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

/// Migration `135_agent_mcp_permissions`.
pub fn migrate_permissions(conn: &Connection) -> Result<()> {
    add_column(conn, "ag_mcp_server", "default_permission", "TEXT")?;
    add_column(conn, "ag_mcp_server", "tool_permissions", "TEXT")?;
    add_column(conn, "ag_mcp_server", "tool_accepted", "TEXT")
}

const COLUMNS: &str =
    "id, key, source, title, url, description, use_for, enabled, header_names, auth_method,
    default_permission, tool_permissions, tool_accepted, config_rev, tested_rev, last_test_ok, last_tested_at, last_test_message, last_test_tools, server_info, show_views";

fn text(r: &rusqlite::Row<'_>, name: &str) -> rusqlite::Result<String> {
    Ok(r.get::<_, Option<String>>(name)?.unwrap_or_default())
}

/// A module's tools are allowed until the trader says otherwise. A connector
/// the trader added always names its default ([`create`]); one that does not
/// asks first, as does one whose settings cannot be read.
fn permissions_of(r: &rusqlite::Row<'_>, source: Source) -> rusqlite::Result<Permissions> {
    let unset = match source {
        Source::Builtin => Permission::Allow,
        Source::Custom => Permission::Ask,
    };
    let own = match text(r, "tool_permissions")?.as_str() {
        "" => Some(Default::default()),
        saved => serde_json::from_str(saved).ok(),
    };
    let default = match text(r, "default_permission")?.as_str() {
        "" => unset,
        saved => Permission::named(saved).unwrap_or(Permission::Ask),
    };
    Ok(Permissions {
        default: if own.is_some() {
            default
        } else {
            Permission::Ask
        },
        own: own.unwrap_or_default(),
        accepted: serde_json::from_str(&text(r, "tool_accepted")?).unwrap_or_default(),
    })
}

fn row_of(r: &rusqlite::Row<'_>) -> rusqlite::Result<Row> {
    let text = |name: &str| text(r, name);
    let source = match text("source")?.as_str() {
        "custom" => Source::Custom,
        _ => Source::Builtin,
    };
    let tools: Vec<Value> = serde_json::from_str(&text("last_test_tools")?).unwrap_or_default();
    Ok(Row {
        id: r.get("id")?,
        key: r.get("key")?,
        source,
        title: text("title")?,
        url: text("url")?,
        description: text("description")?,
        use_for: text("use_for")?,
        enabled: r.get("enabled")?,
        header_names: serde_json::from_str(&text("header_names")?).unwrap_or_default(),
        auth_method: AuthMethod::named(&text("auth_method")?),
        permissions: permissions_of(r, source)?.of_shown(&tools),
        config_rev: r.get("config_rev")?,
        tested_rev: r.get("tested_rev")?,
        last_test_ok: r.get("last_test_ok")?,
        last_tested_at: r.get("last_tested_at")?,
        last_test_message: r.get("last_test_message")?,
        tools,
        server_info: serde_json::from_str(&text("server_info")?).unwrap_or_default(),
        shows_views: r.get::<_, Option<bool>>("show_views")?.unwrap_or(true),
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

/// [`read`] in an open transaction.
pub fn rows(conn: &Connection) -> Result<Vec<Row>> {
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
    keys_beside(&read(app).unwrap_or_default())
}

/// [`taken_keys`] when `saved` are the connectors there are.
pub fn keys_beside(saved: &[Row]) -> Vec<String> {
    let shipped = modules::all()
        .iter()
        .flat_map(|m| m.servers.iter().map(|s| s.key.clone()));
    shipped.chain(saved.iter().map(|r| r.key.clone())).collect()
}

/// A connector's header values, or why there are none to send.
pub enum Keys {
    Ready(Credentials),
    /// The connector saved now is not the one asked for.
    Changed,
    /// A saved value cannot be opened.
    Unreadable,
}

/// The header values a connector the trader added sends, only while the one
/// saved now is the one `spec` describes. The row is read after the values, and every change to a
/// value or an address moves its version in the same transaction, so a value
/// that belongs to another address is never answered.
pub fn credentials(app: &AppState, spec: &McpServerSpec) -> Keys {
    let Ok(conn) = app.sqlite.conn() else {
        return Keys::Unreadable;
    };
    let values: Option<Vec<(String, Secret)>> = spec
        .header_names
        .iter()
        .map(|name| {
            let value = secrets::get(&conn, &app.security, &secret_name(&spec.key, name))?;
            Some((name.clone(), value))
        })
        .collect();
    let same = match find(&conn, &spec.key) {
        Ok(row) => row.is_some_and(|r| r.version() == spec.version && r.url == spec.url),
        Err(_) => return Keys::Unreadable,
    };
    match values {
        _ if !same => Keys::Changed,
        Some(values) => Keys::Ready(Credentials::new(values)),
        None => Keys::Unreadable,
    }
}

/// A connector's sign-in, or that the one saved now is another connector.
pub enum SignedIn {
    Changed,
    Is(Stored),
}

/// The sign-in of the connector `spec` describes, as [`credentials`] reads
/// its header values.
pub fn sign_in(app: &AppState, spec: &McpServerSpec) -> SignedIn {
    let Ok(conn) = app.sqlite.conn() else {
        return SignedIn::Is(Stored::Unreadable);
    };
    let stored = record::load(&conn, &app.security, &spec.key, &spec.url);
    match find(&conn, &spec.key) {
        Err(_) => SignedIn::Is(Stored::Unreadable),
        Ok(Some(row)) if row.version() == spec.version && row.url == spec.url => {
            SignedIn::Is(stored)
        }
        Ok(_) => SignedIn::Changed,
    }
}

fn save_record(
    app: &AppState,
    conn: &Connection,
    key: &str,
    record: &Record,
) -> std::result::Result<Record, Failure> {
    record::save(conn, &app.security, key, record)
        .map_err(|_| Refusal::new(500, NOT_SAVED, None).into())
}

/// Put a sign-in the trader just made, begun under `began`, in place of the
/// one the connector has.
pub fn put_sign_in(
    app: &AppState,
    began: Began,
    (key, version): (&str, Version),
    sign_in: &Record,
) -> std::result::Result<(), Refusal> {
    write_given(app, began, "sign in to", |conn| {
        exchange_sign_in(app, conn, (key, version), Some(sign_in)).map(|_| ())
    })
}

/// Forget the sign-in a connector has, and answer it. `kept` is what of it
/// the next one uses again.
pub fn take_sign_in(
    app: &AppState,
    at: (&str, Version),
    kept: Option<&Record>,
) -> std::result::Result<Option<Record>, Refusal> {
    write(app, "sign out of", |conn| {
        exchange_sign_in(app, conn, at, kept)
    })
}

/// The one sign-in for the other. Another sign-in may be another account, so
/// the connector's revision moves: an approval given for the one before is
/// not sent for this one, and an answer still running ends there.
fn exchange_sign_in(
    app: &AppState,
    conn: &Connection,
    (key, version): (&str, Version),
    sign_in: Option<&Record>,
) -> std::result::Result<Option<Record>, Failure> {
    let row = custom(conn, key, "signed in to")?;
    if row.version() != version {
        return Err(Refusal::new(409, CHANGED, None).into());
    }
    let before = record::load(conn, &app.security, key, &row.url).record();
    match sign_in {
        Some(record) if record.url != row.url => {
            return Err(Refusal::new(409, CHANGED, None).into())
        }
        Some(record) => {
            save_record(app, conn, key, record)?;
        }
        None => record::forget(conn, key)?,
    }
    conn.execute(
        "UPDATE ag_mcp_server
            SET tested_rev = CASE WHEN tested_rev = config_rev THEN config_rev + 1 END,
                config_rev = config_rev + 1, updated_at = ?2
          WHERE key = ?1",
        params![key, stamp(app.now())],
    )?;
    Ok(before)
}

/// Save a renewed sign-in over the one it was renewed from; `None`, and
/// nothing written, when that is not the one saved now. The same account
/// goes on, so the connector's revision stays.
pub fn replace_sign_in(
    app: &AppState,
    key: &str,
    was: &Record,
    now: &Record,
) -> std::result::Result<Option<Record>, Refusal> {
    write(app, "renew the sign-in of", |conn| {
        match record::load(conn, &app.security, key, &was.url) {
            Stored::Saved(saved) if saved.is(was) => save_record(app, conn, key, now).map(Some),
            Stored::Unreadable => Err(Refusal::new(500, NOT_SAVED, None).into()),
            _ => Ok(None),
        }
    })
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

/// [`write`] of what was given under one login of the app: a sign-in, or a
/// key the trader entered, tried at its server in between. Nothing is saved
/// once the app signed out, was locked or has another login; none of them can
/// come between the last look and the commit.
fn write_given<T>(
    app: &AppState,
    began: Began,
    action: &str,
    work: impl FnOnce(&Connection) -> std::result::Result<T, Failure>,
) -> std::result::Result<T, Refusal> {
    let gone = || words::conflict(words::SIGNED_OUT_MEANWHILE);
    let given = |conn: &Connection| -> std::result::Result<T, Failure> {
        let done = work(conn)?;
        match began.is_current(app) {
            true => Ok(done),
            false => Err(gone().into()),
        }
    };
    began
        .save(app, || write(app, action, given))
        .unwrap_or_else(|| Err(gone()))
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
    /// Its sign-in, when it has one.
    pub sign_in: Option<Record>,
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
/// header values and its test with it. Its tools are accepted as they are:
/// the trader has just named that server.
pub fn create(
    app: &AppState,
    began: Began,
    draft: &Draft,
    tested: &Tested,
) -> std::result::Result<(), Refusal> {
    write_given(app, began, "add", |conn| {
        room_for(conn, &draft.key)?;
        let names: Vec<&str> = draft
            .headers
            .iter()
            .map(|(name, _)| name.as_str())
            .collect();
        let now = stamp(app.now());
        conn.execute(
            "INSERT INTO ag_mcp_server (key, source, title, url, description, use_for, enabled,
                 header_names, auth_method, default_permission, tool_accepted, config_rev,
                 created_at, updated_at)
             VALUES (?1, 'custom', ?2, ?3, ?4, ?5, 1, ?6, ?7, ?8, ?9, 0, ?10, ?10)",
            params![
                draft.key,
                draft.title,
                draft.url,
                draft.description,
                draft.use_for,
                as_json(&names),
                draft.auth_method.as_str(),
                Permission::default().as_str(),
                as_json(&all_accepted(&tested.tools)),
                now,
            ],
        )?;
        for header in &draft.headers {
            put_header(conn, &app.security, &draft.key, header)?;
        }
        if let Some(record) = &draft.sign_in {
            save_record(app, conn, &draft.key, record)?;
        }
        write_test(app, conn, &draft.key, tested)?;
        Ok(())
    })
}

/// Write a test's outcome to the row as it is now. The tools and the
/// server's own words are kept only from a passing test. It accepts none of
/// them, and takes back what was allowed of a tool it could not save whole.
fn write_test(
    app: &AppState,
    conn: &Connection,
    key: &str,
    tested: &Tested,
) -> rusqlite::Result<()> {
    let Some(row) = find(conn, key)? else {
        return Ok(());
    };
    let tools = with_accepted(&row.tools, &row.permissions, tested.tools.clone());
    let accepted = row.permissions.of_shown(&tools).accepted;
    let message: String = tested
        .message
        .chars()
        .take(MAX_TEST_MESSAGE_CHARS)
        .collect();
    conn.execute(
        "UPDATE ag_mcp_server
            SET tested_rev = config_rev, last_test_ok = ?2, last_tested_at = ?3,
                last_test_message = ?4,
                last_test_tools = CASE WHEN ?2 THEN ?5 ELSE last_test_tools END,
                server_info = CASE WHEN ?2 THEN ?6 ELSE server_info END,
                tool_accepted = CASE WHEN ?2 THEN ?7 ELSE tool_accepted END,
                updated_at = ?3
          WHERE key = ?1",
        params![
            key,
            tested.ok,
            stamp(app.now()),
            message,
            as_json(&tools),
            as_json(&tested.server_info),
            as_json(&accepted),
        ],
    )?;
    Ok(())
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

/// Record a test of the connector `spec` describes; true when it was.
/// Nothing is written when that connector was changed or deleted meanwhile,
/// another one saved under its key included.
pub fn record_test(
    app: &AppState,
    spec: &McpServerSpec,
    tested: &Tested,
) -> std::result::Result<bool, Refusal> {
    write(app, "record the test of", |conn| {
        module_row(app, conn, &spec.key)?;
        let same = find(conn, &spec.key)?.is_some_and(|row| row.version() == spec.version);
        if same {
            write_test(app, conn, &spec.key, tested)?;
        }
        Ok(same)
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

/// Change what the tools of the connector under `key` may do: `decide`
/// answers the new permissions from the connector as it is saved now.
pub fn set_permissions(
    app: &AppState,
    key: &str,
    decide: impl FnOnce(&Connector) -> std::result::Result<Permissions, Refusal>,
) -> std::result::Result<(), Refusal> {
    write(app, "set the permissions of", |conn| {
        module_row(app, conn, key)?;
        let now = find(conn, key)?
            .and_then(Connector::of_row)
            .ok_or_else(|| Refusal::new(404, GONE, None))?;
        write_permissions(app, conn, key, &decide(&now)?)?;
        Ok(())
    })
}

fn write_permissions(
    app: &AppState,
    conn: &Connection,
    key: &str,
    permissions: &Permissions,
) -> rusqlite::Result<usize> {
    conn.execute(
        "UPDATE ag_mcp_server
            SET default_permission = ?2, tool_permissions = ?3, tool_accepted = ?4,
                updated_at = ?5
          WHERE key = ?1",
        params![
            key,
            permissions.default.as_str(),
            as_json(&permissions.own),
            as_json(&permissions.accepted),
            stamp(app.now()),
        ],
    )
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
    /// The connector the edit was checked against.
    pub version: Version,
    pub title: String,
    pub url: String,
    pub description: String,
    pub use_for: String,
    pub headers: Vec<Header>,
    /// A new way to prove who it is, and the sign-in that goes with it; none
    /// keeps the one it has.
    pub auth: Option<(AuthMethod, Option<Record>)>,
    /// The new settings have already passed a test: the test, and whether
    /// the connector is on.
    pub proven: Option<Proven>,
}

pub struct Proven {
    pub tested: Tested,
    pub enabled: bool,
}

/// Refuses an edit that would take a saved value to another server: the
/// trader gave it for the one it was saved with.
fn keep_to_their_server(row: &Row, edit: &Edit) -> std::result::Result<(), Refusal> {
    let kept: Vec<&str> = edit
        .headers
        .iter()
        .filter(|h| matches!(h.value, Given::Kept))
        .map(|h| h.name.as_str())
        .collect();
    if kept.is_empty() || same_server(&row.url, &edit.url) {
        return Ok(());
    }
    let words = format!(
        "The new address is on a different server. Enter the value of {} again for it: OpenAlgo does not send a saved key to another server.",
        kept.join(" and ")
    );
    Err(Refusal::bad_request(words))
}

/// Save an edit. The connector is switched off and has to pass a test
/// again, unless the edit is `proven`; a new address forgets what the old
/// server listed and said and every Allow (`Permissions::elsewhere`), and
/// takes no saved header value to another server.
pub fn update(
    app: &AppState,
    began: Began,
    key: &str,
    edit: &Edit,
) -> std::result::Result<(), Refusal> {
    write_given(app, began, "edit", |conn| {
        let row = custom(conn, key, "edited")?;
        if row.version() != edit.version {
            return Err(Refusal::new(409, CHANGED, None).into());
        }
        keep_to_their_server(&row, edit)?;
        replace_headers(app, conn, &row, &edit.headers)?;
        let names: Vec<&str> = edit.headers.iter().map(|h| h.name.as_str()).collect();
        let moved = edit.url != row.url;
        match &edit.auth {
            Some((_, Some(record))) => {
                save_record(app, conn, key, record)?;
            }
            Some((_, None)) => record::forget(conn, key)?,
            // What was given for one address is not for another.
            None if moved => record::forget(conn, key)?,
            None => {}
        }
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
                edit.auth.as_ref().map(|(method, _)| method.as_str()),
                edit.proven.as_ref().is_some_and(|p| p.enabled),
                row.config_rev + 1,
                moved,
                stamp(app.now()),
            ],
        )?;
        if moved {
            write_permissions(app, conn, key, &row.permissions.elsewhere())?;
        }
        if let Some(proven) = &edit.proven {
            write_test(app, conn, key, &proven.tested)?;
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

/// Delete a connector the trader added and every value saved for it. Answers
/// the sign-in it had.
pub fn delete(app: &AppState, key: &str) -> std::result::Result<Option<Record>, Refusal> {
    write(app, "delete", |conn| {
        let row = custom(conn, key, "deleted")?;
        for name in &row.header_names {
            secrets::delete(conn, &secret_name(&row.key, name))?;
        }
        let left = record::load(conn, &app.security, key, &row.url).record();
        record::forget(conn, key)?;
        conn.execute("DELETE FROM ag_mcp_server WHERE key = ?1", [key])?;
        Ok(left)
    })
}

/// A fresh start or an account reset took every sealed value: a connector
/// that sends one or signs in goes off and has to pass a test again once its values are
/// entered.
pub fn forget_values(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE ag_mcp_server
            SET enabled = 0, config_rev = config_rev + 1, tested_rev = NULL, last_test_ok = NULL,
                last_tested_at = NULL, last_test_message = NULL
          WHERE COALESCE(header_names, '[]') <> '[]' OR auth_method IN ('oauth', 'auto')",
        [],
    )?;
    Ok(())
}
