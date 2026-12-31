//! The saved sign-in: how it is kept, what the status shows of it, and what
//! happens to the one an earlier version made.

use super::*;
use crate::agent::chatgpt::service;
use crate::agent::chatgpt::words;

fn row(t: &TestCtx, name: &str) -> Option<String> {
    use rusqlite::OptionalExtension;
    let conn = t.ctx.sqlite.conn().unwrap();
    let sql = "SELECT ciphertext FROM ag_secret WHERE name = ?1";
    conn.query_row(sql, [name], |r| r.get(0))
        .optional()
        .unwrap()
}

#[tokio::test]
async fn the_sign_in_is_sealed_and_comes_back_whole() {
    let t = ctx();
    let issuer = Issuer::start(&t).await;
    let mut record = issuer.signed_in(&t, 3600);
    record.transferred = true;
    record.tokens.as_mut().unwrap().earliest_refresh_at = Some(1.5);
    put(&t, &record);
    assert_eq!(text(&saved(&t).unwrap()), text(&record));
    let sealed = row(&t, "oauth:chatgpt_plan").unwrap();
    for part in ["access-saved", "refresh-saved", EMAIL, SUBJECT, CLIENT] {
        assert!(!sealed.contains(part), "{part}");
    }
    // Saved again unchanged, it is not written again.
    put(&t, &record);
    assert_eq!(row(&t, "oauth:chatgpt_plan").unwrap(), sealed);
    // Without the keys it is unreadable, never "nothing saved".
    t.ctx.security.lock();
    assert!(matches!(stored(&t), Stored::Unreadable));
    assert!(!t.ctx.agent.plan().is_authorised(&t.ctx));
}

async fn status(t: &TestCtx, here: bool) -> Value {
    service::status(&t.ctx, here).await.unwrap()["data"].clone()
}

#[tokio::test]
async fn the_status_describes_the_sign_in_and_shows_none_of_it() {
    let t = ctx();
    let issuer = Issuer::start(&t).await;
    let tool = crate::edition::SERVER;
    let idle = json!({"state": "idle", "flow_id": "", "started_at": null,
                      "expires_at": null, "message": ""});
    assert_eq!(
        status(&t, true).await,
        json!({"provider": "chatgpt", "authorised": false, "signed_in": false,
               "account_saved": false, "plan_usage_allowed": false, "email": null,
               "fingerprint": null, "transferred": false, "access_token_expires_at": null,
               "access_token_expired": false, "reconnect_required": false,
               "old_sign_in_removed": false, "message": words::SIGN_IN.message,
               "direct_sign_in": true, "sign_in_tool": tool, "login": idle})
    );
    issuer.signed_in(&t, -10);
    let shown = status(&t, false).await;
    for (name, value) in [
        ("authorised", json!(true)),
        ("signed_in", json!(true)),
        ("account_saved", json!(true)),
        ("plan_usage_allowed", json!(true)),
        ("email", json!(EMAIL)),
        ("access_token_expired", json!(true)),
        ("message", json!("")),
        ("direct_sign_in", json!(false)),
    ] {
        assert_eq!(shown[name], value, "{name}");
    }
    let everything = shown.to_string();
    for secret in ["access-saved", "refresh-saved", CLIENT, SUBJECT] {
        assert!(!everything.contains(secret), "{secret}");
    }
    assert!(issuer.fake.seen().is_empty(), "no request for a status");
    issuer.plan.sign_out(&t.ctx, false).await.unwrap();
    let after = status(&t, true).await;
    assert_eq!(after["signed_in"], json!(false));
    assert_eq!(after["account_saved"], json!(true));
    assert_eq!(after["message"], words::SIGN_IN.message);
}

/// The web's `test_migrate_chatgpt_plan_sign_in.py`.
#[tokio::test]
async fn the_old_sign_in_goes_and_the_trader_is_asked_once_more() {
    let t = ctx();
    let issuer = Issuer::start(&t).await;
    let secrets = |name: &str, value: &str| {
        let conn = t.ctx.sqlite.conn().unwrap();
        crate::agent::models::secrets::set(&conn, &t.ctx.security, name, value).unwrap();
    };
    let migrate = || super::super::record::migrate(&t.ctx.sqlite.conn().unwrap()).unwrap();
    // An install that never used a plan is told nothing.
    secrets("provider:openai", "an API key of the trader's");
    migrate();
    assert_eq!(status(&t, true).await["reconnect_required"], json!(false));

    secrets("oauth:chatgpt", "{\"refresh_token\": \"from the old way\"}");
    migrate();
    assert_eq!(row(&t, "oauth:chatgpt"), None);
    assert!(row(&t, "provider:openai").is_some(), "keys stay");
    let shown = status(&t, true).await;
    assert_eq!(shown["reconnect_required"], json!(true));
    assert_eq!(shown["old_sign_in_removed"], json!(true));
    assert_eq!(shown["authorised"], json!(false));
    migrate();
    assert_eq!(status(&t, true).await["reconnect_required"], json!(true));

    // A new sign-in is the end of it, a later disconnect included.
    let page = Page::of(
        issuer
            .plan
            .start(&t.ctx, false)
            .await
            .unwrap()
            .page
            .unwrap()
            .expose(),
    );
    let mut claims = issuer.claims(&t);
    claims["nonce"] = json!(page.get("nonce"));
    let mut body = issuer.tokens(&t, "one");
    body["id_token"] = json!(issuer.signer.sign(&claims));
    issuer.answer_token(200, body);
    page.approve().await;
    assert_eq!(ended(&issuer.plan).await.state, LoginState::Authorised);
    assert_eq!(status(&t, true).await["reconnect_required"], json!(false));
    issuer.plan.sign_out(&t.ctx, false).await.unwrap();
    assert_eq!(status(&t, true).await["reconnect_required"], json!(false));
}
