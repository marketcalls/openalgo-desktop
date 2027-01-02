//! Whether an engine may answer, with the fake in its place.

use super::super::claude::SPEC;
use super::super::testkit::Desk;
use super::*;
use crate::state::testing::{build, TestCtx};
use serde_json::json;

fn app() -> TestCtx {
    build(
        crate::brokers::BrokerRegistry::new(),
        crate::agent::tools::testkit::friday_morning(),
    )
}

async fn why_not(t: &TestCtx) -> String {
    ready(&t.ctx, &SPEC).await.err().expect("it may answer").why
}

/// The program, its version, its sign-in: each as it was when it passed.
#[tokio::test]
async fn a_passed_test_holds_for_what_was_tested_alone() {
    let t = app();
    let desk = Desk::new(&t.ctx, &json!([]));
    desk.passes(&t.ctx).await;
    assert!(ready(&t.ctx, &SPEC).await.is_ok());

    let other = json!([{"say_json": {"loggedIn": true, "email": "b@example.com",
        "authMethod": "claude.ai"}}]);
    for (auth, expected) in [
        (other, "changed since its safety test"),
        (
            json!([{"say_json": {"loggedIn": false}}]),
            "claude auth login",
        ),
        (json!([{"say": "?"}]), "did not say whether it is signed in"),
    ] {
        desk.says("auth", auth);
        let why = why_not(&t).await;
        assert!(why.contains(expected), "{why}");
    }
    desk.answers(&json!([]));
    assert!(ready(&t.ctx, &SPEC).await.is_ok());

    desk.is_replaced();
    let why = why_not(&t).await;
    assert!(why.contains("changed since its safety test"), "{why}");
}

/// Set after it was found and tested: it is not asked for its sign-in.
#[tokio::test]
async fn an_engine_an_administrator_has_rules_for_does_not_answer() {
    let t = app();
    let desk = Desk::new(&t.ctx, &json!([]));
    desk.passes(&t.ctx).await;
    desk.is_managed();
    let started = desk.fake.folder.path().join("started");
    desk.says("auth", json!([{ "leave_file": started }]));
    let why = why_not(&t).await;
    assert!(why.starts_with("An administrator"), "{why}");
    assert!(!started.exists());
}

#[tokio::test]
async fn an_engine_that_is_off_or_untested_does_not_answer() {
    let t = app();
    let desk = Desk::new(&t.ctx, &json!([]));
    assert!(why_not(&t).await.contains("Run the safety test"));
    desk.passes(&t.ctx).await;
    let conn = t.ctx.sqlite.conn().unwrap();
    assert!(store::switch(&conn, SPEC.kind, false, t.ctx.now()).unwrap());
    drop(conn);
    assert!(why_not(&t).await.contains("is off"));
}

/// It is off at once, and stays off when that could not be saved.
#[tokio::test]
async fn an_engine_that_broke_the_rules_is_off_although_it_is_not_saved() {
    let t = app();
    let desk = Desk::new(&t.ctx, &json!([]));
    desk.passes(&t.ctx).await;
    let sql = |statement: &str| {
        let conn = t.ctx.sqlite.conn().unwrap();
        conn.execute_batch(statement).unwrap();
    };
    sql("ALTER TABLE ag_engine RENAME COLUMN confinement_reason TO away");
    let breach = Breach::of("tool_use", ["Bash"]);
    let reason = broke(&t.ctx, &SPEC, &breach, 1).await;
    assert!(reason.contains("Bash"), "{reason}");
    assert!(ready(&t.ctx, &SPEC).await.is_err());
    sql("ALTER TABLE ag_engine RENAME COLUMN away TO confinement_reason");
    assert_eq!(why_not(&t).await, reason);
    // The write has been made up for.
    let kept = store::read(&t.ctx.sqlite.conn().unwrap(), SPEC.kind).unwrap();
    assert_eq!(kept.confinement, Confinement::CannotConfine);
    assert_eq!(kept.reason, Some(reason));

    let logs = t.ctx.logs.conn().unwrap();
    let sql = "SELECT phase, conversation_id, risk_verdict, ok FROM ag_audit";
    let row: (String, i64, String, bool) = logs
        .query_row(sql, [], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
        })
        .unwrap();
    assert_eq!(row, ("result".into(), 1, "tripwire:tool_use".into(), false));
}
