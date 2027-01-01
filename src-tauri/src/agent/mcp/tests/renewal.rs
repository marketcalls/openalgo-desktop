//! The access a signed-in connector sends: renewed in time and once, never
//! twice with one refresh token, gone with a sign-out, and bound to the
//! connector and address it was given for (the web's `test_mcp_oauth_tokens`
//! cases, openalgo#2691).

use super::action::{approve, asked, note, sent};
use super::desk::{acme, object, OTHER_URL};
use super::permissions::{agent_tool, turn};
use super::service::{gives, signing, token, Signing};
use super::toolkit::payload;
use crate::agent::chatgpt::custody::Began;
use crate::agent::contract::frames::Frame;
use crate::agent::mcp::errors::{Kind, McpError};
use crate::agent::mcp::headers::Credentials;
use crate::agent::mcp::oauth::record::{self, Stored, Tokens};
use crate::agent::mcp::oauth::tokens;
use crate::agent::mcp::store::{self, AuthMethod, Edit, Proven, Tested};
use crate::agent::mcp::{adding, manage};
use crate::agent::outbound::fake::Answer;
use crate::security::Secret;
use crate::services::tunnel::fake::capture_logs;
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::Duration;

/// Signed in, and the service about to give what `next` says.
async fn held(next: Vec<Answer>) -> Signing {
    let s = signing().await;
    s.signed_in().await;
    s.http.script("/token", next);
    s
}

async fn access(s: &Signing) -> Result<Secret, McpError> {
    let spec = s.d.connector("acme").spec;
    tokens::access(&s.d.t.ctx, &spec).await
}

async fn access_text(s: &Signing) -> String {
    access(s).await.unwrap().expose().to_string()
}

/// What the connector's server is asked for, as the Agent's tools ask it.
async fn lists(s: &Signing) -> Result<usize, McpError> {
    let app = &s.d.t.ctx;
    let spec = s.d.connector("acme").spec;
    let list = |client: Arc<crate::agent::mcp::client::McpClient>, sent: Arc<Credentials>| async move {
        client.list(&sent, true).await
    };
    let listed = app.agent.mcp().ask(app, &spec, list).await?;
    Ok(listed.told().count())
}

fn later(s: &Signing, seconds: i64) {
    s.d.t.clock.advance(chrono::Duration::seconds(seconds));
}

fn saved(s: &Signing) -> Option<record::Record> {
    let app = &s.d.t.ctx;
    let conn = app.sqlite.conn().unwrap();
    record::load(&conn, &app.security, "acme", &s.url()).record()
}

/// How often a refresh token was sent, by which.
fn renewals(s: &Signing) -> Vec<String> {
    let forms = s.forms("/token").into_iter();
    forms
        .filter_map(|mut f| f.remove("refresh_token"))
        .collect()
}

