//! The tokens in use: what a request sends, renewal, and disconnecting.

use super::*;
use crate::agent::chatgpt::custody::SignOut;
use crate::agent::chatgpt::words;

/// Everything that ends a refresh token for good.
const ENDED: [&str; 6] = [
    "invalid_grant",
    "invalid_refresh_token",
    "token_expired",
    "refresh_token_expired",
    "refresh_token_invalidated",
    "refresh_token_reused",
];

async fn access(t: &TestCtx, issuer: &Issuer) -> Result<String, &'static str> {
    let access = issuer.plan.custody.access(&t.ctx).await;
    access
        .map(|a| a.expose().to_string())
        .map_err(|r| r.message)
}

#[tokio::test]
async fn a_token_with_a_minute_left_is_sent_as_it_is() {
    let t = ctx();
    let issuer = Issuer::start(&t).await;
    issuer.signed_in(&t, 61);
    assert_eq!(access(&t, &issuer).await.unwrap(), "access-saved");
    assert!(issuer.fake.seen().is_empty(), "no renewal");
}

#[tokio::test]
async fn a_token_about_to_expire_is_renewed_and_the_next_one_kept() {
    let t = ctx();
    let issuer = Issuer::start(&t).await;
    let before = issuer.signed_in(&t, 59);
    issuer.answer_token(200, issuer.tokens(&t, "new"));
    assert_eq!(access(&t, &issuer).await.unwrap(), "access-new");
    let posts = issuer.token_posts();
    assert_eq!(posts.len(), 1);
    let resource = issuer.fake.url("/v1");
    let sent: Vec<(&str, &str)> = ["grant_type", "client_id", "refresh_token", "resource"]
        .into_iter()
        .map(|name| (name, posts[0][name].as_str()))
        .collect();
    assert_eq!(
        sent,
        [
            ("grant_type", "refresh_token"),
            ("client_id", CLIENT),
            ("refresh_token", "refresh-saved"),
            ("resource", resource.as_str()),
        ]
    );
    let after = saved(&t).unwrap();
    assert_eq!(after.owner(), before.owner());
    assert_eq!(after.tokens.unwrap().refresh.expose(), "refresh-new");
    // The renewed token is the one sent from now on.
    assert_eq!(access(&t, &issuer).await.unwrap(), "access-new");
    assert_eq!(issuer.token_posts().len(), 1);
}

/// Each refresh token works once, so two renewals at once would end the
/// sign-in.
#[tokio::test]
async fn requests_at_the_same_moment_share_one_renewal() {
    let t = ctx();
    let issuer = Issuer::start(&t).await;
    issuer.signed_in(&t, -10);
    issuer.answer_token(200, issuer.tokens(&t, "new"));
    let all = futures_util::future::join_all((0..8).map(|_| access(&t, &issuer))).await;
    assert!(
        all.iter().all(|a| a.as_deref() == Ok("access-new")),
        "{all:?}"
    );
    assert_eq!(issuer.token_posts().len(), 1);
}

/// A turn the trader stops drops the request that asked for the renewal;
/// the token OpenAI sends back is kept all the same.
#[tokio::test]
async fn a_renewal_outlives_the_request_that_asked_for_it() {
    let t = ctx();
    let issuer = Issuer::start(&t).await;
    issuer.signed_in(&t, -10);
    let slow = Answer::json(200, issuer.tokens(&t, "new")).after(Duration::from_millis(200));
    issuer.fake.script(TOKEN, vec![slow]);
    let (plan, app) = (issuer.plan.clone(), t.ctx.clone());
    let turn = tokio::spawn(async move { plan.custody.access(&app).await.is_ok() });
    until("the renewal", || !issuer.fake.seen_at(TOKEN).is_empty()).await;
    turn.abort();
    assert!(turn.await.unwrap_err().is_cancelled());
    until("the renewed sign-in to be saved", || {
        saved(&t).is_some_and(|r| r.tokens.unwrap().refresh.expose() == "refresh-new")
    })
    .await;
    assert_eq!(access(&t, &issuer).await.unwrap(), "access-new");
    assert_eq!(issuer.token_posts().len(), 1);
}

