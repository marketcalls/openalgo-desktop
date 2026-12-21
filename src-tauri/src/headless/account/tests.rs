//! `setup` and `reset` against a real data folder opened as the server
//! opens it (no keychain, W3), with the terminal's answers scripted.

use super::*;
use crate::headless::script::{Script, CODE, CODE_ASKED, OFFER_ASKED, PASSWORD_ASKED};
use crate::security::SignInFrom;
use crate::services::auth_service::LoginOutcome;

pub(in crate::headless) const USER: &str = "trader";
pub(in crate::headless) const EMAIL: &str = "trader@example.com";
pub(in crate::headless) const PASSWORD: &str = "Secret@123";
const NEW_PASSWORD: &str = "Fresh@1234";

/// The account, with two-factor sign-in (answered yes).
pub(in crate::headless) fn set_up(data: &Path) {
    let mut t = Script::new(&[USER, EMAIL, PASSWORD, PASSWORD, "y", CODE]);
    create(data, &mut t).unwrap();
}

/// The account without two-factor sign-in, as the setup link makes it.
pub(in crate::headless) fn set_up_plain(data: &Path) {
    with_app(data, "test", |ctx| {
        AuthService::setup(ctx, USER, EMAIL, PASSWORD).map_err(|e| e.to_string())
    })
    .unwrap();
}

/// What a sign-in with `password` comes to under the server's rules, on
/// the folder opened as the server opens it.
pub(in crate::headless) fn sign_in_outcome(data: &Path, password: &str) -> &'static str {
    with_app(data, "test", |ctx| {
        ctx.account_rules.use_server_rules();
        Ok(
            match AuthService::verify_credentials(ctx, USER, password, SignInFrom::Elsewhere) {
                LoginOutcome::Success(..) => "signed in",
                LoginOutcome::TotpRequired(..) => "code",
                _ => "refused",
            },
        )
    })
    .unwrap()
}

/// The keys `password` opens (the desktop's rules), installed.
fn unlock(ctx: &AppState, password: &str) -> Result<(), String> {
    match AuthService::verify_credentials(ctx, USER, password, SignInFrom::Elsewhere) {
        LoginOutcome::Success(_, keys) | LoginOutcome::TotpRequired(_, keys) => {
            ctx.security.install(&keys);
            Ok(())
        }
        other => Err(format!("{:?}", other)),
    }
}

/// The authenticator seed stored for the account, read with `password`.
pub(in crate::headless) fn stored_seed(data: &Path, password: &str) -> Option<String> {
    with_app(data, "test", |ctx| {
        unlock(ctx, password)?;
        let (_, seed) = AuthService::profile(ctx, USER)
            .map_err(|e| e.to_string())?
            .ok_or("no account")?;
        Ok(seed.map(|s| s.expose().to_string()))
    })
    .unwrap()
}

fn api_key(ctx: &AppState) -> Result<Option<String>, String> {
    crate::services::apikey_service::ApiKeyService::current(ctx)
        .map(|k| k.map(|k| k.expose().to_string()))
        .map_err(|e| e.to_string())
}

/// W6, W3: setup asks for the name, email and the password twice (the
/// password prompts say it is not shown), then whether to turn on
/// two-factor sign-in, default no: the account is created with no
/// keychain, and a sign-in opens the vault with that password alone. No
/// setup link is left behind.
#[test]
fn setup_creates_the_account_without_two_factor_by_default() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("instance");
    std::fs::create_dir_all(&data).unwrap();
    crate::services::setup_link::issue(&data, chrono::Utc::now()).unwrap();
    let mut t = Script::new(&[USER, EMAIL, PASSWORD, PASSWORD, ""]);
    let done = create(&data, &mut t).unwrap();
    assert!(
        done.starts_with("The account trader was created."),
        "{}",
        done
    );
    assert!(done.contains("Two-factor sign-in is off"), "{}", done);
    assert_eq!(
        t.asked,
        [
            "User name: ",
            "Email: ",
            "Password (not shown): ",
            "Password again: ",
            OFFER_ASKED
        ]
    );
    assert_eq!(sign_in_outcome(&data, PASSWORD), "signed in");
    assert_eq!(sign_in_outcome(&data, "Wrong@1234"), "refused");
    assert!(!data.join(crate::services::setup_link::FILE).exists());
}

