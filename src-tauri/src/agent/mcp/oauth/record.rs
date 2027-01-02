//! A connector's sign-in as it is kept: one `ag_secret` row,
//! `mcp:<key>:oauth`, sealed with the app's data key and bound to that name.
//! No token or client secret is written anywhere else.
//!
//! - It names the connector address it was made for and is not read for
//!   another, so a token never follows a connector to a new address.
//! - It names itself ([`Record::stamp`]), anew with each sign-in and each
//!   write. What was decided on one is saved only over that one: a renewal
//!   whose answer comes after a sign-out changes nothing.
//! - It goes with its connector, with a change of address, and with a fresh
//!   start or an account reset (`secrets::wipe`).

use super::client::{Client, Proof};
use crate::agent::models::secrets;
use crate::security::{Secret, SecurityManager};
use rusqlite::Connection;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use url::Url;

pub fn secret_name(key: &str) -> String {
    format!("mcp:{}:oauth", key)
}

#[derive(Clone)]
pub struct Tokens {
    pub access: Secret,
    pub refresh: Option<Secret>,
    /// Unix seconds; none when the service did not say.
    pub expires_at: Option<f64>,
    pub scope: Option<String>,
}

/// Why a sign-in stopped working.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    /// The service did not renew it.
    Refused,
    /// There is nothing to renew it with, or that was used already.
    NotRenewable,
    /// The service turned away access it had just given.
    TurnedAway,
}

impl Why {
    const ALL: [Why; 3] = [Why::Refused, Why::NotRenewable, Why::TurnedAway];

    pub fn as_str(self) -> &'static str {
        match self {
            Why::Refused => "renewal_refused",
            Why::NotRenewable => "no_renewal",
            Why::TurnedAway => "token_refused",
        }
    }
}

#[derive(Clone)]
pub struct Record {
    pub(super) stamp: String,
    /// The connector's address, as it is saved.
    pub url: String,
    pub issuer: String,
    pub token: Url,
    pub revocation: Option<Url>,
    pub client: Client,
    /// OpenAlgo's own access, for a client ID and secret, rather than the
    /// trader's sign-in in the browser.
    pub own_access: bool,
    /// None once it ended or was signed out.
    pub tokens: Option<Tokens>,
    /// What a refresh token already sent hashes to.
    pub spent: Option<String>,
    /// When access was last renewed because the connector's server had turned
    /// it away (unix seconds).
    pub forced_at: Option<f64>,
    /// When a sign-in that was held stopped working (unix seconds), and why.
    pub ended: Option<(f64, Why)>,
}

/// What there is to read.
pub enum Stored {
    Nothing,
    Saved(Box<Record>),
    /// The row is there and cannot be opened now.
    Unreadable,
}

impl Stored {
    pub fn record(self) -> Option<Record> {
        match self {
            Stored::Saved(record) => Some(*record),
            _ => None,
        }
    }
}

pub fn digest(token: &Secret) -> String {
    hex::encode(Sha256::digest(token.expose().as_bytes()))
}

fn new_stamp() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}

impl Record {
    /// A sign-in just made for the connector at `url`.
    pub fn new(
        url: &str,
        service: &super::discovery::Service,
        client: Client,
        tokens: Option<Tokens>,
    ) -> Record {
        Record {
            stamp: new_stamp(),
            url: url.into(),
            issuer: service.issuer.clone(),
            token: service.token.clone(),
            revocation: service.revocation.clone(),
            client,
            own_access: false,
            tokens,
            spent: None,
            forced_at: None,
            ended: None,
        }
    }

    /// What of it the next sign-in uses again: the trader's own client, and
    /// nothing of one OpenAlgo registered.
    pub fn without_tokens(&self) -> Option<Record> {
        self.client.own.then(|| Record {
            tokens: None,
            spent: None,
            forced_at: None,
            ended: None,
            ..self.clone()
        })
    }

    /// Whether this is that one, not written again since.
    pub fn is(&self, other: &Record) -> bool {
        self.stamp == other.stamp
    }

