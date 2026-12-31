//! A sign-in made on another computer: the import code, what an upload may
//! say, and how it is checked before it is kept.

use super::*;
use crate::agent::chatgpt::transfer::{ImportCode, Upload};
use crate::agent::chatgpt::words::{self, Refused};
use chrono::{TimeZone, Utc};

#[test]
fn a_code_works_once_for_ten_minutes_and_a_wrong_one_spends_nothing() {
    let codes = ImportCode::default();
    let at = Utc.timestamp_opt(1_800_000_000, 0).unwrap();
    let minutes = |n| at + chrono::Duration::minutes(n);
    assert!(!codes.claim("ABCDE-ABCDE-ABCDE-ABCDE", at), "none was made");
    let (code, expires_at) = codes.issue(at);
    assert_eq!(expires_at, minutes(10));
    let groups: Vec<&str> = code.expose().split('-').collect();
    assert_eq!(groups.iter().map(|g| g.len()).collect::<Vec<_>>(), [5; 4]);
    assert!(!code.expose().contains(['0', 'O', '1', 'I']));
    for wrong in ["", "ABCDE-ABCDE-ABCDE-ABCDE", "x", &"A".repeat(500)] {
        assert!(!codes.claim(wrong, at), "{wrong:.30}");
    }
    let typed = format!(" {} ", code.expose().to_lowercase().replace('-', " "));
    assert!(codes.claim(&typed, minutes(9)), "as a person types it");
    assert!(!codes.claim(code.expose(), at), "once");
    let (late, _) = codes.issue(at);
    assert!(!codes.claim(late.expose(), minutes(10)));
    let (first, _) = codes.issue(at);
    let (second, _) = codes.issue(at);
    assert!(!codes.claim(first.expose(), at), "replaced");
    assert!(codes.claim(second.expose(), at));
    let (dropped, _) = codes.issue(at);
    codes.drop_code();
    assert!(!codes.claim(dropped.expose(), at), "the app signed out");
}

/// The file the sign-in tool uploads, `ago` seconds after it was made.
fn file(t: &TestCtx, issuer: &Issuer, ago: i64) -> Value {
    let made = now(t) - ago;
    let mut claims = issuer.claims(t);
    claims["iat"] = json!(made);
    claims["exp"] = json!(made + 3600);
    json!({
        "issuer": issuer.fake.url(""),
        "client_id": CLIENT,
        "subject": SUBJECT,
        "token_type": "Bearer",
        "access_token": "access-file",
        "refresh_token": "refresh-file",
        "id_token": issuer.signer.sign(&claims),
        "scopes": ALL_SCOPES.split(' ').collect::<Vec<_>>(),
        "expires_at": made + 3600,
    })
}

async fn import(t: &TestCtx, issuer: &Issuer, file: &Value) -> Result<(), Refused> {
    let upload = Upload::parse(file.as_object().unwrap(), &issuer.fake.url(""))?;
    issuer.plan.import(&t.ctx, upload).await
}

#[tokio::test]
async fn a_verified_upload_is_kept_under_this_installs_own_name() {
    let t = ctx();
    let issuer = Issuer::start(&t).await;
    import(&t, &issuer, &file(&t, &issuer, 600)).await.unwrap();
    let record = saved(&t).unwrap();
    assert!(record.transferred);
    assert_eq!(record.subject, SUBJECT);
    assert_eq!(record.email.as_deref(), Some(EMAIL), "from the ID token");
    assert!(record.host_id.starts_with("urn:uuid:"));
    let tokens = record.tokens.unwrap();
    assert_eq!(tokens.refresh.expose(), "refresh-file");
    assert_eq!(tokens.expires_at as i64, now(&t) + 3000);
    assert!(issuer.token_posts().is_empty(), "a live one is not renewed");
}

/// The tool's other way to say when the token ends, and to name scopes.
#[tokio::test]
async fn a_lifetime_and_a_saved_time_are_read_too() {
    let t = ctx();
    let issuer = Issuer::start(&t).await;
    let mut file = file(&t, &issuer, 0);
    let fields = file.as_object_mut().unwrap();
    for name in ["expires_at", "scopes", "issuer", "subject", "token_type"] {
        fields.remove(name);
    }
    file["scope"] = json!(ALL_SCOPES);
    file["expires_in"] = json!(1800);
    file["saved_at"] = json!(t.ctx.now().format("%Y-%m-%dT%H:%M:%SZ").to_string());
    import(&t, &issuer, &file).await.unwrap();
    let tokens = saved(&t).unwrap().tokens.unwrap();
    assert_eq!(tokens.expires_at as i64, now(&t) + 1800);
}

