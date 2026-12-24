//! Tests for [`super`], with the fixed passwords and keys they need. A file
//! of its own so CodeQL's test-path exclusion covers it
//! (`.github/codeql/codeql-config.yml`).

use super::*;
use keystore::CountingKeyStore;

fn db(dir: &Path) -> SqliteDb {
    SqliteDb::new(&dir.join("openalgo.db")).unwrap()
}

/// KEY-01: opening the app and creating the account make no keychain
/// call; the vault is a row of openalgo.db and no key file exists.
#[test]
fn a_new_install_never_touches_the_keychain() {
    let dir = tempfile::tempdir().unwrap();
    let store = Arc::new(CountingKeyStore::default());
    let m = SecurityManager::open(dir.path(), store.clone()).unwrap();
    let db = db(dir.path());
    assert!(!m.is_unlocked());
    assert_eq!(
        m.key_source(&db.conn().unwrap()).unwrap(),
        KeySource::NoAccount
    );
    m.create_account(&db, "First@123", |conn, with| {
        let hash = with.hash_password("First@123")?;
        user::insert(conn, with, "trader", "t@example.com", &hash, "SECRET")?;
        Ok(())
    })
    .unwrap();
    assert!(!m.is_unlocked(), "keys in memory without a sign-in");
    let conn = db.conn().unwrap();
    assert_eq!(m.key_source(&conn).unwrap(), KeySource::Vault);
    assert_eq!(
        key_vault::read(&conn).unwrap().unwrap().source,
        Source::Setup
    );
    drop(conn);
    let opened = m.open_for_sign_in(&db, "trader", "First@123", SignInFrom::AppWindow);
    assert!(matches!(opened, Opened::Keys(_)));
    assert!(!m.is_unlocked(), "a sign-in's password step installed keys");
    assert!(matches!(
        m.open_for_sign_in(&db, "trader", "Wrong@123", SignInFrom::AppWindow),
        Opened::WrongPassword
    ));
    assert_eq!(store.calls(), 0, "the keychain was called");
    assert!(!dir.path().join(VAULT_FILE).exists());
}

/// Locked, nothing decrypts or checks; the keys come back only through
/// a sign-in.
#[test]
fn locked_means_nothing_decrypts() {
    let dir = tempfile::tempdir().unwrap();
    let m = SecurityManager::open(dir.path(), Arc::new(CountingKeyStore::default())).unwrap();
    let db = db(dir.path());
    m.create_account(&db, "First@123", |conn, with| {
        let hash = with.hash_password("First@123")?;
        user::insert(conn, with, "trader", "t@example.com", &hash, "SECRET")?;
        Ok(())
    })
    .unwrap();
    assert!(matches!(
        m.encrypt("x", &Aad::fixed("x")),
        Err(AppError::Locked)
    ));
    let Opened::Keys(keys) = m.open_for_sign_in(&db, "trader", "First@123", SignInFrom::Elsewhere)
    else {
        panic!("the password did not open the vault")
    };
    m.install(&keys);
    let (ct, n) = m.encrypt("x", &Aad::fixed("x")).unwrap();
    m.lock();
    assert!(matches!(
        m.decrypt(&ct, &n, &Aad::fixed("x")),
        Err(AppError::Locked)
    ));
    assert!(matches!(m.api_key_lookup("k"), Err(AppError::Locked)));
    assert!(matches!(m.hash_password("p"), Err(AppError::Locked)));
}

/// A logout keeps the account generation; every way of replacing or
/// deleting the login starts a new one, so the sign-in sources proven
/// under the old login count for nothing (`server::sign_in_proofs`).
#[test]
fn only_a_new_login_starts_a_new_account_generation() {
    let dir = tempfile::tempdir().unwrap();
    let m = SecurityManager::open(dir.path(), Arc::new(CountingKeyStore::default())).unwrap();
    let db = db(dir.path());
    let g0 = m.account_generation();
    m.create_account(&db, "First@123", |conn, with| {
        let hash = with.hash_password("First@123")?;
        user::insert(conn, with, "trader", "t@example.com", &hash, "SECRET")?;
        Ok(())
    })
    .unwrap();
    let g1 = m.account_generation();
    assert!(g1 > g0, "account setup");
    m.lock();
    assert_eq!(m.account_generation(), g1, "a logout");
    m.forget_keys();
    assert!(m.account_generation() > g1, "an account reset");
}

/// A lock voids a sign-in that read the generation before it.
#[test]
fn a_lock_voids_a_sign_in_in_progress() {
    let m = SecurityManager::for_tests();
    let epoch = m.credentials_epoch();
    m.lock();
    assert_eq!(m.issue_if_current(epoch, || ()), None);
    assert_eq!(m.issue_if_current(m.credentials_epoch(), || 1), Some(1));
}

/// An earlier build's install: the account and its encrypted TOTP
/// secret written with `keys`, and no vault row.
fn earlier_install(dir: &Path, keys: &Unlocked) -> SqliteDb {
    let db = db(dir);
    let with = keys.manager();
    let hash = with.hash_password(PW).unwrap();
    user::insert(
        &db.conn().unwrap(),
        &with,
        "trader",
        "t@example.com",
        &hash,
        "SECRET",
    )
    .unwrap();
    db
}

const PW: &str = "First@123";

