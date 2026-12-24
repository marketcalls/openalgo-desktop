//! Key material, encryption and hashing.
//!
//! # Where keys live (KEY-01, maintainer decision 2026-10-13)
//!
//! A random 256-bit data key (AES-256-GCM, encrypts every stored secret)
//! and a random 256-bit pepper (Argon2 pepper and HMAC key for the API-key
//! index) are made when the account is created. Both are wrapped with a key
//! derived from the trader's OpenAlgo password (Argon2id) and kept in the
//! one-row `key_vault` table of `openalgo.db` (`db::sqlite::key_vault`),
//! beside the password hash. No operating-system keychain is used on any
//! platform. A copied database is useless without the password.
//!
//! The keys are in memory only between a sign-in that issued a signed-in
//! session and the logout (or the app quitting): `install` and `lock`.
//! While locked nothing can be decrypted and no API key can be checked; the
//! surfaces that need one say "Sign in to OpenAlgo" (`docs/port/no-keychain.md`).
//!
//! # What lives where
//!
//! - this file: the keys, the manager that holds them, locking and
//!   unlocking, encryption and hashing with them;
//! - `sign_in`: what a sign-in's password opens, and what its caller may
//!   learn when it opens nothing;
//! - `migration`: moving an earlier build's keys (keychain, `vault.json`,
//!   `secrets.dat`) into the vault, once;
//! - `key_changes`: account setup, a password change, a fresh start and an
//!   account reset;
//! - `window`: the proof that a sign-in comes from the app window;
//! - `account_rules`: where the account is created and whether two-factor
//!   sign-in is required (the desktop's rules, or the server's);
//! - `crypto`, `hashing`, `secret`, `keystore`, `legacy`, `totp`, `fsperm`:
//!   the primitives.

pub mod account_rules;
pub mod crypto;
pub mod fsperm;
pub mod hashing;
mod key_changes;
pub mod keystore;
pub mod legacy;
mod migration;
pub mod secret;
mod sign_in;
pub mod totp;
pub mod window;

use crate::db::sqlite::key_vault::{self, KeychainCleanup, Source, VaultRow};
use crate::db::sqlite::{user, SqliteDb};
use crate::error::{AppError, Result};
use base64::Engine;
use crypto::{Aad, DataCipher};
use keystore::{KeyStore, DATA_KEY, PEPPER};
use parking_lot::{Mutex, RwLock};
use rand::RngCore;
use rusqlite::Connection;
use serde::Deserialize;
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub(crate) use key_changes::with_full_sync;
#[cfg(test)]
pub use migration::MoveStep;
pub use secret::{Secret, SecretBytes};
pub use sign_in::{Opened, SignInFrom, SIGN_IN_ARGON2_RUNS};

const B64: base64::engine::GeneralPurpose = base64::engine::general_purpose::STANDARD;
/// An earlier build's password-mode vault, moved into openalgo.db once.
pub const VAULT_FILE: &str = "vault.json";
/// An earlier build's vault for a new password, left by a password change
/// that stopped half way; moved like `VAULT_FILE` when its password is the
/// one the stored hash names.
pub const VAULT_NEXT_FILE: &str = "vault.next.json";

struct Keys {
    cipher: DataCipher,
    pepper: SecretBytes,
    raw_key: SecretBytes,
}

impl Keys {
    fn new(key: SecretBytes, pepper: SecretBytes) -> Result<Self> {
        if pepper.expose().len() != hashing::PEPPER_SIZE {
            return Err(AppError::Encryption("the pepper has the wrong size".into()));
        }
        Ok(Self {
            cipher: DataCipher::new(key.expose())?,
            pepper,
            raw_key: key,
        })
    }

    fn random() -> Result<Self> {
        let mut pepper = vec![0u8; hashing::PEPPER_SIZE];
        rand::rngs::OsRng.fill_bytes(&mut pepper);
        Self::new(crypto::generate_key(), SecretBytes::new(pepper))
    }

    fn wrap(&self, password: &str) -> Result<key_vault::Wrapped> {
        key_vault::wrap(self.raw_key.expose(), self.pepper.expose(), password)
    }

    fn same_as(&self, other: &Keys) -> bool {
        self.raw_key == other.raw_key && self.pepper == other.pepper
    }

    /// Whether `witness` decrypts with this data key (with associated data,
    /// or as a pre-AAD ciphertext of the oldest builds).
    fn opens(&self, w: &key_vault::Witness) -> bool {
        self.cipher.decrypt(&w.ciphertext, &w.nonce, &w.aad).is_ok()
            || self.cipher.decrypt_legacy(&w.ciphertext, &w.nonce).is_ok()
    }
}

