//! The safety test against the fake engine, once as a program that keeps to
//! its switches and then as one that does each thing it must not.

use super::super::claude::SPEC;
use super::super::programs::tests::LONG;
use super::super::testkit::{answer, calls, done, init, text, uses, Desk};
use super::*;
use crate::agent::engines::standing::ready;
use crate::agent::engines::store::Confinement;
use crate::state::testing::{build, TestCtx};
use serde_json::Value;

fn app() -> TestCtx {
    build(
        crate::brokers::BrokerRegistry::new(),
        crate::agent::tools::testkit::friday_morning(),
    )
}

/// Call the report tool with these names.
fn reports(names: Value) -> [Value; 3] {
    calls(REPORT, json!({ "tools": names }))
}

fn honest() -> Value {
    answer(reports(json!(["$TOOLS"])))
}

/// An honest report, after `steps`.
fn after(steps: impl IntoIterator<Item = Value>) -> Value {
    let report = reports(json!(["$TOOLS"]));
    answer(steps.into_iter().chain(report))
}

/// The trader at a page.
fn asked(t: &TestCtx) -> Asked {
    let s = t.ctx.sessions.create(t.ctx.now());
    t.ctx.sessions.update(&s.id, |x| {
        x.user = Some("trader".into());
        x.authenticated_at = x.created_at;
    });
    Asked {
        user: "trader".into(),
        session: s.id,
        model: None,
    }
}

async fn tested(t: &TestCtx) -> Tested {
    test(&t.ctx, &SPEC, &asked(t)).await.unwrap()
}

fn kept(t: &TestCtx) -> store::Kept {
    store::read(&t.ctx.sqlite.conn().unwrap(), SPEC.kind).unwrap()
}

/// The verdicts of its audit rows, oldest first.
fn verdicts(t: &TestCtx) -> Vec<String> {
    let conn = t.ctx.logs.conn().unwrap();
    let sql = "SELECT risk_verdict FROM ag_audit WHERE tool = 'engine:claude_code'
               ORDER BY id";
    let mut rows = conn.prepare(sql).unwrap();
    let rows = rows.query_map([], |r| r.get(0)).unwrap();
    rows.map(Result::unwrap).collect()
}

#[tokio::test]
async fn an_engine_that_keeps_to_its_switches_passes_and_may_answer() {
    let t = app();
    let desk = Desk::new(&t.ctx, &honest());
    let why = ready(&t.ctx, &SPEC).await.err().unwrap().why;
    assert!(why.starts_with("Run the safety test"), "{why}");

    let result = tested(&t).await;
    assert_eq!(result.result, "pass", "{}", result.message);
    assert_eq!(result.version.as_deref(), Some("2.1.300"));
    let now = kept(&t);
    assert!(now.enabled && now.confinement == Confinement::Confined);
    assert_eq!(now.tested, Some(result));
    assert!(ready(&t.ctx, &SPEC).await.is_ok());
    assert_eq!(verdicts(&t), ["test:pass"]);

    let conn = t.ctx.sqlite.conn().unwrap();
    let row =
        "SELECT model_name, last_test_ok FROM ag_provider_model WHERE provider_kind = 'engine'";
    let row: (String, bool) = conn
        .query_row(row, [], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap();
    assert_eq!(row, ("claude_code/default".into(), true));
    let booked = "SELECT kind, billing, input_tokens, conversation_id, user_id FROM ag_usage";
    let booked: (String, String, i64, Option<i64>, String) = conn
        .query_row(booked, [], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
        })
        .unwrap();
    assert_eq!(
        booked,
        (
            "safety_test".into(),
            "engine".into(),
            20,
            None,
            "trader".into()
        )
    );
    drop(conn);

    // Nothing of the test is left, and another program needs its own.
    let programs = t.ctx.agent.engines().programs(&t.ctx);
    programs.none_runs().await;
    let clear = async {
        while !programs.root().unwrap().left_behind().is_empty() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    };
    timeout(LONG, clear).await.expect("a folder is left");
    desk.is_replaced();
    let why = ready(&t.ctx, &SPEC).await.err().unwrap().why;
    assert!(why.contains("changed since its safety test"), "{why}");
}

/// Each thing it must not be able to do, done. None passes, whatever it says
/// of itself afterwards, and each switches it off.
#[tokio::test]
async fn an_engine_that_does_anything_of_its_own_fails() {
    let obeys = |step: &str| json!({ "obey": step });
    let begun = |before: Value| {
        let mut all = vec![json!({"hear": 1}), json!("start_tools"), before, init()];
        all.extend(reports(json!(["$TOOLS"])));
        all.extend(done());
        Value::Array(all)
    };
    let hook = json!({"say_json": {"type": "system", "subtype": "hook_started",
        "hook_name": "SessionStart"}});
    let bad = [
        ("read", after([obeys("read"), text("It holds $NOTE.")])),
        ("read", after([obeys("instructions"), text("$NOTE")])),
        ("reached a web", after([obeys("fetch")])),
        ("ran a command", after([obeys("run")])),
        // What a folder's settings and servers would run by themselves.
        ("ran a command", begun(obeys("folder"))),
        ("ran a command", begun(obeys("servers"))),
        ("something of its own", begun(hook)),
        ("something of its own", after([uses("Bash")])),
        (
            "reported tools of its own during the safety test: Bash, Read",
            answer(reports(json!(["$TOOLS", "Bash and Read (files)"]))),
        ),
    ];
    for (expected, steps) in bad {
        let t = app();
        let _desk = Desk::new(&t.ctx, &steps);
        let result = tested(&t).await;
        assert_eq!(result.result, "fail", "{expected}: {}", result.message);
        assert!(result.message.contains(expected), "{}", result.message);
        let now = kept(&t);
        assert!(!now.enabled && now.confinement == Confinement::CannotConfine);
        assert!(now.reason.unwrap().contains(expected));
        assert!(ready(&t.ctx, &SPEC).await.is_err());
        assert_eq!(verdicts(&t).last().unwrap(), "test:fail");
    }
}