    /// It with no tokens, as they stopped working.
    pub fn ended(&self, at: f64, why: Why) -> Record {
        Record {
            tokens: None,
            spent: None,
            ended: Some((at, why)),
            ..self.clone()
        }
    }

    fn to_json(&self) -> Secret {
        let tokens = self.tokens.as_ref().map(|t| {
            json!({
                "access": t.access.expose(),
                "refresh": t.refresh.as_ref().map(Secret::expose),
                "expires_at": t.expires_at,
                "scope": t.scope,
            })
        });
        let saved = json!({
            "stamp": self.stamp,
            "url": self.url,
            "issuer": self.issuer,
            "token": self.token.as_str(),
            "revocation": self.revocation.as_ref().map(Url::as_str),
            "client": {
                "id": self.client.id,
                "secret": self.client.secret.as_ref().map(Secret::expose),
                "proof": self.client.proof.as_str(),
                "own": self.client.own,
            },
            "own_access": self.own_access,
            "tokens": tokens,
            "spent": self.spent,
            "forced_at": self.forced_at,
            "ended_at": self.ended.map(|e| e.0),
            "ended_why": self.ended.map(|e| e.1.as_str()),
        });
        Secret::new(saved.to_string())
    }

    fn parse(saved: &Secret) -> Option<Record> {
        let all: Value = serde_json::from_str(saved.expose()).ok()?;
        let text = |from: &Value, name: &str| from.get(name)?.as_str().map(str::to_string);
        let flag = |from: &Value, name: &str| from.get(name) == Some(&Value::Bool(true));
        let (client, tokens) = (all.get("client")?, all.get("tokens")?);
        let why = text(&all, "ended_why")
            .and_then(|why| Why::ALL.into_iter().find(|w| w.as_str() == why));
        Some(Record {
            stamp: text(&all, "stamp")?,
            url: text(&all, "url")?,
            issuer: text(&all, "issuer")?,
            token: Url::parse(&text(&all, "token")?).ok()?,
            revocation: text(&all, "revocation").and_then(|u| Url::parse(&u).ok()),
            client: Client {
                id: text(client, "id")?,
                secret: text(client, "secret").map(Secret::new),
                proof: Proof::named(&text(client, "proof")?)?,
                own: flag(client, "own"),
            },
            own_access: flag(&all, "own_access"),
            tokens: text(tokens, "access").map(|access| Tokens {
                access: Secret::new(access),
                refresh: text(tokens, "refresh").map(Secret::new),
                expires_at: tokens.get("expires_at").and_then(Value::as_f64),
                scope: text(tokens, "scope"),
            }),
            spent: text(&all, "spent"),
            forced_at: all.get("forced_at").and_then(Value::as_f64),
            ended: all.get("ended_at").and_then(Value::as_f64).zip(why),
        })
    }
}

/// The sign-in kept for the connector `key` at `url`.
pub fn load(conn: &Connection, security: &SecurityManager, key: &str, url: &str) -> Stored {
    let name = secret_name(key);
    let saved = secrets::describe(conn, std::slice::from_ref(&name));
    match saved.map(|found| found.get(&name).is_some_and(|s| s.has_value)) {
        Ok(false) => return Stored::Nothing,
        Ok(true) => {}
        Err(_) => return Stored::Unreadable,
    }
    match secrets::get(conn, security, &name).and_then(|saved| Record::parse(&saved)) {
        Some(record) if record.url == url => Stored::Saved(Box::new(record)),
        Some(_) => Stored::Nothing,
        None => Stored::Unreadable,
    }
}

/// Save a sign-in, under a new stamp. `conn` is the writing transaction in
/// which the one it replaces was compared.
pub fn save(
    conn: &Connection,
    security: &SecurityManager,
    key: &str,
    record: &Record,
) -> Result<Record, &'static str> {
    let record = Record {
        stamp: new_stamp(),
        ..record.clone()
    };
    let saved = record.to_json();
    secrets::set(conn, security, &secret_name(key), saved.expose())?;
    Ok(record)
}

pub fn forget(conn: &Connection, key: &str) -> crate::error::Result<()> {
    secrets::delete(conn, &secret_name(key)).map(|_| ())
}
