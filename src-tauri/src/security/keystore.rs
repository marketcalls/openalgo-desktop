//! The OS keychain of earlier builds (KEY-01, maintainer decision
//! 2026-10-13).
//!
//! The keys now live in openalgo.db, wrapped with the login password
//! (`db::sqlite::key_vault`). The keychain (macOS Keychain, Windows
//! Credential Manager, Linux Secret Service, through the `keyring` crate) is
//! read once, by the first sign-in of an install whose earlier build kept
//! its keys there, and its entries are then deleted; nothing writes to it.
//! `KeyStoreError::Unavailable` means it is locked, refused access or does
//! not exist.
//!
//! `MemoryKeyStore` is the test harness's and the dev server's store: an app
//! opened with it starts unlocked with keys it keeps (`harness_keys`), so
//! feature tests need no sign-in. The KEY-01 tests use `CountingKeyStore`,
//! which behaves like the OS keychain.
//!
//! The OpenAlgo server opens with `NoKeyStore` (docs/server-build.md, W3):
//! a server never ran an earlier build, and usually has no Secret Service
//! on D-Bus, where the keychain crate could hang or fail. The server build
//! does not link the keychain crate at all (`KeyringStore` is desktop-only).

use crate::security::Secret;
use parking_lot::Mutex;
use std::collections::HashMap;

pub const SERVICE: &str = "com.openalgo.desktop";
pub const DATA_KEY: &str = "data-key";
pub const PEPPER: &str = "api-key-pepper";

#[derive(Debug, thiserror::Error)]
pub enum KeyStoreError {
    #[error("no usable keychain: {0}")]
    Unavailable(String),
    #[error("keychain failure: {0}")]
    Failure(String),
}

/// What `set` answers on a store that is never written: the OS keychain.
pub const NEVER_WRITTEN: &str = "OpenAlgo never writes to the system keychain";

pub trait KeyStore: Send + Sync {
    /// The value stored under `name`: key material, so it comes back as a
    /// `Secret` (never printed, zeroed when dropped; KEY-01 security review).
    fn get(&self, name: &str) -> Result<Option<Secret>, KeyStoreError>;
    /// Only the test harness's in-memory store keeps values. Every other
    /// store, the OS keychain first, refuses without touching anything: no
    /// code writes to the keychain (KEY-01).
    fn set(&self, _name: &str, _value: &str) -> Result<(), KeyStoreError> {
        Err(KeyStoreError::Failure(NEVER_WRITTEN.into()))
    }
    fn delete(&self, name: &str) -> Result<(), KeyStoreError>;
    fn kind(&self) -> &'static str;

    /// Whether the app opens unlocked with keys kept in this store: only
    /// the in-memory store of the test harness and the dev server. The OS
    /// keychain answers false: there the keys come with a sign-in.
    fn harness_keys(&self) -> bool {
        false
    }
}

/// OS keychain (the desktop build only).
#[cfg(feature = "desktop")]
pub struct KeyringStore {
    service: String,
}

#[cfg(feature = "desktop")]
impl KeyringStore {
    pub fn new() -> Self {
        Self {
            service: SERVICE.to_string(),
        }
    }

    fn entry(&self, name: &str) -> Result<keyring::Entry, KeyStoreError> {
        keyring::Entry::new(&self.service, name).map_err(classify)
    }
}

#[cfg(feature = "desktop")]
impl Default for KeyringStore {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(feature = "desktop")]
fn classify(e: keyring::Error) -> KeyStoreError {
    match e {
        keyring::Error::NoStorageAccess(_) | keyring::Error::PlatformFailure(_) => {
            KeyStoreError::Unavailable(e.to_string())
        }
        other => KeyStoreError::Failure(other.to_string()),
    }
}

#[cfg(feature = "desktop")]
impl KeyStore for KeyringStore {
    fn get(&self, name: &str) -> Result<Option<Secret>, KeyStoreError> {
        match self.entry(name)?.get_password() {
            Ok(v) => Ok(Some(Secret::new(v))),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(classify(e)),
        }
    }

    // No `set`: the trait's refuses, so nothing can write to the keychain.

    fn delete(&self, name: &str) -> Result<(), KeyStoreError> {
        match self.entry(name)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(classify(e)),
        }
    }

    fn kind(&self) -> &'static str {
        "keychain"
    }
}