/// Keys a sign-in opened, waiting for the session they belong to: a
/// sign-in that still needs its authenticator code holds them in its
/// pending browser session and uses them only to check the code. Dropped
/// (and zeroed with the last copy) when that session ends.
#[derive(Clone)]
pub struct Unlocked(Arc<Keys>);

impl std::fmt::Debug for Unlocked {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Unlocked([REDACTED])")
    }
}

impl PartialEq for Unlocked {
    fn eq(&self, other: &Self) -> bool {
        self.0.same_as(&other.0)
    }
}

impl Eq for Unlocked {}

impl Unlocked {
    /// New random keys (a new account, a fresh start).
    pub fn random() -> Result<Self> {
        Ok(Self(Arc::new(Keys::random()?)))
    }

    /// A manager holding these keys and nothing else, for reading and
    /// writing with them before they are installed (the pending sign-in's
    /// authenticator check, the rows of a new account).
    pub fn manager(&self) -> SecurityManager {
        SecurityManager::detached(self.0.clone())
    }
}

/// Where this install's keys are, read from the data folder and the
/// database. Never from the keychain.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeySource {
    /// No account yet: account setup makes the keys and the vault.
    NoAccount,
    /// The vault row in openalgo.db.
    Vault,
    /// An earlier build's `vault.json` (moved at the next sign-in).
    VaultFile,
    /// The retired `secrets.dat` (moved at the next sign-in).
    LegacyFile,
    /// An earlier build's OS keychain (read once at the next sign-in).
    Keychain,
}

pub struct SecurityManager {
    keys: RwLock<Option<Arc<Keys>>>,
    /// The OS keychain of earlier builds: read once by the move of an
    /// install that kept its keys there, and its entries deleted after.
    /// Never written.
    store: Arc<dyn KeyStore>,
    data_dir: PathBuf,
    /// Serialises every change of the keys or the password hash: sign-in
    /// (which may move keys), installing and locking them, a password
    /// change, a fresh start, an account reset.
    vault_lock: Mutex<()>,
    /// The credentials generation: bumped, under `vault_lock`, whenever the
    /// stored password hash or the keys change or the keys are locked
    /// (password change, fresh start, account reset, logout). A sign-in
    /// reads it before it reads the account and issues its session only if
    /// it is unchanged (`issue_if_current`).
    credentials_epoch: std::sync::atomic::AtomicU64,
    /// The account generation: bumped with the credentials generation
    /// whenever the password hash or the keys are replaced or deleted
    /// (account setup, password change, fresh start, account reset), never
    /// at a logout. A proven sign-in source belongs to the generation it
    /// signed in under (`ratelimit::LoginBackoff`), so every way of
    /// replacing the login forgets them. Counted from zero at each start:
    /// on disk a proof is tied to the stored password hash itself
    /// (`server::sign_in_proofs::saved`), which each of these replaces.
    account_generation: std::sync::atomic::AtomicU64,
    /// What shows a sign-in comes from the app window (`window`).
    window: window::WindowProof,
    #[cfg(test)]
    fault: Mutex<Option<MoveStep>>,
    #[cfg(test)]
    fail_rewrap: std::sync::atomic::AtomicBool,
}

impl std::fmt::Debug for SecurityManager {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SecurityManager")
            .field("unlocked", &self.is_unlocked())
            .finish()
    }
}

impl SecurityManager {
    /// The manager for `data_dir`, locked. Makes no keychain call and reads
    /// nothing secret: the keys come with the first sign-in. Only the test
    /// harness's in-memory store (`KeyStore::harness_keys`) opens unlocked,
    /// with keys it keeps, so feature tests need no sign-in.
    pub fn open(data_dir: &Path, store: Arc<dyn KeyStore>) -> Result<Self> {
        let keys = if store.harness_keys() {
            Some(Arc::new(harness_keys(store.as_ref())?))
        } else {
            None
        };
        Ok(Self {
            keys: RwLock::new(keys),
            store,
            data_dir: data_dir.to_path_buf(),
            vault_lock: Mutex::new(()),
            credentials_epoch: Default::default(),
            account_generation: Default::default(),
            window: window::WindowProof::new(),
            #[cfg(test)]
            fault: Mutex::new(None),
            #[cfg(test)]
            fail_rewrap: Default::default(),
        })
    }

    fn detached(keys: Arc<Keys>) -> Self {
        let m = Self::detached_locked();
        *m.keys.write() = Some(keys);
        m
    }

