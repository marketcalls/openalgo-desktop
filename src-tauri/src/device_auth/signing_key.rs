//! The key device access tokens are signed with (design 5.3, revision).
//!
//! One active Ed25519 key, stored only encrypted with the vault's data key
//! (KEY-01: no file, no plaintext; a copied database is useless). The web
//! trusts a key row only when a key file it cannot plant backs it (I-7);
//! Desktop's equivalent is the data key: a row is trusted only when its
//! ciphertext opens under it with the row's own associated data, and the
//! verifying key is always derived from the decrypted private key, never
//! read from the database. A writer of the database alone cannot plant a
//! key, move one to another `kid`, or bring one from another install.
//!
//! The key is in memory from its first use after a sign-in until the next
//! logout (`DeviceAuth::clear`); while OpenAlgo is locked it cannot be
//! loaded, and the callers answer "not ready" (never a bad signature).

use super::store::signing_keys::{self, aad, KeyRow, ALGORITHM};
use crate::error::{AppError, Result};
use crate::state::AppState;
use base64::Engine;
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use rand::RngCore;
use std::sync::Arc;
use std::time::{Duration, Instant};

const B64: base64::engine::GeneralPurpose = base64::engine::general_purpose::STANDARD;

/// The shortest gap between two reloads caused by a token naming a `kid`
/// that is not the key in memory (web `UNKNOWN_KID_RELOAD_SECONDS`).
const UNKNOWN_KID_RELOAD: Duration = Duration::from_secs(10);

/// The active key, opened.
pub struct ActiveKey {
    pub kid: String,
    signing: SigningKey,
    verifying: VerifyingKey,
}

impl std::fmt::Debug for ActiveKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ActiveKey")
            .field("kid", &self.kid)
            .finish_non_exhaustive()
    }
}

impl ActiveKey {
    fn from_seed(kid: String, seed: &[u8; 32]) -> Self {
        let signing = SigningKey::from_bytes(seed);
        let verifying = signing.verifying_key();
        ActiveKey {
            kid,
            signing,
            verifying,
        }
    }

    /// The signature over `message`.
    pub fn sign(&self, message: &[u8]) -> [u8; 64] {
        self.signing.sign(message).to_bytes()
    }

    /// Whether `signature` is this key's over `message` (strict: no
    /// malleable or small-order forms).
    pub fn verifies(&self, message: &[u8], signature: &[u8; 64]) -> bool {
        self.verifying
            .verify_strict(message, &Signature::from_bytes(signature))
            .is_ok()
    }
}

/// A new key and the row that stores it, encrypted.
fn generate(ctx: &AppState) -> Result<(ActiveKey, KeyRow)> {
    let mut seed = [0u8; 32];
    rand::rngs::OsRng.fill_bytes(&mut seed);
    let kid = super::codes::new_jti();
    let encoded = crate::security::Secret::from(B64.encode(seed));
    let (ciphertext, nonce) = ctx.security.encrypt(encoded.expose(), &aad(&kid))?;
    let key = ActiveKey::from_seed(kid.clone(), &seed);
    zeroize::Zeroize::zeroize(&mut seed);
    let row = KeyRow {
        kid,
        algorithm: ALGORITHM.into(),
        ciphertext,
        nonce,
        created_at: ctx.now().timestamp(),
    };
    Ok((key, row))
}

/// What a stored row opens to.
enum Opened {
    /// Boxed: the opened key is large beside the empty refusal.
    Key(Box<ActiveKey>),
    /// The row does not open under the data key (planted, moved, another
    /// install's): not trusted.
    NotTrusted,
}

fn open(ctx: &AppState, row: &KeyRow) -> Result<Opened> {
    if row.algorithm != ALGORITHM {
        return Ok(Opened::NotTrusted);
    }
    let plain = match ctx
        .security
        .decrypt(&row.ciphertext, &row.nonce, &aad(&row.kid))
    {
        Ok(p) => p,
        Err(AppError::Locked) => return Err(AppError::Locked),
        Err(_) => return Ok(Opened::NotTrusted),
    };
    let Ok(bytes) = B64.decode(plain.expose()) else {
        return Ok(Opened::NotTrusted);
    };
    let Ok(mut seed) = <[u8; 32]>::try_from(bytes.as_slice()) else {
        return Ok(Opened::NotTrusted);
    };
    let key = ActiveKey::from_seed(row.kid.clone(), &seed);
    zeroize::Zeroize::zeroize(&mut seed);
    Ok(Opened::Key(Box::new(key)))
}

fn note_not_trusted(kid: &str) {
    // INFO, never WARN: no key detail reaches Diagnostics.
    tracing::info!(
        "Device sign-in: the stored signing key {} does not open with this install's keys; \
         it is not trusted",
        kid
    );
}

/// Keep `key` in memory, only while OpenAlgo is unlocked: checked under
/// the slot's lock, which `DeviceAuth::clear` takes after a logout locks,
/// so a key opened just before the lock never outlives it.
fn cache(ctx: &AppState, key: ActiveKey) -> Arc<ActiveKey> {
    let key = Arc::new(key);
    let mut slot = ctx.device_auth.signing.write();
    if ctx.security.is_unlocked() {
        *slot = Some(key.clone());
    }
    key
}

