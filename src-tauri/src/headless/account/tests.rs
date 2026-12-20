//! `setup` and `reset` against a real data folder opened as the server
//! opens it (no keychain, W3), with the terminal's answers scripted.

use super::*;
use crate::security::SignInFrom;
use crate::services::auth_service::LoginOutcome;
use std::collections::VecDeque;

const USER: &str = "trader";
const EMAIL: &str = "trader@example.com";
const PASSWORD: &str = "Secret@123";
const NEW_PASSWORD: &str = "Fresh@1234";
/// An answer standing for the code the authenticator shown last shows now.
const CODE: &str = "<code from the app>";
/// What the code prompt asks.
const CODE_ASKED: &str = "The 6-digit code the app shows: ";

/// Answers typed in order; what was asked and told is kept.
#[derive(Default)]
struct Script {
    answers: VecDeque<String>,
    asked: Vec<String>,
    told: Vec<String>,
}

impl Script {
    fn new(answers: &[&str]) -> Self {
        Self {
            answers: answers.iter().map(|a| a.to_string()).collect(),
            ..Default::default()
        }
    }

    fn next(&mut self, prompt: &str) -> Result<String, String> {
        self.asked.push(prompt.to_string());
        let answer = self
            .answers
            .pop_front()
            .ok_or_else(|| "the input ended".to_string())?;
        Ok(if answer == CODE {
            self.code_now()
        } else {
            answer
        })
    }

    /// The key of the authenticator shown last.
    fn shown_key(&self) -> String {
        let line = self
            .told
            .iter()
            .rev()
            .find_map(|t| t.split_once("with this key: ").map(|(_, rest)| rest))
            .expect("no authenticator was shown");
        line.lines().next().unwrap().trim().to_string()
    }

    /// The code an authenticator app with [`Self::shown_key`] shows now.
    fn code_now(&self) -> String {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs();
        totp::generate(&self.shown_key(), now).unwrap()
    }
}

impl Terminal for Script {
    fn line(&mut self, prompt: &str) -> Result<String, String> {
        self.next(prompt)
    }

    fn secret(&mut self, prompt: &str) -> Result<Secret, String> {
        self.next(prompt).map(Secret::new)
    }

    fn tell(&mut self, text: &str) {
        self.told.push(text.to_string());
    }
}

fn set_up(data: &Path) {
    let mut t = Script::new(&[USER, EMAIL, PASSWORD, PASSWORD, CODE]);
    create(data, &mut t).unwrap();
}

/// What a sign-in with `password` comes to under the server's rules, on
/// the folder opened as the server opens it.
fn sign_in_outcome(data: &Path, password: &str) -> &'static str {
    with_app(data, "test", |ctx| {
        ctx.account_rules.use_server_rules();
        Ok(
            match AuthService::verify_credentials(ctx, USER, password, SignInFrom::Elsewhere) {
                LoginOutcome::Success(..) => "signed in",
                LoginOutcome::TotpRequired(..) => "code",
                LoginOutcome::EnrollTotp(..) => "enroll",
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
fn stored_seed(data: &Path, password: &str) -> Option<String> {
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
/// password prompts say it is not shown), shows a new authenticator as a
/// QR code and as a key and takes a code from it, then creates the account
/// with no keychain and two-factor sign-in on: a sign-in opens the vault
/// with that password and asks for the code, never to enroll one.
#[test]
fn setup_creates_the_account_with_its_authenticator() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("instance");
    let mut t = Script::new(&[USER, EMAIL, PASSWORD, PASSWORD, CODE]);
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
    let mut t = Script::new(&[USER, EMAIL, PASSWORD, PASSWORD, "12345", "abcdef", "1"]);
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

/// W6: an account with no authenticator (a desktop data folder brought to
/// the server) is not refused by setup: after its password, a new
/// authenticator proven by a code is switched on. A wrong password three
/// times changes nothing. The seed stored before (which an abandoned
/// enrollment may have shown elsewhere) is never the one enrolled.
#[test]
fn setup_enrolls_the_authenticator_of_an_account_without_one() {
    let dir = tempfile::tempdir().unwrap();
    with_app(dir.path(), "test", |ctx| {
        AuthService::setup(ctx, USER, EMAIL, PASSWORD).map_err(|e| e.to_string())
    })
    .unwrap();
    assert_eq!(sign_in_outcome(dir.path(), PASSWORD), "enroll");
    let old_seed = stored_seed(dir.path(), PASSWORD).expect("a seed stored at setup");

    let mut t = Script::new(&["Wrong@1234", "Wrong@1235", "Wrong@1236"]);
    let e = create(dir.path(), &mut t).unwrap_err();
    assert!(e.starts_with("Nothing was changed"), "{}", e);
    assert_eq!(sign_in_outcome(dir.path(), PASSWORD), "enroll");

    let mut t = Script::new(&[PASSWORD, CODE]);
    let done = create(dir.path(), &mut t).unwrap();
    assert!(
        done.starts_with("Two-factor sign-in is set up for trader."),
        "{}",
        done
    );
    assert_eq!(
        t.asked,
        ["The account's password (not shown): ", CODE_ASKED]
    );
    assert_eq!(sign_in_outcome(dir.path(), PASSWORD), "code");
    let shown = t.shown_key();
    assert_ne!(shown, old_seed, "the stored seed was shown again");
    assert_eq!(stored_seed(dir.path(), PASSWORD), Some(shown));

    // Now it has one: setup refuses as for any account.
    let mut t = Script::new(&[PASSWORD, CODE]);
    let e = create(dir.path(), &mut t).unwrap_err();
    assert!(e.starts_with("An account already exists"), "{}", e);
    assert!(t.asked.is_empty());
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
        CODE,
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

/// W6: reset does what Start fresh does, with a new authenticator set up
/// on the terminal: the new password signs in and asks for the new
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
    let mut t = Script::new(&[CONFIRM_WORD, NEW_PASSWORD, NEW_PASSWORD, "1", "2", "3"]);
    let e = start_fresh(dir.path(), &mut t).unwrap_err();
    assert!(e.starts_with("Nothing was changed"), "{}", e);
    assert_eq!(sign_in_outcome(dir.path(), PASSWORD), "code");

    let mut t = Script::new(&[CONFIRM_WORD, NEW_PASSWORD, NEW_PASSWORD, CODE]);
    let done = start_fresh(dir.path(), &mut t).unwrap();
    assert!(done.contains("sign in as trader"), "{}", done);
    assert_eq!(
        t.asked,
        [
            "Type RESET to continue: ",
            "New password (not shown): ",
            "New password again: ",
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