/// The server's store: it holds nothing and touches nothing. Every read
/// finds no key, so the move of an earlier build's keys never starts, and
/// the keys come with a sign-in from the vault, as on the desktop.
#[derive(Default)]
pub struct NoKeyStore;

impl KeyStore for NoKeyStore {
    fn get(&self, _: &str) -> Result<Option<Secret>, KeyStoreError> {
        Ok(None)
    }

    // No `set`: the trait's refuses.

    fn delete(&self, _: &str) -> Result<(), KeyStoreError> {
        Ok(())
    }

    fn kind(&self) -> &'static str {
        "none"
    }
}

/// In-memory store for tests, the in-process HTTP test harness and the dev
/// server. An app opened with it is unlocked from the start.
#[derive(Default)]
pub struct MemoryKeyStore {
    values: Mutex<HashMap<String, String>>,
}

impl MemoryKeyStore {
    pub fn new() -> Self {
        Self::default()
    }
}

impl KeyStore for MemoryKeyStore {
    fn get(&self, name: &str) -> Result<Option<Secret>, KeyStoreError> {
        Ok(self.values.lock().get(name).cloned().map(Secret::new))
    }

    fn set(&self, name: &str, value: &str) -> Result<(), KeyStoreError> {
        self.values
            .lock()
            .insert(name.to_string(), value.to_string());
        Ok(())
    }

    fn delete(&self, name: &str) -> Result<(), KeyStoreError> {
        self.values.lock().remove(name);
        Ok(())
    }

    fn kind(&self) -> &'static str {
        "memory"
    }

    fn harness_keys(&self) -> bool {
        true
    }
}

/// A store that behaves like a machine with no keychain.
#[derive(Default)]
pub struct UnavailableKeyStore;

impl KeyStore for UnavailableKeyStore {
    fn get(&self, _: &str) -> Result<Option<Secret>, KeyStoreError> {
        Err(KeyStoreError::Unavailable("no secret service".into()))
    }
    fn set(&self, _: &str, _: &str) -> Result<(), KeyStoreError> {
        Err(KeyStoreError::Unavailable("no secret service".into()))
    }
    fn delete(&self, _: &str) -> Result<(), KeyStoreError> {
        Err(KeyStoreError::Unavailable("no secret service".into()))
    }
    fn kind(&self) -> &'static str {
        "unavailable"
    }
}

/// A keychain whose faults a test switches on, over an in-memory store:
/// locked or access denied (every call answers `Unavailable`, as
/// `classify` maps those platform errors), and writes that start failing
/// after a number of successful ones (a keychain refusing a write midway).
#[cfg(test)]
#[derive(Default)]
pub struct FaultyKeyStore {
    pub inner: MemoryKeyStore,
    pub unavailable: std::sync::atomic::AtomicBool,
    /// Writes still allowed before every further write fails; `None`
    /// allows all.
    pub writes_left: Mutex<Option<usize>>,
}

#[cfg(test)]
impl FaultyKeyStore {
    pub fn set_unavailable(&self, on: bool) {
        self.unavailable
            .store(on, std::sync::atomic::Ordering::SeqCst);
    }

    fn check(&self) -> Result<(), KeyStoreError> {
        if self.unavailable.load(std::sync::atomic::Ordering::SeqCst) {
            return Err(KeyStoreError::Unavailable("the keychain is locked".into()));
        }
        Ok(())
    }
}

#[cfg(test)]
impl KeyStore for FaultyKeyStore {
    fn get(&self, name: &str) -> Result<Option<Secret>, KeyStoreError> {
        self.check()?;
        self.inner.get(name)
    }

    fn set(&self, name: &str, value: &str) -> Result<(), KeyStoreError> {
        self.check()?;
        let mut left = self.writes_left.lock();
        match left.as_mut() {
            Some(0) => return Err(KeyStoreError::Failure("write refused".into())),
            Some(n) => *n -= 1,
            None => {}
        }
        self.inner.set(name, value)
    }

    fn delete(&self, name: &str) -> Result<(), KeyStoreError> {
        self.check()?;
        self.inner.delete(name)
    }

    fn kind(&self) -> &'static str {
        "test keychain"
    }
}