/// W6: answered yes, setup shows a new authenticator as a QR code and as a
/// key and takes a code from it, then creates the account with two-factor
/// sign-in on: a sign-in asks for the code.
#[test]
fn setup_creates_the_account_with_its_authenticator_when_asked() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("instance");
    let mut t = Script::new(&[USER, EMAIL, PASSWORD, PASSWORD, "y", CODE]);
    let done = create(&data, &mut t).unwrap();
    assert!(
        done.starts_with("The account trader was created with two-factor sign-in."),
        "{}",
        done
    );
    assert_eq!(
        t.asked,
        [
            "User name: ",
            "Email: ",
            "Password (not shown): ",
            "Password again: ",
            OFFER_ASKED,
            CODE_ASKED
        ]
    );
    assert!(
        t.told.iter().any(|m| m.starts_with("\x1b[30;47m")),
        "no QR code: {:?}",
        t.told
    );
    let key = t.shown_key();
    assert!(
        t.told.iter().any(|m| m.contains(&format!(
            "otpauth://totp/OpenAlgo:trader%40example.com?secret={}",
            key
        ))),
        "{:?}",
        t.told
    );
    assert_eq!(sign_in_outcome(&data, PASSWORD), "code");
    assert_eq!(sign_in_outcome(&data, "Wrong@1234"), "refused");
}

/// W6: no right code from the authenticator, no account: three wrong codes
/// give up and nothing is written.
#[test]
fn setup_writes_nothing_without_a_right_code() {
    let dir = tempfile::tempdir().unwrap();
    let mut t = Script::new(&[
        USER, EMAIL, PASSWORD, PASSWORD, "yes", "12345", "abcdef", "1",
    ]);
    let e = create(dir.path(), &mut t).unwrap_err();
    assert!(e.starts_with("Nothing was changed"), "{}", e);
    assert_eq!(t.asked.iter().filter(|a| *a == CODE_ASKED).count(), 3);
    assert!(t
        .told
        .iter()
        .any(|m| m.starts_with("That code is not right")));
    let still_empty = with_app(dir.path(), "test", |ctx| {
        AuthService::needs_setup(ctx).map_err(|e| e.to_string())
    });
    assert_eq!(still_empty, Ok(true));
}

/// W6: setup on an account without two-factor sign-in (made with the
/// setup link, or a desktop data folder brought to the server) offers it,
/// default no: no changes nothing; yes asks for the account's password
/// (three wrong ones change nothing), then a new authenticator proven by a
/// code is switched on. The seed stored before (which an abandoned
/// enrollment may have shown elsewhere) is never the one enrolled.
#[test]
fn setup_offers_two_factor_to_an_account_without_it() {
    let dir = tempfile::tempdir().unwrap();
    set_up_plain(dir.path());
    let old_seed = stored_seed(dir.path(), PASSWORD).expect("a seed stored at setup");

    let mut t = Script::new(&[""]);
    let e = create(dir.path(), &mut t).unwrap_err();
    assert!(e.starts_with("An account already exists"), "{}", e);
    assert_eq!(t.asked, [OFFER_ASKED]);
    assert_eq!(sign_in_outcome(dir.path(), PASSWORD), "signed in");

    let mut t = Script::new(&["y", "Wrong@1234", "Wrong@1235", "Wrong@1236"]);
    let e = create(dir.path(), &mut t).unwrap_err();
    assert!(e.starts_with("Nothing was changed"), "{}", e);
    assert_eq!(sign_in_outcome(dir.path(), PASSWORD), "signed in");

    let mut t = Script::new(&["y", PASSWORD, CODE]);
    let done = create(dir.path(), &mut t).unwrap();
    assert!(
        done.starts_with("Two-factor sign-in is on for trader."),
        "{}",
        done
    );
    assert_eq!(t.asked, [OFFER_ASKED, PASSWORD_ASKED, CODE_ASKED]);
    assert_eq!(sign_in_outcome(dir.path(), PASSWORD), "code");
    let shown = t.shown_key();
    assert_ne!(shown, old_seed, "the stored seed was shown again");
    assert_eq!(stored_seed(dir.path(), PASSWORD), Some(shown));

    // Now it has one: setup refuses as for any account.
    let mut t = Script::new(&["y", PASSWORD, CODE]);
    let e = create(dir.path(), &mut t).unwrap_err();
    assert!(e.starts_with("An account already exists"), "{}", e);
    assert!(t.asked.is_empty());
}