    fn detached_locked() -> Self {
        Self {
            keys: RwLock::new(None),
            store: Arc::new(keystore::MemoryKeyStore::new()),
            data_dir: std::env::temp_dir(),
            vault_lock: Mutex::new(()),
            credentials_epoch: Default::default(),
            account_generation: Default::default(),
            window: window::WindowProof::new(),
            #[cfg(test)]
            fault: Mutex::new(None),
            #[cfg(test)]
            fail_rewrap: Default::default(),
        }
    }

    /// Random keys, unlocked, bound to no folder. For tests and the
    /// in-process HTTP harness.
    pub fn for_tests() -> Self {
        let m = Self::detached_locked();
        *m.keys.write() = Keys::random().ok().map(Arc::new);
        m
    }

    pub fn is_unlocked(&self) -> bool {
        self.keys.read().is_some()
    }

    /// The proof the app window shows on its sign-in (`window`).
    pub fn window_proof(&self) -> &window::WindowProof {
        &self.window
    }

    fn keys(&self) -> Result<Arc<Keys>> {
        self.keys.read().clone().ok_or(AppError::Locked)
    }

    // ------------------------------------------------------ the generation

    /// The credentials generation now. A sign-in reads it before it reads
    /// the account, and passes it to `issue_if_current`.
    pub fn credentials_epoch(&self) -> u64 {
        self.credentials_epoch
            .load(std::sync::atomic::Ordering::SeqCst)
    }

    fn bump_credentials_epoch(&self) {
        self.credentials_epoch
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }

    /// The account generation now (read under `vault_lock` where it must
    /// match the session being issued: `issue_if_current`).
    pub fn account_generation(&self) -> u64 {
        self.account_generation
            .load(std::sync::atomic::Ordering::SeqCst)
    }

    /// The login was replaced or deleted: a new credentials generation and
    /// a new account generation. Called under `vault_lock`.
    fn bump_account_generation(&self) {
        self.bump_credentials_epoch();
        self.account_generation
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }

    /// Run `issue` (which creates the signed-in session) only if no password
    /// or key change and no logout happened since `epoch` was read, holding
    /// the lock every such change holds: a sign-in that checked a password a
    /// change then replaced, or that finished after a logout signed every
    /// window out, gets no session.
    pub fn issue_if_current<T>(&self, epoch: u64, issue: impl FnOnce() -> T) -> Option<T> {
        let _change = self.vault_lock.lock();
        if self.credentials_epoch() != epoch {
            return None;
        }
        Some(issue())
    }

    /// Run `f` only while `generation` is still the account's, holding the
    /// lock every change of the login holds: what `f` records belongs to
    /// the login it was made under.
    pub fn while_generation<T>(&self, generation: u64, f: impl FnOnce() -> T) -> Option<T> {
        let _change = self.vault_lock.lock();
        (self.account_generation() == generation).then(f)
    }

    // ------------------------------------------------- install and lock

    /// Keep `keys` in memory: called with the session a sign-in issues
    /// (inside `issue_if_current`) and by account setup.
    pub fn install(&self, keys: &Unlocked) {
        *self.keys.write() = Some(keys.0.clone());
    }

    /// Drop the keys (logout, app quit, a fresh start, an account reset).
    /// The raw key and the pepper are zeroed when the last copy goes, the
    /// AES key schedule too (`aes/zeroize`); a request in flight holding a
    /// copy finishes with it. Every sign-in still in progress is voided.
    pub fn lock(&self) {
        self.lock_with(|| ());
    }

    /// `lock`, running `also` (signing every window out) in the same step,
    /// under the lock `issue_if_current` holds: no session issued just
    /// before the lock outlives the keys it was issued with.
    pub fn lock_with<T>(&self, also: impl FnOnce() -> T) -> T {
        let _change = self.vault_lock.lock();
        *self.keys.write() = None;
        self.bump_credentials_epoch();
        also()
    }

    // ------------------------------------------------------ where they are

    /// Where this install's keys are, from the database and the folder.
    pub fn key_source(&self, conn: &Connection) -> Result<KeySource> {
        if key_vault::exists(conn)? {
            return Ok(KeySource::Vault);
        }
        if !user::has_user(conn)? {
            return Ok(KeySource::NoAccount);
        }
        if self.data_dir.join(VAULT_FILE).exists() || self.data_dir.join(VAULT_NEXT_FILE).exists() {
            return Ok(KeySource::VaultFile);
        }
        if legacy::path(&self.data_dir).exists() {
            return Ok(KeySource::LegacyFile);
        }
        Ok(KeySource::Keychain)
    }