/// A keychain that counts every call, over an in-memory store: the tests
/// that prove a new install never touches the OS keychain and a migrated
/// one never reads it again (KEY-01).
#[cfg(test)]
#[derive(Default)]
pub struct CountingKeyStore {
    pub inner: FaultyKeyStore,
    pub gets: std::sync::atomic::AtomicUsize,
    pub sets: std::sync::atomic::AtomicUsize,
    pub deletes: std::sync::atomic::AtomicUsize,
}

#[cfg(test)]
impl CountingKeyStore {
    /// Every call of any kind so far.
    pub fn calls(&self) -> usize {
        use std::sync::atomic::Ordering::SeqCst;
        self.gets.load(SeqCst) + self.sets.load(SeqCst) + self.deletes.load(SeqCst)
    }

    pub fn reads(&self) -> usize {
        self.gets.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// Put a value in without counting it (an earlier build's entries).
    pub fn seed(&self, name: &str, value: &str) {
        self.inner.inner.set(name, value).unwrap_or_default();
    }

    /// What is stored, without counting.
    pub fn peek(&self, name: &str) -> Option<String> {
        self.inner
            .inner
            .get(name)
            .ok()
            .flatten()
            .map(|v| v.expose().to_string())
    }
}

#[cfg(test)]
impl KeyStore for CountingKeyStore {
    fn get(&self, name: &str) -> Result<Option<Secret>, KeyStoreError> {
        self.gets.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        self.inner.get(name)
    }

    fn set(&self, name: &str, value: &str) -> Result<(), KeyStoreError> {
        self.sets.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        self.inner.set(name, value)
    }

    fn delete(&self, name: &str) -> Result<(), KeyStoreError> {
        self.deletes
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        self.inner.delete(name)
    }

    fn kind(&self) -> &'static str {
        "counted test keychain"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_store_round_trip() {
        let s = MemoryKeyStore::new();
        assert_eq!(s.get(DATA_KEY).unwrap(), None);
        s.set(DATA_KEY, "abc").unwrap();
        assert_eq!(
            s.get(DATA_KEY).unwrap().as_ref().map(|v| v.expose()),
            Some("abc")
        );
        s.delete(DATA_KEY).unwrap();
        assert_eq!(s.get(DATA_KEY).unwrap(), None);
    }

    /// KEY-01 security review: what a keychain read returns is the data
    /// key or the pepper itself (base64); printing the answer, in a log
    /// line or a failed assertion, shows neither.
    #[test]
    fn a_keychain_read_never_prints_the_key() {
        let s = MemoryKeyStore::new();
        // A made-up key (the fake key the gitleaks allowlist names).
        let key = "abcdef0123456789abcdef0123456789";
        s.set(DATA_KEY, key).unwrap();
        let read = s.get(DATA_KEY);
        for shown in [format!("{:?}", read), format!("{:#?}", read)] {
            assert!(!shown.contains("abcdef01"), "{}", shown);
        }
        assert!(read.is_ok());
    }

    /// KEY-01: the OS keychain store has no write: `set` refuses before
    /// any keychain call (this test makes none).
    #[cfg(feature = "desktop")]
    #[test]
    fn the_os_keychain_is_never_written() {
        let r = KeyringStore::new().set(DATA_KEY, "x");
        assert!(
            matches!(&r, Err(KeyStoreError::Failure(m)) if m == NEVER_WRITTEN),
            "{:?}",
            r
        );
    }

    /// W3: the server's store finds nothing, removes nothing that is
    /// there, refuses every write, and does not open the app unlocked.
    #[test]
    fn the_server_store_holds_nothing() {
        let s = NoKeyStore;
        assert_eq!(s.get(DATA_KEY).unwrap(), None);
        assert_eq!(s.get(PEPPER).unwrap(), None);
        assert!(s.delete(DATA_KEY).is_ok());
        assert!(matches!(
            s.set(DATA_KEY, "x"),
            Err(KeyStoreError::Failure(m)) if m == NEVER_WRITTEN
        ));
        assert_eq!(s.get(DATA_KEY).unwrap(), None);
        assert!(!s.harness_keys());
    }

    #[test]
    fn unavailable_store_reports_unavailable() {
        assert!(matches!(
            UnavailableKeyStore.get(DATA_KEY),
            Err(KeyStoreError::Unavailable(_))
        ));
    }
}
