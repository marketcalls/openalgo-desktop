//! Every credential the desktop holds, read strictly (web
//! `utils/chart_sync/credentials.py`).
//!
//! Chart sync searches what it stores and what it serves for these values: a
//! save removes each one from the setup, the state reply is searched for
//! each one before it leaves, and a module file holding one is never served.
//! That protects anything only if the list is complete, so this reader
//! **fails closed**:
//!
//! - It reads, on every call and with no cache (a regenerated key counts at
//!   once), the ciphertext columns itself and decrypts them strictly. The
//!   stores' own readers answer "none" alike for no row and for a value that
//!   does not open (`agent::models::secrets::get`,
//!   `channels::store::read_webhook_url`), so they are not used.
//! - A database error, or a stored value that does not open, is
//!   [`ChartSyncError::CheckUnavailable`]: chart sync pauses (503) instead
//!   of storing or serving something it could not check. While OpenAlgo is
//!   locked nothing opens, and that is [`ChartSyncError::Locked`], never the
//!   advice to generate a key again (design review m9). No row is no
//!   pattern.
//! - A sealed column holding text that is not sealed at all is a pattern as
//!   stored (web `_decrypt_or_plain`, for values saved before encryption).
//! - Each value is split on `:::` (OpenAlgo's multi-part key convention) and
//!   every part of at least 8 characters is a pattern; a value that is a
//!   JSON object (the ChatGPT plan's sign-in record) gives each string in
//!   it too, those of the objects inside it included, its `email` not; a
//!   header value with its scheme (`Bearer <key>`, an Agent connector's)
//!   gives the key alone too.
//! - Values travel as [`Secret`]; nothing here logs, formats or returns
//!   one, and [`Held`]'s `Debug` prints kinds and counts only.
//!
//! **The desktop's inventory is a superset of the web's**: every secret
//! here sits behind the same password, and would leak the same way into a
//! chart setting or an indicator. The six kinds are the web's, the wire
//! names a manifest skip carries (`credential: <kind>`):
//!
//! | Kind | Desktop source |
//! |---|---|
//! | `api_key` | `api_keys`; the copies in `telegram_users` |
//! | `broker_key` | `broker_credentials`: key, secret, market key and market secret of every broker |
//! | `broker_token` | `auth`: the session and feed tokens of every row |
//! | `telegram` | `bot_config.token` |
//! | `alert_channel` | `alert_channels.webhook_url` (Slack, Discord) |
//! | `server_secret` | `users.totp_secret`; the ngrok authtoken; every Agent secret (provider keys, the ChatGPT sign-in, connectors' headers); Flow webhook tokens and secrets; Chartink and legacy strategy webhook ids |
//!
//! Not searched, each with its reason in `credentials/tests.rs`, which also
//! holds this list against `key_vault::drop_encrypted_values`: the data key
//! and the API-key pepper (raw bytes in memory, never shown to a trader in
//! any text form, unlike the web's `.env` strings), digests (strategy
//! webhook tokens, MCP tokens, pending sign-ins), the WhatsApp session
//! snapshot (binary) and `whatsapp_users.encrypted_api_key` (kept for the
//! web's schema; the desktop never writes it). A new encrypted column is
//! added here in the same change that adds it to `drop_encrypted_values`
//! and `witness`.

use super::{ChartSyncError, MIN_SECRET_LENGTH};
use crate::error::AppError;
use crate::messaging::sealed;
use crate::security::crypto::Aad;
use crate::security::{Secret, SecurityManager};
use crate::state::AppState;
use rusqlite::Connection;

/// The kinds of credential, in the web's order: when one value is held
/// under several, the first names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum Kind {
    ApiKey,
    BrokerKey,
    BrokerToken,
    Telegram,
    AlertChannel,
    ServerSecret,
}

impl Kind {
    pub(crate) const ALL: [Kind; 6] = [
        Kind::ApiKey,
        Kind::BrokerKey,
        Kind::BrokerToken,
        Kind::Telegram,
        Kind::AlertChannel,
        Kind::ServerSecret,
    ];

    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Kind::ApiKey => "api_key",
            Kind::BrokerKey => "broker_key",
            Kind::BrokerToken => "broker_token",
            Kind::Telegram => "telegram",
            Kind::AlertChannel => "alert_channel",
            Kind::ServerSecret => "server_secret",
        }
    }
}