#[tokio::test]
async fn a_refresh_token_openai_ended_asks_for_a_new_sign_in() {
    let t = ctx();
    let issuer = Issuer::start(&t).await;
    for code in ENDED {
        let before = issuer.signed_in(&t, -10);
        // OpenAI writes the code as text or inside an object.
        let error = if code.len() % 2 == 0 {
            json!(code)
        } else {
            json!({ "code": code })
        };
        issuer.answer_token(400, json!({ "error": error }));
        let refused = access(&t, &issuer).await.unwrap_err();
        assert_eq!(refused, words::SIGN_IN_AGAIN.message, "{code}");
        let after = saved(&t).unwrap();
        assert!(after.tokens.is_none(), "{code}");
        assert_eq!(after.owner(), before.owner(), "the account is kept");
        assert_eq!(
            t.ctx.agent.plan().ensure_ready(&t.ctx),
            Err(words::SIGN_IN.message.to_string())
        );
    }
}

#[tokio::test]
async fn a_passing_failure_keeps_the_sign_in() {
    let t = ctx();
    let issuer = Issuer::start(&t).await;
    let before = text(&issuer.signed_in(&t, -10));
    for (status, code, words) in [
        (503, "server_error", words::RENEW_LATER),
        (500, "x", words::RENEW_LATER),
        (429, "slow_down", words::RENEW_LATER),
        (401, "invalid_client", words::REGISTRATION_REFUSED),
        (302, "", words::RENEW_LATER),
    ] {
        issuer.answer_token(status, json!({ "error": code }));
        assert_eq!(
            access(&t, &issuer).await.unwrap_err(),
            words.message,
            "{status}"
        );
        assert_eq!(text(&saved(&t).unwrap()), before, "{status}");
    }
    let spent = issuer.token_posts().len();
    // Without the keys the answer could not be checked: nothing is spent.
    issuer.fake.script(KEYS, vec![Answer::json(503, json!({}))]);
    let refused = access(&t, &issuer).await.unwrap_err();
    assert_eq!(refused, words::KEYS_UNAVAILABLE.message);
    assert_eq!(issuer.token_posts().len(), spent);
    // And with nobody to ask at all.
    let nobody = crate::agent::outbound::fake::closed_port().await;
    let plan = ChatGptPlan::at(Endpoints::local(nobody), Duration::from_secs(1));
    let refused = plan.sign_in.custody.access(&t.ctx).await.unwrap_err();
    assert_eq!(refused, words::UNREACHABLE);
    assert_eq!(text(&saved(&t).unwrap()), before);
}

#[tokio::test]
async fn a_renewal_that_is_not_the_same_accounts_is_dropped() {
    let t = ctx();
    let issuer = Issuer::start(&t).await;
    let mut other = issuer.claims(&t);
    other["sub"] = json!("user-2");
    let rogue = Signer::new("key-1").sign(&issuer.claims(&t));
    for (name, value) in [
        ("id_token", json!(issuer.signer.sign(&other))),
        ("id_token", json!(rogue)),
        ("refresh_token", Value::Null),
        ("token_type", json!("mac")),
        ("expires_in", json!(0)),
        ("access_token", json!("")),
    ] {
        issuer.signed_in(&t, -10);
        let mut body = issuer.tokens(&t, "new");
        body[name] = value;
        issuer.answer_token(200, body);
        let refused = access(&t, &issuer).await.unwrap_err();
        assert_eq!(refused, words::RENEW_UNVERIFIED.message, "{name}");
        assert!(saved(&t).unwrap().tokens.is_none(), "{name}");
    }
}

#[tokio::test]
async fn a_renewal_without_an_id_token_keeps_the_verified_one() {
    let t = ctx();
    let issuer = Issuer::start(&t).await;
    let before = issuer.signed_in(&t, -10).tokens.unwrap();
    let mut body = issuer.tokens(&t, "new");
    for name in ["id_token", "scope"] {
        body.as_object_mut().unwrap().remove(name);
    }
    issuer.answer_token(200, body);
    assert_eq!(access(&t, &issuer).await.unwrap(), "access-new");
    let after = saved(&t).unwrap().tokens.unwrap();
    assert!(after.id == before.id);
    assert_eq!(after.scopes, before.scopes);
}

