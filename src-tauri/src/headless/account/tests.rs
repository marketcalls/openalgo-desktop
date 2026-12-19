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
        self.answers
            .pop_front()
            .ok_or_else(|| "the input ended".to_string())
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
    let mut t = Script::new(&[USER, EMAIL, PASSWORD, PASSWORD]);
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

fn api_key(ctx: &AppState) -> Result<Option<String>, String> {
    crate::services::apikey_service::ApiKeyService::current(ctx)
        .map(|k| k.map(|k| k.expose().to_string()))
        .map_err(|e| e.to_string())
}

/// W6, W3: setup asks for the name, email and the password twice (the
/// password prompts say it is not shown), creates the account with no
/// keychain, and a sign-in then opens the vault with that password; under
/// the server's rules it goes on to enroll an authenticator.
#[test]
fn setup_creates_the_account_and_the_password_opens_it() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("instance");
    let mut t = Script::new(&[USER, EMAIL, PASSWORD, PASSWORD]);
    let done = create(&data, &mut t).unwrap();
    assert!(
        done.starts_with("The account trader was created."),
        "{}",
        done
    );
    assert_eq!(
        t.asked,
        [
            "User name: ",
            "Email: ",
            "Password (not shown): ",
            "Password again: "
        ]
    );
    assert_eq!(sign_in_outcome(&data, PASSWORD), "enroll");
    assert_eq!(sign_in_outcome(&data, "Wrong@1234"), "refused");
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
    assert_eq!(sign_in_outcome(dir.path(), PASSWORD), "enroll");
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
    assert_eq!(sign_in_outcome(dir.path(), PASSWORD), "enroll");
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
    assert_eq!(sign_in_outcome(dir.path(), PASSWORD), "enroll");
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

/// W6: reset does what Start fresh does: the new password signs in (to
/// enroll an authenticator again, as two-factor sign-in starts over), the
/// old one no longer does, the account keeps its name, the broker keys are
/// gone and the API key is a new one.
#[test]
fn reset_starts_fresh_with_the_new_password() {
    let dir = tempfile::tempdir().unwrap();
    set_up(dir.path());
    // Enrolled, with saved broker keys, as a server in use is.
    let old_key = with_app(dir.path(), "test", |ctx| {
        unlock(ctx, PASSWORD)?;
        let conn = ctx.sqlite.conn().map_err(|e| e.to_string())?;
        crate::db::sqlite::user::set_two_factor(
            &conn,
            1,
            crate::db::sqlite::user::TwoFactorFlags {
                enabled: true,
                login: true,
                ..Default::default()
            },
        )
        .map_err(|e| e.to_string())?;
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

    let mut t = Script::new(&[CONFIRM_WORD, NEW_PASSWORD, NEW_PASSWORD]);
    let done = start_fresh(dir.path(), &mut t).unwrap();
    assert!(done.contains("sign in as trader"), "{}", done);
    assert_eq!(
        t.asked,
        [
            "Type RESET to continue: ",
            "New password (not shown): ",
            "New password again: "
        ]
    );
    assert_eq!(sign_in_outcome(dir.path(), PASSWORD), "refused");
    assert_eq!(sign_in_outcome(dir.path(), NEW_PASSWORD), "enroll");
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