/// OpenAlgo stores several values in one field joined by this.
const SEPARATOR: &str = ":::";

/// The credentials found: each value at least 8 characters, once, under the
/// kind it was found as first.
#[derive(Default)]
pub(crate) struct Held {
    pairs: Vec<(Kind, Secret)>,
}

impl std::fmt::Debug for Held {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let counts: Vec<String> = Kind::ALL
            .iter()
            .map(|k| {
                format!(
                    "{}={}",
                    k.as_str(),
                    self.pairs.iter().filter(|(p, _)| p == k).count()
                )
            })
            .collect();
        write!(f, "Held({})", counts.join(", "))
    }
}

impl Held {
    /// Every value, for the save's scrub and the reply's outgoing check.
    pub(crate) fn values(&self) -> Vec<&str> {
        self.pairs.iter().map(|(_, v)| v.expose()).collect()
    }

    /// Every value with its kind, for the module manifest.
    pub(crate) fn pairs(&self) -> impl Iterator<Item = (Kind, &str)> {
        self.pairs.iter().map(|(k, v)| (*k, v.expose()))
    }

    fn add(&mut self, kind: Kind, value: &str) {
        for part in value.split(SEPARATOR) {
            if part.chars().count() >= MIN_SECRET_LENGTH
                && !self.pairs.iter().any(|(_, v)| v.expose() == part)
            {
                self.pairs.push((kind, Secret::new(part)));
            }
        }
    }

    /// A value, the credential in it when it starts with a scheme, and the
    /// strings in it when it is a JSON object.
    fn add_with_members(&mut self, kind: Kind, value: &str) {
        self.add(kind, value);
        if let Some((_, credential)) = crate::agent::mcp::headers::after_scheme(value) {
            self.add(kind, credential);
        }
        if let Ok(serde_json::Value::Object(members)) = serde_json::from_str(value) {
            self.add_strings(kind, &members);
        }
    }

    /// The strings of an object and of the objects inside it (the ChatGPT
    /// sign-in keeps its tokens in one). A list holds names, not secrets
    /// (that sign-in's scopes), and an email address is what a trader signs
    /// an indicator with: neither is a pattern.
    fn add_strings(&mut self, kind: Kind, members: &serde_json::Map<String, serde_json::Value>) {
        for (name, member) in members {
            match member {
                serde_json::Value::String(text) if name != "email" => self.add(kind, text),
                serde_json::Value::Object(inner) => self.add_strings(kind, inner),
                _ => {}
            }
        }
    }
}

#[cfg(test)]
impl Held {
    /// A set of credentials as the reader would build it, for tests.
    pub(crate) fn of(pairs: &[(Kind, &str)]) -> Self {
        let mut held = Held::default();
        for (kind, value) in pairs {
            held.add(*kind, value);
        }
        held
    }
}

/// Every credential the desktop holds, read now on the blocking pool's
/// thread that calls it.
pub(crate) fn held(ctx: &AppState) -> Result<Held, ChartSyncError> {
    if !ctx.security.is_unlocked() {
        return Err(ChartSyncError::Locked);
    }
    let conn = ctx.sqlite.conn().map_err(unreadable("the database"))?;
    read(&conn, &ctx.security)
}

/// The reader itself, on a connection and keys the caller holds.
pub(crate) fn read(conn: &Connection, security: &SecurityManager) -> Result<Held, ChartSyncError> {
    let mut held = Held::default();
    let mut r = Reader {
        conn,
        security,
        held: &mut held,
    };
    r.api_keys()?;
    r.broker_keys()?;
    r.broker_tokens()?;
    r.sealed(Kind::Telegram, "SELECT '1', token FROM bot_config", |_| {
        Aad::new("bot_config", "token", "1")
    })?;
    r.sealed(
        Kind::AlertChannel,
        "SELECT channel, webhook_url FROM alert_channels",
        crate::messaging::channels::store::webhook_aad,
    )?;
    r.server_secrets()?;
    Ok(held)
}