#[tokio::test]
async fn openais_earliest_time_for_a_renewal_is_kept_and_honoured() {
    let t = ctx();
    let issuer = Issuer::start(&t).await;
    issuer.signed_in(&t, -10);
    let later = (now(&t) + 300) as f64;
    let mut body = issuer.tokens(&t, "new");
    body["earliest_refresh_at"] = json!(later);
    body["expires_in"] = json!(30);
    issuer.answer_token(200, body);
    assert_eq!(access(&t, &issuer).await.unwrap(), "access-new");
    let kept = saved(&t).unwrap().tokens.unwrap().earliest_refresh_at;
    assert_eq!(kept, Some(later));
    // 30 s left and no renewal allowed yet: the token still works.
    assert_eq!(access(&t, &issuer).await.unwrap(), "access-new");
    t.clock.advance(chrono::Duration::seconds(40));
    let refused = access(&t, &issuer).await.unwrap_err();
    assert_eq!(refused, words::RENEW_NOT_YET.message);
    assert_eq!(issuer.token_posts().len(), 1);
}

#[tokio::test]
async fn a_renewal_that_cannot_be_saved_never_presents_the_spent_token_again() {
    let t = ctx();
    let issuer = Issuer::start(&t).await;
    issuer.signed_in(&t, -10);
    issuer.answer_token(200, issuer.tokens(&t, "new"));
    refuse_saves(&t);
    assert_eq!(access(&t, &issuer).await.unwrap(), "access-new");
    assert_eq!(access(&t, &issuer).await.unwrap(), "access-new");
    assert_eq!(issuer.token_posts().len(), 1);
    // The keys lock: nothing of the sign-in stays in memory.
    t.ctx.security.lock();
    t.ctx.agent.stop_all();
    assert!(!t.ctx.agent.plan().is_authorised(&t.ctx));
}

/// The app signs out while OpenAI is answering a renewal, and a new account
/// is set up: the old sign-in is not written into it.
#[tokio::test]
async fn a_renewal_never_crosses_into_another_login() {
    let t = ctx();
    let issuer = Issuer::start(&t).await;
    issuer.signed_in(&t, -10);
    let slow = Answer::json(200, issuer.tokens(&t, "new")).after(Duration::from_millis(200));
    issuer.fake.script(TOKEN, vec![slow]);
    let (plan, app) = (issuer.plan.clone(), t.ctx.clone());
    let turn = tokio::spawn(async move { plan.custody.access(&app).await });
    until("the renewal", || !issuer.fake.seen_at(TOKEN).is_empty()).await;
    crate::services::auth_service::AuthService::reset_account_everywhere(&t.ctx)
        .await
        .unwrap();
    t.ctx.security.install(&Unlocked::random().unwrap());
    let _ = turn.await.unwrap();
    assert!(matches!(stored(&t), Stored::Nothing));
    let known = issuer.plan.custody.stored(&t.ctx).unwrap();
    assert!(matches!(known, Stored::Nothing));
}

#[tokio::test]
async fn without_a_usable_sign_in_nothing_is_sent() {
    let t = ctx();
    let issuer = Issuer::start(&t).await;
    assert_eq!(
        access(&t, &issuer).await.unwrap_err(),
        words::SIGN_IN.message
    );
    let conn = t.ctx.sqlite.conn().unwrap();
    let name = "oauth:chatgpt_plan";
    crate::agent::models::secrets::set(&conn, &t.ctx.security, name, "not a sign-in").unwrap();
    drop(conn);
    let refused = access(&t, &issuer).await.unwrap_err();
    assert_eq!(refused, words::UNREADABLE.message);
    assert!(issuer.fake.seen().is_empty());
}

fn done(removed: bool, revoked: bool, transferred: bool, message: &'static str) -> SignOut {
    SignOut {
        removed,
        revoked,
        transferred,
        message,
    }
}

