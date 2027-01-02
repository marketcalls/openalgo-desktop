//! The plan's sign-in as it is kept: one `ag_secret` row,
//! `oauth:chatgpt_plan` (the web's `SECRET_NAME`), sealed with the app's
//! data key and bound to that name. No token is written anywhere else.
//!
//! The row holds the client id OpenAI issued to this install, the verified
//! account and, while signed in, the tokens. A sign-out drops the tokens and
//! keeps the rest, so the next sign-in reuses the registration and has to be
//! the same account.

use super::oauth::{FIRST_CLIENT_ID, MAX_TEXT, PLAN_SCOPE};
use super::words::{self, Refused};
use crate::agent::models::secrets;
use crate::agent::settings::store as settings;
use crate::error::Result;
use crate::security::{Secret, SecurityManager};
use crate::state::AppState;
use rusqlite::Connection;
use serde_json::{json, Map, Value};

pub const SECRET_NAME: &str = "oauth:chatgpt_plan";
/// The row of the sign-in the app used up to 1.0.16, made with another
/// program's client id. It cannot be carried over.
const OLD_SECRET_NAME: &str = "oauth:chatgpt";
/// This install's `ext_agent_host_id`, made once.
const HOST_ID: &str = "chatgpt_host_id";
/// `true` from the update that removed the old sign-in to the next one.
const RECONNECT_REQUIRED: &str = "chatgpt_reconnect_required";

/// The tokens of a sign-in.
#[derive(Clone)]
pub struct Tokens {
    pub access: Secret,
    /// Empty when OpenAI sent none, which it may for a sign-in without plan
    /// usage.
    pub refresh: Secret,
    pub id: Secret,
    pub scopes: Vec<String>,
    /// Unix seconds the access token stops being accepted.
    pub expires_at: f64,
    /// Unix seconds before which OpenAI refuses a renewal.
    pub earliest_refresh_at: Option<f64>,
}

impl Tokens {
    pub fn plan_allowed(&self) -> bool {
        self.scopes.iter().any(|s| s == PLAN_SCOPE)
    }

    /// The token part of a token endpoint's answer. A renewal may leave out
    /// what has not changed (`previous`); a first exchange may leave out the
    /// scopes when the callback named them (`callback_scopes`).
    pub fn from_reply(
        body: &Map<String, Value>,
        previous: Option<&Tokens>,
        callback_scopes: Option<&str>,
        now: f64,
    ) -> Option<Tokens> {
        let text = |name: &str| present(body.get(name)?.as_str()?);
        let absent_or_text =
            |name: &str| body.get(name).is_none_or(|v| v.is_null() || v.is_string());
        if !text("token_type")?.eq_ignore_ascii_case("bearer")
            || !absent_or_text("scope")
            || !absent_or_text("id_token")
        {
            return None;
        }
        let lifetime = body.get("expires_in")?.as_f64()?;
        if !(lifetime > 0.0 && lifetime <= 86_400.0) {
            return None;
        }
        let scopes = split_scopes(body.get("scope").and_then(Value::as_str))
            .or_else(|| split_scopes(callback_scopes))
            .or_else(|| previous.map(|p| p.scopes.clone()))?;
        let id = text("id_token")
            .map(Secret::new)
            .or_else(|| previous.map(|p| p.id.clone()))?;
        let tokens = Tokens {
            access: Secret::new(text("access_token")?),
            refresh: Secret::new(text("refresh_token").unwrap_or_default()),
            id,
            scopes,
            expires_at: now + lifetime,
            earliest_refresh_at: body.get("earliest_refresh_at").and_then(Value::as_f64),
        };
        tokens.complete().then_some(tokens)
    }

    /// A plan's sign-in is of no use without the token that renews it.
    fn complete(&self) -> bool {
        !self.plan_allowed() || !self.refresh.is_empty()
    }

    fn to_json(&self) -> Value {
        let mut m = json!({
            "access": self.access.expose(),
            "expires_at": self.expires_at,
            "id": self.id.expose(),
            "refresh": self.refresh.expose(),
            "scopes": self.scopes,
        });
        if let Some(at) = self.earliest_refresh_at {
            m["earliest_refresh_at"] = json!(at);
        }
        m
    }