/// Scripted installs: the account from the flags and a password read from
/// standard input, two-factor sign-in off and nothing asked; run again it
/// changes nothing and succeeds; a weak password creates nothing.
#[test]
fn a_scripted_setup_creates_the_account_once() {
    let dir = tempfile::tempdir().unwrap();
    let account = crate::headless::cli::ScriptedAccount {
        username: USER.into(),
        email: EMAIL.into(),
    };
    let e = create_scripted(dir.path(), &account, &Secret::new("weak")).unwrap_err();
    assert!(e.ends_with("Nothing was changed."), "{}", e);
    let done = create_scripted(dir.path(), &account, &Secret::new(PASSWORD)).unwrap();
    assert!(
        done.starts_with("The account trader was created."),
        "{}",
        done
    );
    assert_eq!(sign_in_outcome(dir.path(), PASSWORD), "signed in");
    let again = create_scripted(dir.path(), &account, &Secret::new("Other@1234")).unwrap();
    assert!(again.starts_with("An account already exists"), "{}", again);
    assert_eq!(sign_in_outcome(dir.path(), PASSWORD), "signed in");
    assert_eq!(sign_in_outcome(dir.path(), "Other@1234"), "refused");
}

/// W6: a second setup is refused before anything is asked, and changes
/// nothing.
#[test]
fn setup_refuses_when_an_account_exists() {
    let dir = tempfile::tempdir().unwrap();
    set_up(dir.path());
    let mut t = Script::new(&["other", "other@example.com", NEW_PASSWORD, NEW_PASSWORD]);
    let e = create(dir.path(), &mut t).unwrap_err();
    assert!(e.starts_with("An account already exists"), "{}", e);
    assert!(e.contains("openalgo-server reset --data"), "{}", e);
    assert!(t.asked.is_empty(), "{:?}", t.asked);
    assert_eq!(sign_in_outcome(dir.path(), PASSWORD), "code");
}

/// W6: both commands need the server stopped: a folder a server holds is
/// refused before anything is asked or opened.
#[test]
fn setup_and_reset_refuse_while_a_server_holds_the_folder() {
    let dir = tempfile::tempdir().unwrap();
    set_up(dir.path());
    let held = DataFolderLock::acquire(dir.path()).unwrap();
    let mut t = Script::new(&[USER, EMAIL, PASSWORD, PASSWORD]);
    let e = create(dir.path(), &mut t).unwrap_err();
    assert!(e.starts_with("An OpenAlgo server is running"), "{}", e);
    let mut t2 = Script::new(&[CONFIRM_WORD, NEW_PASSWORD, NEW_PASSWORD]);
    let e = start_fresh(dir.path(), &mut t2).unwrap_err();
    assert!(e.starts_with("An OpenAlgo server is running"), "{}", e);
    assert!(t.asked.is_empty() && t2.asked.is_empty());
    drop(held);
    assert_eq!(sign_in_outcome(dir.path(), PASSWORD), "code");
}