#[tokio::test]
async fn disconnecting_ends_the_refresh_token_at_openai_and_keeps_the_account() {
    let t = ctx();
    let issuer = Issuer::start(&t).await;
    let before = issuer.signed_in(&t, 3600);
    let out = issuer.plan.sign_out(&t.ctx, false).await.unwrap();
    assert_eq!(out, done(true, true, false, words::REVOKED));
    let sent = pairs(&issuer.fake.seen_at(REVOKE)[0].text());
    assert_eq!(sent["token"], "refresh-saved");
    assert_eq!(sent["token_type_hint"], "refresh_token");
    assert_eq!(sent["client_id"], CLIENT);
    let after = saved(&t).unwrap();
    assert!(after.tokens.is_none());
    assert_eq!(after.owner(), before.owner());
    assert_eq!(after.host_id, before.host_id);
    // Nothing more to disconnect; the account goes when asked.
    let again = issuer.plan.sign_out(&t.ctx, false).await.unwrap();
    assert_eq!(again, done(false, true, false, words::NOTHING_CONNECTED));
    let account = issuer.plan.sign_out(&t.ctx, true).await.unwrap();
    assert_eq!(account, done(true, true, false, words::ACCOUNT_REMOVED));
    assert!(matches!(stored(&t), Stored::Nothing));
    let nothing = issuer.plan.sign_out(&t.ctx, true).await.unwrap();
    assert_eq!(nothing, done(false, true, false, words::NOTHING_CONNECTED));
    assert_eq!(issuer.fake.seen_at(REVOKE).len(), 1);
}

#[tokio::test]
async fn the_tokens_go_even_when_openai_does_not_confirm() {
    let t = ctx();
    let issuer = Issuer::start(&t).await;
    for (answers, asked, confirmed) in [
        (vec![500, 200], 2, true),
        (vec![500, 503], 2, false),
        (vec![400], 1, false),
    ] {
        issuer.signed_in(&t, 3600);
        let before = issuer.fake.seen_at(REVOKE).len();
        let script = answers.iter().map(|s| Answer::json(*s, json!({})));
        issuer.fake.script(REVOKE, script.collect());
        let out = issuer.plan.sign_out(&t.ctx, false).await.unwrap();
        assert_eq!(out.revoked, confirmed, "{answers:?}");
        assert_eq!(issuer.fake.seen_at(REVOKE).len() - before, asked);
        assert!(saved(&t).unwrap().tokens.is_none(), "{answers:?}");
        if !confirmed {
            assert_eq!(out.message, words::NOT_REVOKED);
        }
    }
}

/// The address to revoke at comes from a page; the token goes only to
/// OpenAI's own origin.
#[tokio::test]
async fn a_revocation_address_elsewhere_gets_nothing() {
    let t = ctx();
    let issuer = Issuer::start(&t).await;
    let elsewhere = FakeServer::start().await;
    elsewhere.script("/revoke", vec![Answer::json(200, json!({}))]);
    let own = issuer.fake.url("");
    for configuration in [
        json!({"issuer": own, "revocation_endpoint": elsewhere.url("/revoke")}),
        json!({"issuer": elsewhere.url(""), "revocation_endpoint": issuer.fake.url(REVOKE)}),
        json!({"issuer": own, "revocation_endpoint": "/revoke"}),
        json!({ "issuer": own }),
    ] {
        issuer.signed_in(&t, 3600);
        let answer = Answer::json(200, configuration.clone());
        issuer.fake.script(CONFIGURATION, vec![answer]);
        let out = issuer.plan.sign_out(&t.ctx, false).await.unwrap();
        assert_eq!(
            out,
            done(true, false, false, words::NOT_REVOKED),
            "{configuration}"
        );
    }
    assert!(elsewhere.seen().is_empty());
    assert!(issuer.fake.seen_at(REVOKE).is_empty());
}

#[tokio::test]
async fn a_sign_in_from_another_computer_says_where_to_end_it() {
    let t = ctx();
    let issuer = Issuer::start(&t).await;
    let record = issuer.signed_in(&t, 3600);
    put(
        &t,
        &Record {
            transferred: true,
            ..record
        },
    );
    let out = issuer.plan.sign_out(&t.ctx, false).await.unwrap();
    assert_eq!(out, done(true, false, true, words::TRANSFERRED));
    assert!(issuer.fake.seen().is_empty());
    assert!(saved(&t).unwrap().tokens.is_none());
}

#[tokio::test]
async fn a_disconnect_that_cannot_be_saved_says_so() {
    let t = ctx();
    let issuer = Issuer::start(&t).await;
    issuer.signed_in(&t, 3600);
    refuse_saves(&t);
    let refused = issuer.plan.sign_out(&t.ctx, false).await.unwrap_err();
    assert_eq!(refused, words::SAVE_FAILED);
}