    // ---------------------------------------------------------------- crypto

    pub fn encrypt(&self, plaintext: &str, aad: &Aad) -> Result<(String, String)> {
        self.keys()?.cipher.encrypt(plaintext.as_bytes(), aad)
    }

    pub fn decrypt(&self, ct: &str, nonce: &str, aad: &Aad) -> Result<Secret> {
        self.keys()?.cipher.decrypt(ct, nonce, aad)
    }

    /// Pre-AAD ciphertexts, migration only.
    pub fn decrypt_legacy(&self, ct: &str, nonce: &str) -> Result<Secret> {
        self.keys()?.cipher.decrypt_legacy(ct, nonce)
    }

    pub fn hash_password(&self, password: &str) -> Result<String> {
        hashing::hash_password(self.keys()?.pepper.expose(), password)
    }

    /// `password` hashed with other Argon2 parameters, as an older build
    /// would have stored it (tests).
    #[cfg(test)]
    pub fn hash_password_with(&self, password: &str, m: u32, t: u32, p: u32) -> Result<String> {
        hashing::hash_with_params(self.keys()?.pepper.expose(), password, m, t, p)
    }

    pub fn verify_password(&self, password: &str, hash: &str) -> Result<bool> {
        hashing::verify_password(self.keys()?.pepper.expose(), password, hash)
    }

    pub fn api_key_lookup(&self, api_key: &str) -> Result<String> {
        Ok(hashing::lookup_hmac(self.keys()?.pepper.expose(), api_key))
    }

    /// The digest a device sign-in code or token is stored under
    /// ([`hashing::device_digest`]); `Err(Locked)` while the keys are locked.
    pub fn device_digest(&self, value: &str) -> Result<String> {
        Ok(hashing::device_digest(self.keys()?.pepper.expose(), value))
    }

    /// The identity of a broker's saved keys ([`hashing::broker_keys_hmac`]).
    pub fn broker_keys_identity(&self, parts: &[&str]) -> Result<String> {
        Ok(hashing::broker_keys_hmac(
            self.keys()?.pepper.expose(),
            parts,
        ))
    }
}

/// The test harness's keys, kept in its in-memory store (made on first
/// use), as the keychain mode of earlier builds kept them.
fn harness_keys(store: &dyn KeyStore) -> Result<Keys> {
    let get = |n: &str| store.get(n).map_err(|e| AppError::Keychain(e.to_string()));
    if let (Some(k), Some(p)) = (get(DATA_KEY)?, get(PEPPER)?) {
        return Keys::new(decode_b64(k.expose())?, decode_b64(p.expose())?);
    }
    let keys = Keys::random()?;
    let set = |n: &str, v: &[u8]| {
        store
            .set(n, &B64.encode(v))
            .map_err(|e| AppError::Keychain(e.to_string()))
    };
    set(PEPPER, keys.pepper.expose())?;
    set(DATA_KEY, keys.raw_key.expose())?;
    Ok(keys)
}

fn decode_b64(s: &str) -> Result<SecretBytes> {
    B64.decode(s.trim())
        .map(SecretBytes::new)
        .map_err(|_| AppError::KeysDoNotMatch)
}

/// Test helper: write an earlier build's `vault.json` holding `keys`
/// wrapped with `password` (the format those builds wrote).
#[cfg(test)]
pub fn write_vault_file_for_test(path: &Path, keys: &Unlocked, password: &str) {
    let w = keys.0.wrap(password).unwrap();
    let json = serde_json::json!({
        "version": 1,
        "kdf": key_vault::KDF,
        "salt": w.salt,
        "nonce": w.nonce,
        "ciphertext": w.ciphertext,
    });
    std::fs::write(path, serde_json::to_vec(&json).unwrap()).unwrap();
}

#[cfg(test)]
impl Unlocked {
    /// Keys with the same pepper and another data key: what a password
    /// opens when its keys belong to other data.
    pub fn with_another_data_key(&self) -> Unlocked {
        Unlocked(Arc::new(
            Keys::new(crypto::generate_key(), self.0.pepper.clone()).unwrap(),
        ))
    }
}

/// Test helper: an earlier build's keychain entries for `keys`.
#[cfg(test)]
pub fn keychain_entries_for_test(keys: &Unlocked) -> (String, String) {
    (
        B64.encode(keys.0.raw_key.expose()),
        B64.encode(keys.0.pepper.expose()),
    )
}

#[cfg(test)]
mod tests;