/// KEY-01 security review: every sign-in costs the same Argon2 work,
/// whatever it finds, so its timing tells neither the name nor the
/// password nor the state of the keys: two runs (open the vault, check
/// the hash), two per vault file an earlier build left. Checked for a
/// name that is not the account's, a wrong password and, where nothing
/// can be proven, the right one; with the vault, a damaged vault, keys
/// still in an earlier build's keychain (from the app window and from
/// anywhere else, readable and locked), `vault.json` (with and without
/// `vault.next.json`) and `secrets.dat`.
#[test]
fn every_sign_in_costs_the_same_work_whatever_it_finds() {
    use SignInFrom::{AppWindow, Elsewhere};
    // The stand-in hash is made once per process: make it now.
    hashing::stand_in_password_check("warm up");
    let check = |m: &SecurityManager,
                 db: &SqliteDb,
                 what: &str,
                 tries: &[(&str, &str, SignInFrom)],
                 runs: u32,
                 expect: &dyn Fn(&Opened) -> bool| {
        for (name, password, from) in tries {
            let since = hashing::argon2_runs();
            let opened = m.open_for_sign_in(db, name, password, *from);
            let spent = hashing::argon2_runs() - since;
            assert!(
                expect(&opened),
                "{}: {} {:?}: {:?}",
                what,
                name,
                from,
                opened
            );
            assert_eq!(spent, runs, "{}: {} {:?} {:?}", what, name, from, opened);
        }
    };
    let wrong = |o: &Opened| matches!(o, Opened::WrongPassword);
    let not_proven = [
        ("someone", PW, AppWindow),
        ("trader", "Wrong@123", AppWindow),
        ("someone", PW, Elsewhere),
        ("trader", "Wrong@123", Elsewhere),
    ];
    let anything = [
        ("trader", PW, AppWindow),
        ("trader", PW, Elsewhere),
        ("trader", "Wrong@123", AppWindow),
        ("someone", PW, Elsewhere),
    ];

    // The vault.
    let dir = tempfile::tempdir().unwrap();
    let m = SecurityManager::open(dir.path(), Arc::new(CountingKeyStore::default())).unwrap();
    let vdb = db(dir.path());
    m.create_account(&vdb, PW, |conn, with| {
        let hash = with.hash_password(PW)?;
        user::insert(conn, with, "trader", "t@example.com", &hash, "SECRET")?;
        Ok(())
    })
    .unwrap();
    check(&m, &vdb, "vault", &not_proven, 2, &wrong);
    check(&m, &vdb, "vault", &[("trader", PW, Elsewhere)], 2, &|o| {
        matches!(o, Opened::Keys(_))
    });
    // A damaged vault.
    vdb.conn()
        .unwrap()
        .execute("UPDATE key_vault SET nonce = 'AAAA'", [])
        .unwrap();
    check(&m, &vdb, "damaged vault", &anything, 2, &|o| {
        matches!(o, Opened::Unreadable(AppError::VaultUnreadable))
    });

    // Keys still in an earlier build's keychain.
    let dir = tempfile::tempdir().unwrap();
    let keys = Unlocked::random().unwrap();
    let kdb = earlier_install(dir.path(), &keys);
    let store = Arc::new(CountingKeyStore::default());
    let (k, p) = keychain_entries_for_test(&keys);
    store.seed(DATA_KEY, &k);
    store.seed(PEPPER, &p);
    let m = SecurityManager::open(dir.path(), store.clone()).unwrap();
    let elsewhere = [
        ("trader", PW, Elsewhere),
        ("trader", "Wrong@123", Elsewhere),
        ("someone", PW, Elsewhere),
    ];
    check(&m, &kdb, "keychain, elsewhere", &elsewhere, 2, &|o| {
        matches!(o, Opened::MoveInAppWindow)
    });
    assert_eq!(store.calls(), 0, "a sign-in elsewhere read the keychain");
    check(
        &m,
        &kdb,
        "keychain, app window",
        &not_proven[..2],
        2,
        &wrong,
    );
    store.inner.set_unavailable(true);
    check(
        &m,
        &kdb,
        "keychain locked",
        &[
            ("trader", PW, AppWindow),
            ("trader", "Wrong@123", AppWindow),
            ("someone", PW, AppWindow),
        ],
        2,
        &|o| matches!(o, Opened::Unreadable(AppError::KeychainUnavailable)),
    );

    // vault.json, then vault.next.json beside it.
    let dir = tempfile::tempdir().unwrap();
    let keys = Unlocked::random().unwrap();
    let fdb = earlier_install(dir.path(), &keys);
    write_vault_file_for_test(&dir.path().join(VAULT_FILE), &keys, PW);
    let m = SecurityManager::open(dir.path(), Arc::new(CountingKeyStore::default())).unwrap();
    check(&m, &fdb, "vault.json", &not_proven[..2], 2, &wrong);
    write_vault_file_for_test(&dir.path().join(VAULT_NEXT_FILE), &keys, "Next@1234");
    check(&m, &fdb, "two vault files", &not_proven[..2], 4, &wrong);

    // secrets.dat.
    let dir = tempfile::tempdir().unwrap();
    let keys = Unlocked::random().unwrap();
    let ldb = earlier_install(dir.path(), &keys);
    legacy::write_for_test(dir.path(), keys.0.raw_key.expose(), keys.0.pepper.expose());
    let m = SecurityManager::open(dir.path(), Arc::new(CountingKeyStore::default())).unwrap();
    check(&m, &ldb, "secrets.dat", &not_proven[..2], 2, &wrong);
}

#[test]
fn unlocked_keys_never_print() {
    let k = Unlocked::random().unwrap();
    assert_eq!(format!("{:?}", k), "Unlocked([REDACTED])");
    assert_eq!(k, k.clone());
    assert_ne!(k, Unlocked::random().unwrap());
}