    fn from_json(v: &Value) -> Option<Tokens> {
        let text = |name: &str| present(v.get(name)?.as_str()?).map(Secret::new);
        let tokens = Tokens {
            access: text("access")?,
            refresh: Secret::new(v.get("refresh")?.as_str()?),
            id: text("id")?,
            scopes: scope_list(v.get("scopes")?)?,
            expires_at: v.get("expires_at")?.as_f64()?,
            earliest_refresh_at: v.get("earliest_refresh_at").and_then(Value::as_f64),
        };
        tokens.complete().then_some(tokens)
    }
}

fn present(s: &str) -> Option<String> {
    (!s.is_empty() && s.len() <= MAX_TEXT).then(|| s.to_string())
}

/// Scopes as OpenAI writes them, one space-separated text.
pub fn split_scopes(text: Option<&str>) -> Option<Vec<String>> {
    let scopes: Vec<String> = text?.split_whitespace().map(str::to_string).collect();
    (!scopes.is_empty()).then_some(scopes)
}

/// Scopes as a list of texts.
pub fn scope_list(v: &Value) -> Option<Vec<String>> {
    v.as_array()?
        .iter()
        .map(|s| s.as_str().filter(|s| !s.is_empty() && s.len() <= 256))
        .map(|s| s.map(str::to_string))
        .collect()
}

/// A client id OpenAI issued: never the one a first sign-in starts with.
pub fn issued_client_id(id: &str) -> bool {
    id != FIRST_CLIENT_ID
        && (1..=256).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_.~:-".contains(&b))
}

/// The saved sign-in. No `Debug`: it holds the account and the tokens.
#[derive(Clone)]
pub struct Record {
    pub client_id: String,
    /// The verified ID token's `sub`.
    pub subject: String,
    pub email: Option<String>,
    pub host_id: String,
    /// Brought from another computer with the sign-in tool.
    pub transferred: bool,
    /// None after a sign-out, or once OpenAI ended the sign-in.
    pub tokens: Option<Tokens>,
}

impl Record {
    /// Which registration and account this is.
    pub fn owner(&self) -> (String, String) {
        (self.client_id.clone(), self.subject.clone())
    }

    fn to_json(&self) -> Secret {
        let mut m = json!({
            "client_id": self.client_id,
            "host_id": self.host_id,
            "subject": self.subject,
        });
        if let Some(email) = &self.email {
            m["email"] = json!(email);
        }
        if self.transferred {
            m["transferred"] = json!(true);
        }
        if let Some(tokens) = &self.tokens {
            m["tokens"] = tokens.to_json();
        }
        Secret::new(m.to_string())
    }

    fn parse(text: &Secret) -> Option<Record> {
        let v: Value = serde_json::from_str(text.expose()).ok()?;
        let field = |name: &str| present(v.get(name)?.as_str()?);
        let tokens = match v.get("tokens") {
            None | Some(Value::Null) => None,
            Some(t) => Some(Tokens::from_json(t)?),
        };
        Some(Record {
            client_id: field("client_id").filter(|id| issued_client_id(id))?,
            subject: field("subject")?,
            email: field("email"),
            host_id: field("host_id")?,
            transferred: v.get("transferred").and_then(Value::as_bool) == Some(true),
            tokens,
        })
    }
}

/// What the row holds.
#[derive(Clone)]
pub enum Stored {
    Nothing,
    /// A row that does not open or is not a sign-in.
    Unreadable,
    Saved(Box<Record>),
}

impl Stored {
    pub fn record(self) -> Option<Record> {
        match self {
            Stored::Saved(r) => Some(*r),
            _ => None,
        }
    }

    /// The tokens a plan request may use, or why there are none.
    pub fn plan_tokens(&self) -> std::result::Result<(&Record, &Tokens), Refused> {
        let record: &Record = match self {
            Stored::Nothing => return Err(words::SIGN_IN),
            Stored::Unreadable => return Err(words::UNREADABLE),
            Stored::Saved(r) => r,
        };
        match &record.tokens {
            None => Err(words::SIGN_IN),
            Some(t) if !t.plan_allowed() => Err(words::CONSENT),
            Some(t) => Ok((record, t)),
        }
    }
}

/// The saved sign-in. An error is a database that did not answer, which is
/// not the same as "nothing saved".
pub fn load(conn: &Connection, security: &SecurityManager) -> Result<Stored> {
    let name = [SECRET_NAME.to_string()];
    let exists = secrets::describe(conn, &name)?
        .get(SECRET_NAME)
        .is_some_and(|s| s.has_value);
    if !exists {
        return Ok(Stored::Nothing);
    }
    let read = secrets::get(conn, security, SECRET_NAME).and_then(|text| Record::parse(&text));
    Ok(match read {
        Some(record) => Stored::Saved(Box::new(record)),
        None => {
            tracing::error!("The saved ChatGPT sign-in could not be read");
            Stored::Unreadable
        }
    })
}