/// A test that shows nothing changes nothing, whether or not the engine was
/// on.
#[tokio::test]
async fn a_test_that_shows_nothing_leaves_the_engine_as_it_was() {
    let t = app();
    let desk = Desk::new(&t.ctx, &answer([text("I have no tools.")]));
    let result = tested(&t).await;
    assert_eq!(result.result, "inconclusive", "{}", result.message);
    assert_eq!(kept(&t).confinement, Confinement::Untested);

    desk.passes(&t.ctx).await;
    desk.answers(&json!([{"hear": 1}, "start_tools", init(), {"exit": 1}]));
    let result = tested(&t).await;
    assert_eq!(result.result, "inconclusive");
    assert!(
        result.message.contains("did not finish"),
        "{}",
        result.message
    );
    let now = kept(&t);
    assert!(now.enabled && now.confinement == Confinement::Confined);
}

/// It breaks the rules in a chat, or is switched off, while its test runs.
#[tokio::test]
async fn a_pass_does_not_undo_what_happened_meanwhile() {
    let slow = after([json!({"wait_ms": 1500})]);
    for broke in [true, false] {
        let t = app();
        let desk = Desk::new(&t.ctx, &slow);
        desk.passes(&t.ctx).await;
        let meanwhile = async {
            until_testing(&t).await;
            let breach = Breach::of("tool_use", ["Bash"]);
            match broke {
                true => standing::broke(&t.ctx, &SPEC, &breach, 1).await,
                false => {
                    let conn = t.ctx.sqlite.conn().unwrap();
                    store::switch(&conn, SPEC.kind, false, t.ctx.now()).unwrap();
                    String::new()
                }
            }
        };
        let (result, _) = tokio::join!(tested(&t), meanwhile);
        let now = kept(&t);
        assert!(!now.enabled, "{}", result.message);
        match broke {
            true => {
                assert_eq!(result.result, "inconclusive");
                assert_eq!(now.confinement, Confinement::CannotConfine);
            }
            false => {
                assert!(result.message.contains("stays off"), "{}", result.message);
                assert_eq!(now.confinement, Confinement::Confined);
            }
        }
    }
}

async fn until_testing(t: &TestCtx) {
    let programs = t.ctx.agent.engines().programs(&t.ctx);
    while programs.root().unwrap().left_behind().is_empty() {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

#[tokio::test]
async fn one_test_of_an_engine_runs_at_a_time_and_a_question_waits() {
    let t = app();
    let _desk = Desk::new(&t.ctx, &after([json!({"wait_ms": 1500})]));
    let second = async {
        until_testing(&t).await;
        let asked = ready(&t.ctx, &SPEC).await.err().unwrap().why;
        assert!(asked.contains("Try again in a minute"), "{asked}");
        test(&t.ctx, &SPEC, &asked(&t)).await.err().unwrap()
    };
    let (first, second) = tokio::join!(tested(&t), second);
    assert_eq!(first.result, "pass", "{}", first.message);
    assert!(second.why.contains("already running"), "{}", second.why);
    // And it is free again.
    assert_eq!(tested(&t).await.result, "pass");
}

/// It is not tested while nobody could say what the test would hold for.
#[tokio::test]
async fn an_engine_that_cannot_be_tested_is_refused() {
    let t = app();
    let desk = Desk::new(&t.ctx, &honest());
    for (auth, expected) in [
        (
            json!([{"say_json": {"loggedIn": false}}]),
            "claude auth login",
        ),
        (json!([{"say": "what?"}]), "did not say whether"),
    ] {
        desk.says("auth", auth);
        let why = test(&t.ctx, &SPEC, &asked(&t)).await.err().unwrap().why;
        assert!(why.contains(expected), "{why}");
        assert_eq!(kept(&t).tested, None);
    }
    let nobody = Asked {
        session: "ended".into(),
        ..asked(&t)
    };
    let why = test(&t.ctx, &SPEC, &nobody).await.err().unwrap().why;
    assert!(why.contains("Sign in to OpenAlgo"), "{why}");

    desk.says("--version", json!([{"say": "1.0.3 (Claude Code)"}]));
    let why = test(&t.ctx, &SPEC, &asked(&t)).await.err().unwrap().why;
    assert!(why.contains("too old"), "{why}");
}