#[tokio::test]
async fn an_upload_that_does_not_hold_up_is_refused_and_nothing_kept() {
    let t = ctx();
    let issuer = Issuer::start(&t).await;
    let forged = Signer::new("key-1").sign(&issuer.claims(&t));
    let mut audience = issuer.claims(&t);
    audience["aud"] = json!("app_someone_else");
    let audience = issuer.signer.sign(&audience);
    let no_plan: Vec<&str> = NO_PLAN.split(' ').collect();
    for (name, value, words) in [
        (
            "client_id",
            json!("dynamic_agent_client"),
            words::IMPORT_INVALID,
        ),
        ("client_id", Value::Null, words::IMPORT_INVALID),
        ("access_token", Value::Null, words::IMPORT_INVALID),
        ("refresh_token", Value::Null, words::IMPORT_INVALID),
        ("refresh_token", json!(["x"]), words::IMPORT_INVALID),
        ("id_token", Value::Null, words::IMPORT_INVALID),
        ("id_token", json!("x".repeat(70_000)), words::IMPORT_INVALID),
        (
            "issuer",
            json!("https://auth.example.com"),
            words::IMPORT_INVALID,
        ),
        ("token_type", json!("mac"), words::IMPORT_INVALID),
        ("scopes", json!([1]), words::IMPORT_INVALID),
        ("scopes", json!(no_plan), words::IMPORT_NO_PLAN),
        ("subject", json!(7), words::IMPORT_INVALID),
        ("subject", json!("user-9"), words::UNVERIFIED),
        ("id_token", json!(forged), words::UNVERIFIED),
        ("id_token", json!(audience), words::UNVERIFIED),
    ] {
        let mut file = file(&t, &issuer, 0);
        file[name] = value;
        assert_eq!(import(&t, &issuer, &file).await, Err(words), "{name}");
        assert!(saved(&t).is_none(), "{name}");
    }
}

#[tokio::test]
async fn an_upload_of_another_account_never_replaces_the_saved_one() {
    let t = ctx();
    let issuer = Issuer::start(&t).await;
    let record = issuer.signed_in(&t, 3600);
    put(
        &t,
        &Record {
            subject: "user-2".into(),
            ..record
        },
    );
    let before = text(&saved(&t).unwrap());
    let refused = import(&t, &issuer, &file(&t, &issuer, 0)).await;
    assert_eq!(refused, Err(words::DIFFERENT_ACCOUNT));
    assert_eq!(text(&saved(&t).unwrap()), before);
}

/// An expired ID token proves the account but not that its refresh token
/// still lives, so that one is used before the sign-in is kept.
#[tokio::test]
async fn a_late_upload_is_renewed_before_it_is_kept() {
    let t = ctx();
    let issuer = Issuer::start(&t).await;
    let late = file(&t, &issuer, 2 * 3600);
    issuer.answer_token(200, issuer.tokens(&t, "new"));
    import(&t, &issuer, &late).await.unwrap();
    assert_eq!(issuer.token_posts()[0]["refresh_token"], "refresh-file");
    let record = saved(&t).unwrap();
    assert!(record.transferred);
    assert_eq!(record.tokens.unwrap().refresh.expose(), "refresh-new");
    issuer.plan.sign_out(&t.ctx, true).await.unwrap();

    let mut other = issuer.claims(&t);
    other["sub"] = json!("user-2");
    let mut another_account = issuer.tokens(&t, "new");
    another_account["id_token"] = json!(issuer.signer.sign(&other));
    let mut no_plan = issuer.tokens(&t, "new");
    no_plan["scope"] = json!(NO_PLAN);
    let error = |code: &str| json!({ "error": code });
    for (status, body, words) in [
        (400, error("invalid_grant"), words::IMPORT_ENDED),
        (400, error("refresh_token_reused"), words::IMPORT_ENDED),
        (401, error("invalid_client"), words::IMPORT_ENDED),
        (503, error("server_error"), words::IMPORT_CHECK_LATER),
        (200, another_account, words::UNVERIFIED),
        (200, no_plan, words::IMPORT_NO_PLAN),
    ] {
        issuer.answer_token(status, body);
        assert_eq!(import(&t, &issuer, &late).await, Err(words), "{status}");
        assert!(saved(&t).is_none(), "{status}");
    }
    // Older than a refresh token lives: not even tried.
    let asked = issuer.token_posts().len();
    let old = file(&t, &issuer, 31 * 86_400);
    assert_eq!(import(&t, &issuer, &old).await, Err(words::IMPORT_ENDED));
    assert_eq!(issuer.token_posts().len(), asked);
}

#[test]
fn only_a_failure_that_may_pass_is_worth_the_same_upload_again() {
    for refused in [
        words::RENEW_LATER,
        words::KEYS_UNAVAILABLE,
        words::UNREACHABLE,
        words::IMPORT_CHECK_LATER,
        words::SAVE_FAILED,
    ] {
        assert!(refused.transient, "{}", refused.message);
    }
    for refused in [
        words::SIGN_IN_AGAIN,
        words::UNVERIFIED,
        words::IMPORT_INVALID,
    ] {
        assert!(!refused.transient, "{}", refused.message);
    }
}