/// A read that failed, logged at most once an hour with the store's name
/// (never a value), as the 503 that pauses chart sync.
fn unreadable<E>(store: &'static str) -> impl Fn(E) -> ChartSyncError {
    move |_| {
        if PAUSED_LOG.first_in(std::time::Duration::from_secs(3600)) {
            tracing::warn!(
                "{} (the saved values in {} could not be read)",
                super::CHECK_UNAVAILABLE_MESSAGE,
                store
            );
        }
        ChartSyncError::CheckUnavailable
    }
}

static PAUSED_LOG: super::service::LogGate = super::service::LogGate::new();

struct Reader<'a> {
    conn: &'a Connection,
    security: &'a SecurityManager,
    held: &'a mut Held,
}

type Row3 = (String, Option<String>, Option<String>);
/// A Flow workflow's id, webhook token, sealed webhook secret and its nonce.
type FlowRow = (String, Option<String>, Option<String>, Option<String>);

impl Reader<'_> {
    fn rows<T>(
        &self,
        store: &'static str,
        sql: &str,
        map: impl FnMut(&rusqlite::Row) -> rusqlite::Result<T>,
    ) -> Result<Vec<T>, ChartSyncError> {
        let mut stmt = self.conn.prepare(sql).map_err(unreadable(store))?;
        let rows = stmt.query_map([], map).map_err(unreadable(store))?;
        rows.collect::<rusqlite::Result<Vec<T>>>()
            .map_err(unreadable(store))
    }

    fn open(
        &self,
        store: &'static str,
        ct: &str,
        nonce: &str,
        aad: &Aad,
    ) -> Result<Secret, ChartSyncError> {
        match self.security.decrypt(ct, nonce, aad) {
            Ok(v) => Ok(v),
            Err(AppError::Locked) => Err(ChartSyncError::Locked),
            Err(e) => Err(unreadable(store)(e)),
        }
    }

    /// A ciphertext and nonce pair, when both are stored.
    fn pair(
        &mut self,
        store: &'static str,
        kind: Kind,
        ct: Option<String>,
        nonce: Option<String>,
        aad: Aad,
    ) -> Result<(), ChartSyncError> {
        let (Some(ct), Some(nonce)) = (ct.filter(|c| !c.is_empty()), nonce) else {
            return Ok(());
        };
        let value = self.open(store, &ct, &nonce, &aad)?;
        self.held.add(kind, value.expose());
        Ok(())
    }

    /// A `messaging::sealed` column (`v1:<nonce>:<ciphertext>`), or a
    /// pattern as stored when the text is not sealed at all.
    fn sealed_value(
        &mut self,
        store: &'static str,
        kind: Kind,
        stored: &str,
        aad: &Aad,
    ) -> Result<(), ChartSyncError> {
        match sealed::parts(stored) {
            Some((nonce, ct)) => {
                let value = self.open(store, ct, nonce, aad)?;
                self.held.add_with_members(kind, value.expose());
            }
            None => self.held.add(kind, stored),
        }
        Ok(())
    }

    /// Every row of `sql` (`SELECT <row id>, <sealed column>`).
    fn sealed(
        &mut self,
        kind: Kind,
        sql: &'static str,
        aad: impl Fn(&str) -> Aad,
    ) -> Result<(), ChartSyncError> {
        let store = sql.rsplit(' ').next().unwrap_or("a store");
        let rows: Vec<(String, Option<String>)> =
            self.rows(store, sql, |r| Ok((r.get(0)?, r.get(1)?)))?;
        for (id, stored) in rows {
            if let Some(stored) = stored.filter(|s| !s.is_empty()) {
                self.sealed_value(store, kind, &stored, &aad(&id))?;
            }
        }
        Ok(())
    }

    fn api_keys(&mut self) -> Result<(), ChartSyncError> {
        let rows: Vec<Row3> = self.rows(
            "api_keys",
            "SELECT name, encrypted_key, nonce FROM api_keys",
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )?;
        for (name, ct, nonce) in rows {
            let aad = crate::db::sqlite::api_keys::aad(&name);
            self.pair("api_keys", Kind::ApiKey, ct, nonce, aad)?;
        }
        self.sealed(
            Kind::ApiKey,
            "SELECT CAST(telegram_id AS TEXT), encrypted_api_key FROM telegram_users",
            |id| Aad::new("telegram_users", "encrypted_api_key", id),
        )
    }

    fn broker_keys(&mut self) -> Result<(), ChartSyncError> {
        type Row9 = (String, [(Option<String>, Option<String>); 4]);
        let rows: Vec<Row9> = self.rows(
            "broker_credentials",
            "SELECT broker_id, api_key_encrypted, api_key_nonce, api_secret_encrypted,
                    api_secret_nonce, api_key_market_encrypted, api_key_market_nonce,
                    api_secret_market_encrypted, api_secret_market_nonce
             FROM broker_credentials",
            |r| {
                Ok((
                    r.get(0)?,
                    [
                        (r.get(1)?, r.get(2)?),
                        (r.get(3)?, r.get(4)?),
                        (r.get(5)?, r.get(6)?),
                        (r.get(7)?, r.get(8)?),
                    ],
                ))
            },
        )?;
        const COLUMNS: [&str; 4] = [
            "api_key",
            "api_secret",
            "api_key_market",
            "api_secret_market",
        ];
        for (broker, values) in rows {
            for (column, (ct, nonce)) in COLUMNS.iter().zip(values) {
                let aad = Aad::new("broker_credentials", column, &broker);
                self.pair("broker_credentials", Kind::BrokerKey, ct, nonce, aad)?;
            }
        }
        Ok(())
    }

    fn broker_tokens(&mut self) -> Result<(), ChartSyncError> {
        type Row5 = (
            String,
            Option<String>,
            Option<String>,
            Option<String>,
            Option<String>,
        );
        let rows: Vec<Row5> = self.rows(
            "auth",
            "SELECT broker_id, auth_token_encrypted, auth_token_nonce, feed_token_encrypted,
                    feed_token_nonce FROM auth",
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )?;
        for (broker, auth, auth_nonce, feed, feed_nonce) in rows {
            let aad = Aad::new("auth", "auth_token", &broker);
            self.pair("auth", Kind::BrokerToken, auth, auth_nonce, aad)?;
            let aad = Aad::new("auth", "feed_token", &broker);
            self.pair("auth", Kind::BrokerToken, feed, feed_nonce, aad)?;
        }
        Ok(())
    }

    fn server_secrets(&mut self) -> Result<(), ChartSyncError> {
        let totp: Vec<Row3> = self.rows(
            "users",
            "SELECT username, totp_secret_encrypted, totp_nonce FROM users",
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )?;
        for (user, ct, nonce) in totp {
            let aad = Aad::new("users", "totp_secret", &user);
            self.pair("users", Kind::ServerSecret, ct, nonce, aad)?;
        }
        self.sealed(
            Kind::ServerSecret,
            "SELECT CAST(id AS TEXT), ngrok_authtoken FROM settings",
            |_| crate::db::sqlite::tunnel::authtoken_aad(),
        )?;
        self.sealed(
            Kind::ServerSecret,
            "SELECT name, ciphertext FROM ag_secret",
            |name| Aad::new("ag_secret", "ciphertext", name),
        )?;
        let flows: Vec<FlowRow> = self.rows(
            "flow_workflows",
            "SELECT CAST(id AS TEXT), webhook_token, webhook_secret, webhook_secret_nonce
             FROM flow_workflows",
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )?;
        for (id, token, secret, nonce) in flows {
            if let Some(token) = token {
                self.held.add(Kind::ServerSecret, &token);
            }
            let aad = Aad::new("flow_workflows", "webhook_secret", &id);
            self.pair("flow_workflows", Kind::ServerSecret, secret, nonce, aad)?;
        }
        // A Chartink or legacy strategy webhook address is its id: a
        // credential in a URL.
        for (store, sql) in [
            (
                "chartink_strategies",
                "SELECT webhook_id FROM chartink_strategies",
            ),
            ("strategies", "SELECT webhook_id FROM strategies"),
        ] {
            let ids: Vec<String> = self.rows(store, sql, |r| r.get(0))?;
            for id in ids {
                self.held.add(Kind::ServerSecret, &id);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
pub(crate) mod tests;
