//! A connector that came in a file ([`crate::agent::transfer`]).
//!
//! SECURITY: it starts off, with no key and no test, so nothing of it is
//! reached until the trader has looked at its address, given it a key and
//! seen it pass a test. What the file says about it is cut and made plain as
//! what a server says of itself is: its note reaches the prompt once it is on.

use super::adding::{free_key, MAX_DESCRIPTION_CHARS, MAX_TITLE_CHARS, MAX_USE_FOR_CHARS};
use super::server_info::plain;
use super::store::AuthMethod;
use crate::agent::conversations::store::stamp;
use crate::error::Result;
use chrono::{DateTime, Utc};
use rusqlite::{params, Connection};

/// A connector of a file, as it is saved here.
#[derive(Debug, Clone, PartialEq)]
pub struct Imported {
    pub key: String,
    pub title: String,
    pub url: String,
    description: String,
    use_for: String,
    auth_method: AuthMethod,
}

/// What a file says about a connector.
pub struct Told<'a> {
    pub title: &'a str,
    pub description: &'a str,
    pub use_for: &'a str,
    /// It signed in with a header there.
    pub signs_in: bool,
}

impl Imported {
    /// The connector at `url`, a checked address, under a name none of
    /// `taken` has.
    pub fn of(told: &Told<'_>, url: String, taken: &[String]) -> Imported {
        let title = plain(told.title, MAX_TITLE_CHARS);
        let key = free_key(&title, taken);
        Imported {
            title: match title.is_empty() {
                true => key.clone(),
                false => title,
            },
            key,
            url,
            description: plain(told.description, MAX_DESCRIPTION_CHARS),
            use_for: plain(told.use_for, MAX_USE_FOR_CHARS),
            auth_method: match told.signs_in {
                true => AuthMethod::Header,
                false => AuthMethod::None,
            },
        }
    }

    /// Save it, off.
    pub fn insert(&self, conn: &Connection, now: DateTime<Utc>) -> Result<()> {
        conn.execute(
            "INSERT INTO ag_mcp_server (key, source, title, url, description, use_for, enabled,
                 header_names, auth_method, config_rev, created_at, updated_at)
             VALUES (?1, 'custom', ?2, ?3, ?4, ?5, 0, '[]', ?6, 0, ?7, ?7)",
            params![
                self.key,
                self.title,
                self.url,
                self.description,
                self.use_for,
                self.auth_method.as_str(),
                stamp(now),
            ],
        )?;
        Ok(())
    }
}