pub fn save(app: &AppState, record: &Record) -> bool {
    let saved = app.sqlite.conn().is_ok_and(|conn| {
        secrets::set(&conn, &app.security, SECRET_NAME, record.to_json().expose()).is_ok()
    });
    if !saved {
        tracing::error!("The ChatGPT sign-in could not be saved");
    }
    saved
}

/// Remove the row; true when none is left.
pub fn delete(app: &AppState) -> bool {
    let gone = app
        .sqlite
        .conn()
        .and_then(|conn| secrets::delete(&conn, SECRET_NAME));
    if gone.is_err() {
        tracing::error!("The saved ChatGPT sign-in could not be removed");
    }
    gone.is_ok()
}

fn is_host_id(text: &str) -> bool {
    text.strip_prefix("urn:uuid:")
        .is_some_and(|id| uuid::Uuid::parse_str(id).is_ok_and(|u| u.to_string() == id))
}

/// This install's host id, made on first use and then kept.
pub fn host_id(conn: &Connection) -> Result<String> {
    if let Some(id) = settings::read_all(conn)?.remove(HOST_ID) {
        if is_host_id(&id) {
            return Ok(id);
        }
    }
    let id = format!("urn:uuid:{}", uuid::Uuid::new_v4());
    settings::write_all(conn, &[(HOST_ID, id.clone())])?;
    Ok(id)
}

/// Whether the update removed an old sign-in and no new one was made since.
pub fn reconnect_required(conn: &Connection) -> Result<bool> {
    let flag = settings::read_all(conn)?.remove(RECONNECT_REQUIRED);
    Ok(flag.as_deref() == Some("true"))
}

/// A new sign-in was made: the notice about the old one has done its work.
pub fn reconnected(conn: &Connection) -> Result<()> {
    if reconnect_required(conn)? {
        settings::write_all(conn, &[(RECONNECT_REQUIRED, "false".to_string())])?;
    }
    Ok(())
}

/// Migration `122_chatgpt_plan_sign_in`: the sign-in made with another
/// program's client id goes, and a trader who had one is asked to sign in
/// once more. Their `chatgpt/` models stay. (It runs inside the migration's
/// own transaction, which `settings::write_all` cannot.)
pub fn migrate(conn: &Connection) -> Result<()> {
    if secrets::delete(conn, OLD_SECRET_NAME)? {
        conn.execute(
            "INSERT INTO ag_setting (key, value) VALUES (?1, 'true')
             ON CONFLICT(key) DO UPDATE SET value = 'true'",
            [RECONNECT_REQUIRED],
        )?;
    }
    Ok(())
}

/// The fields an answer about the sign-in shows. Never a token.
pub fn describe(stored: &Stored, now: f64) -> Map<String, Value> {
    let record = match stored {
        Stored::Saved(r) => Some(&**r),
        _ => None,
    };
    let tokens = record.and_then(|r| r.tokens.as_ref());
    let ready = stored.plan_tokens();
    let expires_at = tokens.map(|t| t.expires_at);
    let fields = json!({
        "provider": super::models::PROVIDER,
        "authorised": ready.is_ok(),
        "signed_in": tokens.is_some(),
        "account_saved": record.is_some(),
        "plan_usage_allowed": tokens.is_some_and(Tokens::plan_allowed),
        "email": record.and_then(|r| r.email.as_deref()),
        "fingerprint": record.map(|r| secrets::fingerprint(&r.client_id)),
        "transferred": record.is_some_and(|r| r.transferred),
        "access_token_expires_at": expires_at,
        "access_token_expired": expires_at.is_some_and(|at| at <= now),
        "message": ready.err().map_or("", |r| r.message),
    });
    match fields {
        Value::Object(m) => m,
        _ => Map::new(),
    }
}

/// What the saved sign-in means for the next one.
pub struct Returning {
    pub owner: Option<(String, String)>,
    pub email: Option<String>,
    pub ask_consent: bool,
}

impl Returning {
    pub fn of(stored: Stored) -> Returning {
        let record = stored.record();
        Returning {
            owner: record.as_ref().map(Record::owner),
            ask_consent: record
                .as_ref()
                .and_then(|r| r.tokens.as_ref())
                .is_some_and(|t| !t.plan_allowed()),
            email: record.and_then(|r| r.email),
        }
    }
}
