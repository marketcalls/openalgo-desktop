//! The sign-in proofs a restart keeps (`server::sign_in_proofs::saved`): a
//! digest per proven address and known browser, until when it holds, and
//! the login it was made under. Nothing here admits anyone: a proof only
//! spares its holder the account's shared sign-in budget.

use crate::error::Result;
use rusqlite::{params, Connection};

/// What a proof is of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Address,
    Browser,
}

impl Kind {
    fn as_str(self) -> &'static str {
        match self {
            Kind::Address => "address",
            Kind::Browser => "browser",
        }
    }
}

/// One proof as it is kept.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub kind: Kind,
    /// Hex SHA-256 of the address or of the browser's cookie.
    pub digest: String,
    /// Until when it holds, in unix seconds.
    pub until: i64,
}

/// Migration `107_sign_in_proofs`.
pub fn migrate(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS sign_in_proofs (
            kind TEXT NOT NULL CHECK (kind IN ('address', 'browser')),
            digest TEXT NOT NULL,
            login TEXT NOT NULL,
            valid_until INTEGER NOT NULL,
            PRIMARY KEY (kind, digest)
        );",
    )?;
    Ok(())
}

/// The login a proof is made under: a digest of the stored password hash,
/// which every change of the login replaces. `None` without an account.
fn login(conn: &Connection) -> Result<Option<String>> {
    use sha2::Digest;
    Ok(super::user::find_first(conn)?
        .map(|u| hex::encode(sha2::Sha256::digest(u.password_hash.as_bytes()))))
}

/// Keep `rows`, made under the login there is now, in place of every
/// earlier one.
pub fn replace(conn: &Connection, rows: &[Row]) -> Result<()> {
    let tx = super::write_transaction(conn)?;
    tx.execute("DELETE FROM sign_in_proofs", [])?;
    if let Some(login) = login(&tx)? {
        let mut insert = tx.prepare(
            "INSERT INTO sign_in_proofs (kind, digest, login, valid_until) VALUES (?1, ?2, ?3, ?4)",
        )?;
        for r in rows {
            insert.execute(params![r.kind.as_str(), r.digest, login, r.until])?;
        }
    }
    tx.commit()?;
    Ok(())
}

/// The proofs of the login there is now that still hold at `now` (unix
/// seconds), the oldest first; every other one is deleted.
pub fn load(conn: &Connection, now: i64) -> Result<Vec<Row>> {
    let tx = super::write_transaction(conn)?;
    let login = login(&tx)?.unwrap_or_default();
    tx.execute(
        "DELETE FROM sign_in_proofs WHERE login <> ?1 OR valid_until <= ?2",
        params![login, now],
    )?;
    let rows = {
        let mut st = tx
            .prepare("SELECT kind, digest, valid_until FROM sign_in_proofs ORDER BY valid_until")?;
        let rows = st
            .query_map([], |r| {
                let kind: String = r.get(0)?;
                Ok(Row {
                    kind: if kind == Kind::Address.as_str() {
                        Kind::Address
                    } else {
                        Kind::Browser
                    },
                    digest: r.get(1)?,
                    until: r.get(2)?,
                })
            })?
            .collect::<std::result::Result<_, _>>()?;
        rows
    };
    tx.commit()?;
    Ok(rows)
}

/// Forget every proof, with the account they were made for.
pub fn delete_all(conn: &Connection) -> Result<()> {
    conn.execute("DELETE FROM sign_in_proofs", [])?;
    Ok(())
}