/// A weak password and two that differ are asked again, with the reason;
/// three misses give up and change nothing.
#[test]
fn setup_asks_again_for_a_weak_or_mismatched_password() {
    let dir = tempfile::tempdir().unwrap();
    let mut t = Script::new(&[
        "", // no name
        USER,
        "not-an-email",
        EMAIL,
        "short",
        PASSWORD,
        "Secret@124",
        PASSWORD,
        PASSWORD,
        "n",
    ]);
    create(dir.path(), &mut t).unwrap();
    assert!(
        t.told.iter().any(|m| m.contains("user name")),
        "{:?}",
        t.told
    );
    assert!(t.told.iter().any(|m| m.contains("email")), "{:?}", t.told);
    assert!(
        t.told.iter().any(|m| m.contains("8 characters")),
        "{:?}",
        t.told
    );
    assert!(
        t.told.iter().any(|m| m.contains("do not match")),
        "{:?}",
        t.told
    );

    let other = tempfile::tempdir().unwrap();
    let mut t = Script::new(&[USER, EMAIL, "weak", "weaker", "weakest"]);
    let e = create(other.path(), &mut t).unwrap_err();
    assert!(e.starts_with("Nothing was changed"), "{}", e);
    let still_empty = with_app(other.path(), "test", |ctx| {
        AuthService::needs_setup(ctx).map_err(|e| e.to_string())
    });
    assert_eq!(still_empty, Ok(true));
}

/// W6: the files setup writes keep their owner and owner-only modes.
#[cfg(any(target_os = "linux", target_os = "macos"))]
#[test]
fn setup_keeps_the_owner_and_mode_of_the_files() {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("instance");
    set_up(&data);
    // SAFETY: geteuid takes nothing and cannot fail.
    let me = unsafe { libc::geteuid() };
    let folder = std::fs::metadata(&data).unwrap();
    assert_eq!(
        (folder.uid(), folder.permissions().mode() & 0o777),
        (me, 0o700)
    );
    for name in ["openalgo.db", "logs.db"] {
        let m = std::fs::metadata(data.join(name)).unwrap();
        assert_eq!(
            (m.uid(), m.permissions().mode() & 0o777),
            (me, 0o600),
            "{}",
            name
        );
    }
}

/// W6: reset asks for the typed confirmation first; anything else changes
/// nothing, and the old password still signs in.
#[test]
fn reset_needs_the_typed_confirmation() {
    let dir = tempfile::tempdir().unwrap();
    set_up(dir.path());
    let mut t = Script::new(&["yes", NEW_PASSWORD, NEW_PASSWORD]);
    let e = start_fresh(dir.path(), &mut t).unwrap_err();
    assert_eq!(e, "Nothing was changed: RESET was not typed.");
    assert_eq!(t.asked, ["Type RESET to continue: "]);
    assert!(
        t.told[0].contains("Kept: the account trader"),
        "{:?}",
        t.told
    );
    assert_eq!(sign_in_outcome(dir.path(), PASSWORD), "code");
}

/// W6: reset with no account, or no data at all, says what to run instead.
#[test]
fn reset_refuses_a_folder_without_an_account() {
    let dir = tempfile::tempdir().unwrap();
    let mut t = Script::new(&[CONFIRM_WORD, NEW_PASSWORD, NEW_PASSWORD]);
    let e = start_fresh(&dir.path().join("missing"), &mut t).unwrap_err();
    assert!(e.starts_with("There is no OpenAlgo data in"), "{}", e);
    assert!(!dir.path().join("missing").exists());
    let empty = dir.path().join("empty");
    with_app(&empty, "test", |_| Ok(())).unwrap();
    let e = start_fresh(&empty, &mut t).unwrap_err();
    assert!(e.starts_with("There is no account in"), "{}", e);
    assert!(t.asked.is_empty());
}

/// W6: reset does what Start fresh does; answered no, two-factor sign-in
/// is off afterwards and the new password alone signs in.
#[test]
fn reset_turns_two_factor_off_unless_asked() {
    let dir = tempfile::tempdir().unwrap();
    set_up(dir.path());
    let mut t = Script::new(&[CONFIRM_WORD, NEW_PASSWORD, NEW_PASSWORD, ""]);
    let done = start_fresh(dir.path(), &mut t).unwrap();
    assert!(done.contains("Two-factor sign-in is off"), "{}", done);
    assert_eq!(t.asked.last().map(String::as_str), Some(OFFER_ASKED));
    assert_eq!(sign_in_outcome(dir.path(), PASSWORD), "refused");
    assert_eq!(sign_in_outcome(dir.path(), NEW_PASSWORD), "signed in");
}

