//! `device_signing_keys`: the device token signing key, its private half
//! encrypted with the data key (AAD `device_signing_keys/private_key/<kid>`).
//! Nothing stored here is trusted until it opens under the data key.

use crate::db::sqlite::key_vault::Witness;
use crate::error::Result;
use crate::security::crypto::Aad;
use rusqlite::{params, Connection, OptionalExtension};

/// The algorithm every row holds.
pub const ALGORITHM: &str = "EdDSA";

/// One stored key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyRow {
    pub kid: String,
    pub algorithm: String,
    pub ciphertext: String,
    pub nonce: String,
    pub created_at: i64,
}

fn row(r: &rusqlite::Row<'_>) -> rusqlite::Result<KeyRow> {
    Ok(KeyRow {
        kid: r.get(0)?,
        algorithm: r.get(1)?,
        ciphertext: r.get(2)?,
        nonce: r.get(3)?,
        created_at: r.get(4)?,
    })
}

const COLUMNS: &str = "kid, algorithm, private_key_encrypted, private_key_nonce, created_at";

/// The active key, newest first.
pub fn active(conn: &Connection) -> Result<Option<KeyRow>> {
    Ok(conn
        .query_row(
            &format!(
                "SELECT {} FROM device_signing_keys WHERE is_active = 1 ORDER BY id DESC LIMIT 1",
                COLUMNS
            ),
            [],
            row,
        )
        .optional()?)
}

/// The first key row, as the vault's witness (`key_vault::witness`): the
/// one encrypted column of device sign-in.
pub fn witness(conn: &Connection) -> Result<Option<Witness>> {
    let first = conn
        .query_row(
            &format!(
                "SELECT {} FROM device_signing_keys ORDER BY id LIMIT 1",
                COLUMNS
            ),
            [],
            row,
        )
        .optional()?;
    Ok(first.map(|k| Witness {
        aad: aad(&k.kid),
        ciphertext: k.ciphertext,
        nonce: k.nonce,
    }))
}

/// The associated data binding a key's ciphertext to its row.
pub fn aad(kid: &str) -> Aad {
    Aad::new("device_signing_keys", "private_key", kid)
}

/// Add `key` as the active key, when none is active yet (two first uses
/// make one key). True when it was added.
pub fn insert_if_none(conn: &Connection, key: &KeyRow) -> Result<bool> {
    let tx = crate::db::sqlite::write_transaction(conn)?;
    let active: i64 = tx.query_row(
        "SELECT COUNT(*) FROM device_signing_keys WHERE is_active = 1",
        [],
        |r| r.get(0),
    )?;
    if active > 0 {
        return Ok(false);
    }
    insert(&tx, key)?;
    tx.commit()?;
    Ok(true)
}

/// Replace every key with `key` in one transaction: the old keys, and every
/// token they signed, stop verifying at once.
pub fn replace_all(conn: &Connection, key: &KeyRow) -> Result<()> {
    let tx = crate::db::sqlite::write_transaction(conn)?;
    tx.execute("DELETE FROM device_signing_keys", [])?;
    insert(&tx, key)?;
    tx.commit()?;
    Ok(())
}

fn insert(conn: &Connection, key: &KeyRow) -> Result<()> {
    conn.execute(
        "INSERT INTO device_signing_keys
             (kid, algorithm, private_key_encrypted, private_key_nonce, created_at, is_active)
         VALUES (?1, ?2, ?3, ?4, ?5, 1)",
        params![
            key.kid,
            key.algorithm,
            key.ciphertext,
            key.nonce,
            key.created_at
        ],
    )?;
    Ok(())
}