/// The active key, for signing: the one in memory; else the stored one,
/// opened; else a new one, generated and stored. A stored active row that
/// does not open is replaced in one transaction (design revision m12).
/// Generation runs under a mutex, so two first uses make one key.
/// `Err(Locked)` while OpenAlgo is locked.
pub fn ensure_active(ctx: &AppState) -> Result<Arc<ActiveKey>> {
    if !ctx.security.is_unlocked() {
        return Err(AppError::Locked);
    }
    if let Some(k) = ctx.device_auth.signing.read().clone() {
        return Ok(k);
    }
    let _one = ctx.device_auth.key_gen.lock();
    if let Some(k) = ctx.device_auth.signing.read().clone() {
        return Ok(k);
    }
    let conn = ctx.sqlite.conn()?;
    let stored = signing_keys::active(&conn)?;
    if let Some(row) = &stored {
        match open(ctx, row)? {
            Opened::Key(k) => return Ok(cache(ctx, *k)),
            Opened::NotTrusted => note_not_trusted(&row.kid),
        }
    }
    let (key, row) = generate(ctx)?;
    if stored.is_some() {
        signing_keys::replace_all(&conn, &row)?;
        drop(conn);
        let key = cache(ctx, key);
        ctx.device_auth.announce();
        return Ok(key);
    }
    if !signing_keys::insert_if_none(&conn, &row)? {
        // A key was stored meanwhile: sign only with a stored one, or the
        // tokens stop verifying once the slot is cleared.
        drop(conn);
        return match load_stored(ctx) {
            Ok(Some(k)) => Ok(k),
            Ok(None) => Err(AppError::Internal(
                "the stored signing key could not be opened".into(),
            )),
            Err(KeyRefusal::Locked) => Err(AppError::Locked),
            Err(_) => Err(AppError::Internal(
                "the stored signing key could not be read".into(),
            )),
        };
    }
    drop(conn);
    Ok(cache(ctx, key))
}

/// Why a key for a token's `kid` could not be had.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyRefusal {
    /// No trusted key has this `kid`.
    Unknown,
    /// OpenAlgo is locked: nothing can be checked.
    Locked,
    /// The key could not be read (the database).
    Unavailable,
}

/// The trusted key named `kid`, for verifying. Never generates one. A
/// `kid` other than the key in memory reloads the stored key at most once
/// every 10 seconds.
pub fn trusted(ctx: &AppState, kid: &str) -> std::result::Result<Arc<ActiveKey>, KeyRefusal> {
    if !ctx.security.is_unlocked() {
        return Err(KeyRefusal::Locked);
    }
    let cached = ctx.device_auth.signing.read().clone();
    if let Some(k) = &cached {
        if k.kid == kid {
            return Ok(k.clone());
        }
        let mut last = ctx.device_auth.last_unknown_kid_reload.lock();
        if last.is_some_and(|t| t.elapsed() < UNKNOWN_KID_RELOAD) {
            return Err(KeyRefusal::Unknown);
        }
        *last = Some(Instant::now());
    }
    // A reload runs under the lock `replace_now` holds: one that read the
    // old row just before a replacement committed would otherwise put the
    // old key back in memory after it, and the tokens it signed would keep
    // verifying although "Also replace the signing key" ended them.
    let _one = ctx.device_auth.key_gen.lock();
    if let Some(k) = ctx.device_auth.signing.read().clone() {
        if k.kid == kid {
            return Ok(k);
        }
    }
    let loaded = load_stored(ctx)?;
    match loaded {
        Some(k) if k.kid == kid => Ok(k),
        _ => Err(KeyRefusal::Unknown),
    }
}

/// The stored active key, opened and kept in memory; `None` when there is
/// none or it is not trusted.
fn load_stored(ctx: &AppState) -> std::result::Result<Option<Arc<ActiveKey>>, KeyRefusal> {
    let row = ctx
        .sqlite
        .conn()
        .and_then(|c| signing_keys::active(&c))
        .map_err(|e| {
            tracing::error!("Device sign-in: the signing key could not be read: {}", e);
            KeyRefusal::Unavailable
        })?;
    let Some(row) = row else {
        return Ok(None);
    };
    match open(ctx, &row) {
        Ok(Opened::Key(k)) => Ok(Some(cache(ctx, *k))),
        Ok(Opened::NotTrusted) => {
            note_not_trusted(&row.kid);
            Ok(None)
        }
        Err(AppError::Locked) => Err(KeyRefusal::Locked),
        Err(e) => {
            tracing::error!("Device sign-in: the signing key could not be opened: {}", e);
            Err(KeyRefusal::Unavailable)
        }
    }
}

/// "Also replace the signing key" (web `replace_signing_key_now`, M-9): a
/// new key replaces every stored one in one transaction, so every access
/// token signed before stops verifying at once; refresh tokens are not
/// affected by the key itself. Returns the new `kid`.
pub fn replace_now(ctx: &AppState) -> Result<String> {
    let _one = ctx.device_auth.key_gen.lock();
    let (key, row) = generate(ctx)?;
    {
        let conn = ctx.sqlite.conn()?;
        signing_keys::replace_all(&conn, &row)?;
    }
    let kid = key.kid.clone();
    cache(ctx, key);
    ctx.device_auth.announce();
    tracing::warn!("[device sign-in] signing key replaced now; new kid={}", kid);
    Ok(kid)
}

#[cfg(test)]
mod tests;
