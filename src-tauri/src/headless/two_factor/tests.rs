//! `openalgo-server two-factor on|off` against a real data folder, with
//! the terminal's answers scripted.

use super::*;
use crate::headless::account::tests::{
    set_up, set_up_plain, sign_in_outcome, stored_seed, PASSWORD,
};
use crate::headless::script::{Script, CODE, CODE_ASKED, PASSWORD_ASKED};

/// A lost phone: `off` asks for the account's password only (no code),
/// three wrong ones change nothing, and the right one turns two-factor
/// sign-in off: the password alone signs in.
#[test]
fn off_needs_the_password_only() {
    let dir = tempfile::tempdir().unwrap();
    set_up(dir.path());
    assert_eq!(sign_in_outcome(dir.path(), PASSWORD), "code");

    let mut t = Script::new(&["Wrong@1234", "Wrong@1235", "Wrong@1236"]);
    let e = switch_off(dir.path(), &mut t).unwrap_err();
    assert!(e.starts_with("Nothing was changed"), "{}", e);
    assert_eq!(sign_in_outcome(dir.path(), PASSWORD), "code");

    let mut t = Script::new(&[PASSWORD]);
    let done = switch_off(dir.path(), &mut t).unwrap();
    assert!(
        done.starts_with("Two-factor sign-in is off for trader."),
        "{}",
        done
    );
    assert_eq!(t.asked, [PASSWORD_ASKED]);
    assert_eq!(sign_in_outcome(dir.path(), PASSWORD), "signed in");

    let mut t = Script::new(&[]);
    let done = switch_off(dir.path(), &mut t).unwrap();
    assert!(done.contains("already off"), "{}", done);
    assert!(t.asked.is_empty());
}

/// `on` asks for the password, shows a new authenticator (never the seed
/// stored at setup) and switches it on only after a right code.
#[test]
fn on_enrolls_a_new_authenticator_after_the_password() {
    let dir = tempfile::tempdir().unwrap();
    set_up_plain(dir.path());
    let old_seed = stored_seed(dir.path(), PASSWORD).unwrap();

    let mut t = Script::new(&[PASSWORD, "1", "2", "3"]);
    let e = switch_on(dir.path(), &mut t).unwrap_err();
    assert!(e.starts_with("Nothing was changed"), "{}", e);
    assert_eq!(sign_in_outcome(dir.path(), PASSWORD), "signed in");

    let mut t = Script::new(&[PASSWORD, CODE]);
    let done = switch_on(dir.path(), &mut t).unwrap();
    assert!(
        done.starts_with("Two-factor sign-in is on for trader."),
        "{}",
        done
    );
    assert_eq!(t.asked, [PASSWORD_ASKED, CODE_ASKED]);
    assert_ne!(t.shown_key(), old_seed);
    assert_eq!(sign_in_outcome(dir.path(), PASSWORD), "code");

    let mut t = Script::new(&[]);
    let done = switch_on(dir.path(), &mut t).unwrap();
    assert!(done.contains("already on"), "{}", done);
}

/// An authenticator stored but not asked at sign-in still counts as on:
/// `on` never replaces it, it is turned off first (security review
/// 2026-12-21: the gate read the sign-in requirement, not the stored seed).
#[test]
fn on_never_replaces_a_stored_authenticator() {
    let dir = tempfile::tempdir().unwrap();
    set_up(dir.path());
    let seed = stored_seed(dir.path(), PASSWORD).unwrap();
    with_app(dir.path(), "test", |ctx| {
        let row = the_account(ctx, dir.path())?;
        let login_off = crate::db::sqlite::user::TwoFactorFlags {
            enabled: true,
            login: false,
            password_reset: false,
            mcp: false,
        };
        AuthService::set_two_factor(ctx, row.id, login_off).map_err(|e| e.to_string())
    })
    .unwrap();

    let mut t = Script::new(&[]);
    let done = switch_on(dir.path(), &mut t).unwrap();
    assert!(done.contains("already on"), "{}", done);
    assert!(t.asked.is_empty());
    assert_eq!(stored_seed(dir.path(), PASSWORD).unwrap(), seed);
}

/// Without an account there is nothing to switch.
#[test]
fn both_need_an_account() {
    let dir = tempfile::tempdir().unwrap();
    let mut t = Script::new(&[PASSWORD]);
    let e = switch_off(dir.path(), &mut t).unwrap_err();
    assert!(e.starts_with("There is no account in"), "{}", e);
    let e = switch_on(dir.path(), &mut t).unwrap_err();
    assert!(e.starts_with("There is no account in"), "{}", e);
    assert!(t.asked.is_empty());
}