async fn until_asked(s: &Signing, requests: usize) {
    let all = async {
        while s.http.seen_at("/token").len() < requests {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(10), all)
        .await
        .unwrap();
}

/// However many need it, one renewal runs, and its token is kept.
#[tokio::test]
async fn access_about_to_end_is_renewed_once_for_everybody() {
    let s = held(vec![
        gives(2, 3600).after(Duration::from_millis(150)),
        gives(3, 3600),
    ])
    .await;
    assert_eq!(access_text(&s).await, token("access", 1));
    assert!(renewals(&s).is_empty(), "good for an hour");
    later(&s, 3600 - 60);
    let all = futures_util::future::join_all((0..8).map(|_| access_text(&s))).await;
    assert!(all.iter().all(|a| *a == token("access", 2)), "{:?}", all);
    assert_eq!(renewals(&s), [token("refresh", 1)]);
    let form = &s.forms("/token")[1];
    assert_eq!(
        (&form["grant_type"], &form["resource"]),
        (&"refresh_token".to_string(), &s.url())
    );
    let now = saved(&s).unwrap();
    let kept = now.tokens.as_ref().unwrap();
    assert_eq!(kept.refresh.as_ref().unwrap().expose(), token("refresh", 2));
    assert!(now.spent.is_none() && s.state() == "signed_in");
}

/// The mark is saved before the token leaves, so a token that may have been
/// used is not sent again, whatever happened in between.
#[tokio::test]
async fn a_refresh_token_is_marked_before_it_is_sent() {
    let s = held(vec![gives(2, 3600).after(Duration::from_millis(400))]).await;
    later(&s, 3600);
    let marked = async {
        until_asked(&s, 2).await;
        saved(&s).unwrap().spent
    };
    let (given, marked) = tokio::join!(access_text(&s), marked);
    assert_eq!(given, token("access", 2));
    assert_eq!(
        marked,
        Some(record::digest(&Secret::new(token("refresh", 1))))
    );
}

#[tokio::test]
async fn a_renewal_without_an_answer_is_not_repeated() {
    let s = held(vec![Answer::none()]).await;
    later(&s, 3600 - 60);
    assert_eq!(
        access_text(&s).await,
        token("access", 1),
        "good for a minute"
    );
    assert_eq!(access_text(&s).await, token("access", 1));
    later(&s, 120);
    let over = access(&s).await.unwrap_err();
    assert_eq!(over.kind, Kind::SignIn { expired: true });
    assert_eq!(renewals(&s), [token("refresh", 1)], "one time");
    let shown = s.d.shown("acme")["sign_in"].clone();
    assert_eq!(
        (&shown["state"], &shown["reason"]),
        (&json!("expired"), &json!("no_renewal"))
    );
    assert!(shown["ended_at"].is_string());
}

/// A service that is busy or failing has not used it.
#[tokio::test]
async fn a_busy_service_is_asked_again_later() {
    for status in [429, 500, 503] {
        let s = held(vec![Answer::json(status, json!({})), gives(2, 3600)]).await;
        later(&s, 3600);
        let wait = access(&s).await.unwrap_err();
        assert_eq!(wait.kind, Kind::Unavailable, "{}", status);
        assert_eq!(s.state(), "signed_in");
        assert_eq!(access_text(&s).await, token("access", 2));
        assert_eq!(renewals(&s), [token("refresh", 1), token("refresh", 1)]);
    }
}

#[tokio::test]
async fn a_refused_renewal_ends_the_sign_in() {
    let no = json!({"error": "invalid_grant", "error_description": "words of the service"});
    let s = held(vec![Answer::json(400, no)]).await;
    later(&s, 3600);
    for _ in 0..2 {
        let over = access(&s).await.unwrap_err();
        assert_eq!(over.kind, Kind::SignIn { expired: true });
        assert!(!over.message.contains("words of the service"));
    }
    assert_eq!(renewals(&s).len(), 1);
    let now = saved(&s).unwrap();
    assert!(now.tokens.is_none(), "its tokens are gone");
}

/// Signed out while the service was answering: what it gave is ended there
/// and kept nowhere.
#[tokio::test]
async fn a_sign_out_during_a_renewal_wins() {
    let s = held(vec![gives(2, 3600).after(Duration::from_millis(300))]).await;
    later(&s, 3600);
    let app = &s.d.t.ctx;
    let spec = s.d.connector("acme").spec;
    let out = async {
        until_asked(&s, 2).await;
        tokens::sign_out(app, &spec).await.unwrap();
    };
    let (given, ()) = tokio::join!(access(&s), out);
    assert!(given.is_err());
    assert!(s.d.sealed().is_empty());
    let ended: Vec<String> = s
        .forms("/revoke")
        .iter()
        .map(|f| f["token"].clone())
        .collect();
    assert_eq!(ended, [token("refresh", 1), token("refresh", 2)]);
    assert_eq!(s.state(), "needs_sign_in");
    assert!(renewals(&s).len() == 1 && app.agent.mcp().renewals().is_idle());
}

/// "Acme" moved to another address, with a sign-in made there whose access is
/// about to end as well.
fn moved(s: &Signing, to: &str) -> Edit {
    let row = s.d.connector("acme").row.unwrap();
    let mut made = saved(s).unwrap();
    made.url = to.to_string();
    made.tokens = Some(Tokens {
        access: token("access", 8).into(),
        refresh: Some(token("refresh", 8).into()),
        ..made.tokens.unwrap()
    });
    Edit {
        version: row.version(),
        title: row.title,
        url: made.url.clone(),
        description: row.description,
        use_for: row.use_for,
        headers: Vec::new(),
        auth: Some((AuthMethod::Browser, Some(made))),
        proven: Some(Proven {
            tested: Tested {
                ok: true,
                ..Tested::default()
            },
            enabled: true,
        }),
    }
}

/// The trader moves the connector and signs in there while the access of the
/// old address is being renewed. The renewal ends with what was there before
/// it, good for another minute: it is not for the new server, and not used at
/// the old one any more either.
#[tokio::test]
async fn a_renewal_is_shared_by_one_sign_in_only() {
    let slow = Answer::none().after(Duration::from_millis(600));
    let s = held(vec![slow, gives(3, 3600)]).await;
    later(&s, 3600 - 60);
    let app = &s.d.t.ctx;
    let (before, other) = (s.d.connector("acme").spec, s.http.url("/other"));
    let moving = async {
        until_asked(&s, 2).await;
        store::update(app, Began::now(app), "acme", &moved(&s, &other)).unwrap();
        *s.takes.lock() = token("access", 3);
        lists(&s).await
    };
    let (old, listed) = tokio::join!(tokens::access(app, &before), moving);
    assert!(listed.unwrap() > 0);
    assert_eq!(renewals(&s), [token("refresh", 1), token("refresh", 8)]);
    let seen = s.d.server.seen.lock();
    let sent: Vec<&str> = seen
        .iter()
        .filter(|r| r.url == other)
        .map(|r| r.headers["Authorization"].as_str())
        .collect();
    let expected = format!("Bearer {}", token("access", 3));
    assert!(
        !sent.is_empty() && sent.iter().all(|a| *a == expected),
        "{:?}",
        sent
    );
    assert_eq!(old.unwrap_err().kind, Kind::Changed);
}

/// Access that is good for another minute is not used after a sign-out.
#[tokio::test]
async fn what_is_left_of_the_access_ends_with_a_sign_out() {
    let s = held(vec![Answer::none().after(Duration::from_millis(300))]).await;
    later(&s, 3600 - 60);
    let (app, spec) = (&s.d.t.ctx, s.d.connector("acme").spec);
    let out = async {
        until_asked(&s, 2).await;
        tokens::sign_out(app, &spec).await.unwrap();
    };
    let (given, ()) = tokio::join!(tokens::access(app, &spec), out);
    assert_eq!(given.unwrap_err().kind, Kind::Changed);
}

/// A renewal the database does not take is good for this one time, and only
/// for the connector as it was.
#[tokio::test]
async fn a_renewal_that_could_not_be_saved_is_for_the_same_connector_only() {
    for changed in [false, true] {
        let s = held(vec![gives(2, 3600).after(Duration::from_millis(300))]).await;
        later(&s, 3600);
        let (app, spec) = (&s.d.t.ctx, s.d.connector("acme").spec);
        let full = async {
            until_asked(&s, 2).await;
            let conn = app.sqlite.conn().unwrap();
            conn.execute_batch(
                "CREATE TRIGGER no_room BEFORE INSERT ON ag_secret
                 BEGIN SELECT RAISE(ABORT, 'the disk is full'); END;",
            )
            .unwrap();
            if changed {
                conn.execute("UPDATE ag_mcp_server SET config_rev = config_rev + 1", [])
                    .unwrap();
            }
        };
        let (given, ()) = tokio::join!(tokens::access(app, &spec), full);
        match changed {
            false => assert_eq!(given.unwrap().expose(), token("access", 2)),
            true => assert_eq!(given.unwrap_err().kind, Kind::Changed),
        }
    }
}

/// Access the connector's server turned away is renewed once; what it turns
/// away again at once has ended.
#[tokio::test]
async fn access_turned_away_is_renewed_once() {
    let s = held(vec![gives(2, 3600), gives(3, 3600)]).await;
    *s.takes.lock() = token("access", 2);
    assert!(lists(&s).await.unwrap() > 0);
    assert_eq!(renewals(&s), [token("refresh", 1)]);
    *s.takes.lock() = "nobody".into();
    let over = lists(&s).await.unwrap_err();
    assert_eq!(over.kind, Kind::SignIn { expired: true });
    assert_eq!(renewals(&s).len(), 1);
    assert_eq!(s.d.shown("acme")["sign_in"]["reason"], "token_refused");
    assert_eq!(s.forms("/revoke")[0]["token"], token("refresh", 2));
}

/// Later than a moment after, it is renewed again.
#[tokio::test]
async fn access_turned_away_much_later_is_renewed_again() {
    let s = held(vec![gives(2, 3600), gives(3, 3600)]).await;
    *s.takes.lock() = token("access", 2);
    lists(&s).await.unwrap();
    later(&s, 61);
    *s.takes.lock() = token("access", 3);
    lists(&s).await.unwrap();
    assert_eq!(renewals(&s), [token("refresh", 1), token("refresh", 2)]);
}

/// The page's own test of a connector does the same.
#[tokio::test]
async fn a_test_renews_what_was_turned_away() {
    let s = held(vec![gives(2, 3600)]).await;
    *s.takes.lock() = token("access", 2);
    assert_eq!(s.d.test("acme").await["ok"], true);
}

/// Access given for one address is never sent to another, and a row copied to
/// another connector does not open.
#[tokio::test]
async fn access_stays_with_its_connector_and_its_address() {
    let s = held(vec![gives(2, 3600)]).await;
    let app = &s.d.t.ctx;
    {
        let conn = app.sqlite.conn().unwrap();
        conn.execute(
            "INSERT INTO ag_secret (name, ciphertext, fingerprint)
             SELECT 'mcp:other:oauth', ciphertext, fingerprint
             FROM ag_secret WHERE name = 'mcp:acme:oauth'",
            [],
        )
        .unwrap();
        let load = |key: &str, url: &str| record::load(&conn, &app.security, key, url);
        assert!(matches!(
            load("other", s.url().as_str()),
            Stored::Unreadable
        ));
        assert!(matches!(load("acme", OTHER_URL), Stored::Nothing));
        conn.execute("DELETE FROM ag_secret WHERE name = 'mcp:other:oauth'", [])
            .unwrap();
    }
    s.d.server.seen.lock().clear();
    let mut form = object(acme());
    form.extend(object(json!({"url": OTHER_URL, "headers": {}})));
    s.d.edit("acme", Value::Object(form)).await.unwrap();
    assert!(s.d.sealed().is_empty());
    assert_eq!(s.forms("/revoke")[0]["token"], token("refresh", 1));
    s.d.test("acme").await;
    let seen = s.d.server.seen.lock();
    assert!(seen
        .iter()
        .all(|r| !r.headers.contains_key("Authorization")));
}

#[tokio::test]
async fn a_deleted_connector_takes_its_sign_in_with_it() {
    let s = held(vec![gives(2, 3600)]).await;
    adding::delete(&s.d.t.ctx, "acme".into()).await.unwrap();
    assert!(s.d.sealed().is_empty());
    assert_eq!(s.forms("/revoke")[0]["token"], token("refresh", 1));
    assert!(manage::require(&s.d.t.ctx, "acme").is_err());
}

/// A card the trader approved is for the account it was shown for.
#[tokio::test]
async fn an_approval_does_not_outlive_the_sign_in_it_was_given_under() {
    let s = held(vec![gives(1, 3600)]).await;
    let card = asked(&s.d, &note()).await.unwrap();
    let app = &s.d.t.ctx;
    let connector = s.d.connector("acme");
    let at = (super::service::OWNER.to_string(), s.back());
    let begun = adding::sign_in(app, &connector, at).await.unwrap();
    s.through(&begun).await.unwrap();
    let out = approve(&s.d, &note(), &card).await;
    assert!(sent(&s.d.server).is_empty(), "{}", out.text());
    // Asked and approved again, it is sent.
    let card = asked(&s.d, &note()).await.unwrap();
    approve(&s.d, &note(), &card).await;
    assert_eq!(sent(&s.d.server).len(), 1);
}

/// An approved request the server turned away is not sent a second time.
#[tokio::test]
async fn an_approved_request_is_not_repeated_with_renewed_access() {
    let s = held(vec![gives(2, 3600)]).await;
    let card = asked(&s.d, &note()).await.unwrap();
    s.d.server.on(
        "tools/call",
        crate::agent::mcp::testing::respond(|_, _| {
            Ok(crate::agent::mcp::testing::reply_raw(401, &[], ""))
        }),
    );
    approve(&s.d, &note(), &card).await;
    assert_eq!(sent(&s.d.server).len(), 1);
    assert!(renewals(&s).is_empty());
}

/// In the chat: a card that signs in, one in an answer, and nothing sent.
#[tokio::test]
async fn the_chat_shows_where_to_sign_in() {
    let s = held(vec![gives(2, 3600)]).await;
    let spec = s.d.connector("acme").spec;
    tokens::sign_out(&s.d.t.ctx, &spec).await.unwrap();
    s.d.server.seen.lock().clear();
    let turn = turn(&s.d);
    let list = agent_tool(&s.d, "list_mcp_tools");
    let ask = object(json!({"server": "acme"}));
    let told = payload(&list.call(&turn, ask.clone()).await);
    assert_eq!(told["error"], "sign_in_needed");
    let next = told["next_step"].as_str().unwrap();
    assert!(next.contains("the chat shows a card for it"), "{}", next);
    list.call(&turn, ask).await;
    let drawn = turn.viz.drain();
    let [Frame::Viz { kind, spec, .. }] = &drawn[..] else {
        panic!("one card")
    };
    assert_eq!(kind, "connector_sign_in");
    assert_eq!(
        Value::Object(spec.clone()),
        json!({"key": "acme", "title": "Acme", "state": "needs_sign_in",
               "page": "/agent/config/connectors/custom/acme"})
    );
    assert!(s.d.server.seen.lock().is_empty());
}

/// Nothing of a sign-in reaches the log.
#[tokio::test]
async fn no_token_is_logged() {
    let logs = capture_logs();
    let s = held(vec![
        gives(2, 3600),
        Answer::json(400, json!({"error": "invalid_grant"})),
    ])
    .await;
    later(&s, 3600);
    access(&s).await.unwrap();
    later(&s, 3600);
    access(&s).await.unwrap_err();
    let text = logs.text();
    assert!(
        text.contains("The sign-in of connector acme was renewed"),
        "{}",
        text
    );
    for n in 1..3 {
        for kind in ["access", "refresh"] {
            assert!(!text.contains(&token(kind, n)), "{} {}", kind, n);
        }
    }
    assert!(!text.contains("c0de"));
}