/// W6: reset does what Start fresh does, answered yes with a new
/// authenticator set up on the terminal: the new password signs in and
/// asks for the new
/// authenticator's code, the old one no longer does, the account keeps its
/// name, the broker keys are gone and the API key is a new one.
#[test]
fn reset_starts_fresh_with_the_new_password() {
    let dir = tempfile::tempdir().unwrap();
    set_up(dir.path());
    // With saved broker keys, as a server in use is.
    let old_key = with_app(dir.path(), "test", |ctx| {
        unlock(ctx, PASSWORD)?;
        let conn = ctx.sqlite.conn().map_err(|e| e.to_string())?;
        crate::db::sqlite::credentials::save(
            &conn,
            &ctx.security,
            "zerodha",
            crate::db::sqlite::credentials::CredentialUpdate {
                api_key: Some("kiteapikey".into()),
                api_secret: Some("kitesecret".into()),
                ..Default::default()
            },
        )
        .map_err(|e| e.to_string())?;
        api_key(ctx)
    })
    .unwrap()
    .unwrap();
    assert_eq!(sign_in_outcome(dir.path(), PASSWORD), "code");

    let old_authenticator = with_app(dir.path(), "test", |ctx| {
        unlock(ctx, PASSWORD)?;
        let conn = ctx.sqlite.conn().map_err(|e| e.to_string())?;
        let row = crate::db::sqlite::user::find_first(&conn)
            .map_err(|e| e.to_string())?
            .ok_or("no account")?;
        row.totp_secret(&ctx.security)
            .map_err(|e| e.to_string())
            .map(|k| k.map(|k| k.expose().to_string()))
    })
    .unwrap();

    // A wrong code from the new authenticator changes nothing.
    let mut t = Script::new(&[CONFIRM_WORD, NEW_PASSWORD, NEW_PASSWORD, "y", "1", "2", "3"]);
    let e = start_fresh(dir.path(), &mut t).unwrap_err();
    assert!(e.starts_with("Nothing was changed"), "{}", e);
    assert_eq!(sign_in_outcome(dir.path(), PASSWORD), "code");

    let mut t = Script::new(&[CONFIRM_WORD, NEW_PASSWORD, NEW_PASSWORD, "y", CODE]);
    let done = start_fresh(dir.path(), &mut t).unwrap();
    assert!(done.contains("sign in as trader"), "{}", done);
    assert_eq!(
        t.asked,
        [
            "Type RESET to continue: ",
            "New password (not shown): ",
            "New password again: ",
            OFFER_ASKED,
            CODE_ASKED
        ]
    );
    assert_ne!(Some(t.shown_key()), old_authenticator);
    assert_eq!(sign_in_outcome(dir.path(), PASSWORD), "refused");
    assert_eq!(sign_in_outcome(dir.path(), NEW_PASSWORD), "code");
    with_app(dir.path(), "test", |ctx| {
        unlock(ctx, NEW_PASSWORD)?;
        let conn = ctx.sqlite.conn().map_err(|e| e.to_string())?;
        let broker = crate::db::sqlite::credentials::load(&conn, &ctx.security, "zerodha")
            .map_err(|e| e.to_string())?;
        // The row stays (its client id and redirect address are not
        // secret); every key in it is gone.
        assert!(
            broker.is_none_or(|c| c.api_key.expose().is_empty() && c.api_secret.is_none()),
            "the old broker keys survived"
        );
        let key = api_key(ctx)?;
        assert!(key.is_some() && key.as_deref() != Some(old_key.as_str()));
        Ok(())
    })
    .unwrap();
}
