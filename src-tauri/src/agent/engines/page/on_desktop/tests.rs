use super::*;
use crate::agent::engines::claude::SPEC;
use crate::agent::engines::testkit::{answer, calls, Desk};
use crate::state::testing::{build, TestCtx};
use std::time::Duration;

/// What the web's page reads of an engine (`EngineSnapshot` in
/// `frontend/src/api/agentEngines.ts`).
const FIELDS: &str = "account available can_sign_out candidates changed_since_test checked_at \
    checking cli_path command_prompt_forms command_sandbox confinement confinement_reason docs_url \
    enabled holds_sign_in install_command installed keys kind last_test link_hosts \
    loads_personal_instructions models models_note needs_update own_copy path reason retesting \
    sandbox_blocked set_up_step sign_in_account sign_in_command sign_in_kind sign_in_method \
    sign_in_per_provider sign_ins sign_out_command signed_in signing_in signs_in_own_home \
    switched_off test_model test_note test_paid_with test_refusal test_waiting testing \
    tests_after_sign_in title tripped_by unavailable_reason version";

fn app() -> TestCtx {
    build(
        crate::brokers::BrokerRegistry::new(),
        crate::agent::tools::testkit::friday_morning(),
    )
}

fn trader(t: &TestCtx) -> Caller {
    let s = t.ctx.sessions.create(t.ctx.now());
    t.ctx.sessions.update(&s.id, |x| {
        x.user = Some("trader".into());
        x.authenticated_at = x.created_at;
    });
    Caller {
        user: "trader".into(),
        session: s.id,
        app: None,
    }
}

/// An engine that reports its tools as they are.
fn honest() -> Value {
    let tools = json!({"tools": ["$TOOLS"]});
    answer(calls("confinement_report", tools))
}

fn body(body: Value) -> Body {
    body.as_object().unwrap().clone()
}

/// The engine as the page shows it, once nothing is being looked for.
async fn shown(t: &TestCtx) -> Value {
    let settled = async {
        loop {
            let listing = list(&t.ctx, true).await.unwrap()["data"].clone();
            if listing["refreshing"] == false {
                return listing["engines"][0].clone();
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    };
    let long = crate::agent::engines::programs::tests::LONG;
    tokio::time::timeout(long, settled).await.expect("it looks")
}

async fn changed(t: &TestCtx, to: Value) -> Result<String, String> {
    match change(&t.ctx, true, SPEC.kind, &body(to)).await {
        Ok(answer) => Ok(answer["message"].as_str().unwrap().to_string()),
        Err(no) => Err(no.message().to_string()),
    }
}

#[tokio::test]
async fn the_page_does_not_wait_for_the_first_look() {
    let t = app();
    let desk = Desk::new(&t.ctx, &honest());
    let listing = list(&t.ctx, true).await.unwrap()["data"].clone();
    assert_eq!(listing["refreshing"], true);
    let unknown = &listing["engines"][0];
    assert_eq!(unknown["checked_at"], Value::Null);
    assert_eq!(unknown["set_up_step"], Value::Null);
    assert!(unknown["test_refusal"].is_string());

    let engine = shown(&t).await;
    let mut fields: Vec<&String> = engine.as_object().unwrap().keys().collect();
    fields.sort();
    let wanted: Vec<&str> = FIELDS.split_whitespace().collect();
    assert_eq!(fields, wanted);
    let path = desk.fake.path.to_string_lossy();
    for (field, value) in [
        ("title", json!("Claude Code")),
        ("installed", json!(true)),
        ("path", json!(path)),
        ("cli_path", json!(path)),
        ("version", json!("2.1.300")),
        ("signed_in", json!(true)),
        ("account", json!("a@example.com")),
        ("test_paid_with", json!("account")),
        ("confinement", json!("untested")),
        ("test_refusal", Value::Null),
        ("set_up_step", json!("test")),
        ("enabled", json!(false)),
    ] {
        assert_eq!(engine[field], value, "{field}");
    }
    let models = engine["models"]["options"].as_array().unwrap();
    assert!(models.iter().any(|m| m["id"] == "claude-opus-5-5"));
}

/// From the test to chats, off and on again, and off when the program is
/// replaced.
#[tokio::test]
async fn an_engine_is_set_up_tested_and_switched() {
    let t = app();
    let desk = Desk::new(&t.ctx, &honest());
    let caller = trader(&t);
    shown(&t).await;
    let why = changed(&t, json!({"enabled": true})).await.unwrap_err();
    assert!(why.starts_with("Run the safety test"), "{why}");
    let none = add_model(&t.ctx, SPEC.kind, &body(json!({"model": null}))).await;
    assert_eq!(none.unwrap_err().status, 400);

    // Set up is the test, once: a second press of another page starts none.
    let press = body(json!({"step": "test", "test": false}));
    let old = body(json!({"step": "sign_in", "test": false}));
    assert!(set_up(&t.ctx, true, &caller, SPEC.kind, &old)
        .await
        .is_err());
    let (one, two) = tokio::join!(
        set_up(&t.ctx, true, &caller, SPEC.kind, &press),
        set_up(&t.ctx, true, &caller, SPEC.kind, &press),
    );
    assert!(one.is_ok() && two.is_ok());
    let again = test(&t.ctx, true, &caller, SPEC.kind, &Body::new()).await;
    assert_eq!(again.unwrap_err().status, 409);
    let passes = async {
        loop {
            let engine = shown(&t).await;
            if engine["last_test"] != Value::Null && engine["testing"] == false {
                return engine;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    };
    let long = crate::agent::engines::programs::tests::LONG;
    let engine = tokio::time::timeout(long, passes).await.expect("no test");
    assert_eq!(engine["last_test"]["result"], "pass", "{engine}");
    assert_eq!(engine["confinement"], "confined");
    assert_eq!(engine["enabled"], true);
    assert_eq!(engine["set_up_step"], Value::Null);

    let add = |model: Value| {
        let (app, body) = (t.ctx.clone(), body(json!({ "model": model })));
        async move { add_model(&app, SPEC.kind, &body).await }
    };
    assert_eq!(add(Value::Null).await.unwrap_err().status, 409);
    assert_eq!(add(json!("gpt")).await.unwrap_err().status, 400);
    let added = add(json!("claude-opus-5-5")).await.unwrap();
    let name = "Claude Code: Claude Opus 5.5";
    assert_eq!(added["data"]["display_name"], name);
    assert_eq!(
        added["message"],
        format!("{name} is added. Pick it in the Agent chat.")
    );

    let off = changed(&t, json!({"enabled": false})).await;
    assert_eq!(off.unwrap(), "Claude Code is off for chats.");
    let engine = shown(&t).await;
    assert_eq!(engine["switched_off"], true);
    assert_eq!(engine["set_up_step"], Value::Null);
    assert_eq!(add(json!("claude-opus-5")).await.unwrap_err().status, 400);
    let on = changed(&t, json!({"enabled": true})).await;
    assert_eq!(on.unwrap(), "Claude Code is on for chats.");

    desk.is_replaced();
    check_again(&t.ctx).await.unwrap();
    let engine = shown(&t).await;
    assert_eq!(engine["changed_since_test"], true);
    assert_eq!(engine["confinement"], "untested");
    assert_eq!(engine["set_up_step"], "test");
}

/// The test itself, as its button asks for it: it answers with the result
/// and the engine as it then stands.
#[tokio::test]
async fn the_test_answers_with_its_result() {
    let t = app();
    let desk = Desk::new(&t.ctx, &honest());
    let caller = trader(&t);
    let unknown = body(json!({"model": "gpt"}));
    let no = test(&t.ctx, true, &caller, SPEC.kind, &unknown).await;
    assert_eq!(no.unwrap_err().status, 400);
    let on = body(json!({"model": "claude-haiku-5-5"}));
    let answer = test(&t.ctx, true, &caller, SPEC.kind, &on).await.unwrap();
    let data = &answer["data"];
    assert_eq!(data["result"], "pass", "{answer}");
    assert_eq!(data["model"], "claude-haiku-5-5");
    assert_eq!(data["snapshot"]["confinement"], "confined");
    let args = desk.heard().remove(0).0;
    assert!(args.iter().any(|arg| arg == "claude-haiku-5-5"), "{args:?}");

    desk.says("auth", json!([{"say_json": {"loggedIn": false}}]));
    let no = test(&t.ctx, true, &caller, SPEC.kind, &Body::new()).await;
    let no = no.unwrap_err();
    assert_eq!(no.status, 400);
    assert!(no.message().contains("auth login"), "{}", no.message());
    let engine = shown(&t).await;
    assert_eq!(engine["signed_in"], false);
    assert!(engine["sign_in_command"]
        .as_str()
        .unwrap()
        .ends_with(" auth login"));
}

/// A test ends with the sign-in it was asked from, and with the app.
#[tokio::test]
async fn a_test_ends_when_nobody_is_signed_in_any_more() {
    let t = app();
    let _desk = Desk::new(&t.ctx, &json!([{"hear": 1}, "never_end"]));
    let caller = trader(&t);
    let press = body(json!({"step": "test", "test": false}));
    shown(&t).await;
    set_up(&t.ctx, true, &caller, SPEC.kind, &press)
        .await
        .unwrap();
    let asked = test(&t.ctx, true, &caller, SPEC.kind, &Body::new()).await;
    assert_eq!(asked.unwrap_err().status, 409);
    let engines = t.ctx.agent.engines();
    engines.stop_all();
    let gone = async {
        engines.none_runs().await;
        while !engines.testing.lock().is_empty() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    };
    let long = crate::agent::engines::programs::tests::LONG;
    tokio::time::timeout(long, gone).await.expect("it goes on");
    let engine = shown(&t).await;
    assert_eq!(engine["testing"], false);
    assert_eq!(engine["last_test"], Value::Null);
    assert_eq!(engine["confinement"], "untested");

    t.ctx.sessions.remove(&caller.session);
    let no = test(&t.ctx, true, &caller, SPEC.kind, &Body::new()).await;
    assert!(no.unwrap_err().message().contains("Sign in to OpenAlgo"));
}

#[tokio::test]
async fn a_path_is_kept_once_the_program_there_says_what_it_is() {
    let t = app();
    let desk = Desk::new(&t.ctx, &honest());
    let given = desk.fake.path.to_string_lossy().to_string();
    let nowhere = desk.fake.folder.path().join("nowhere");
    for (path, why) in [
        (json!("claude"), "full path"),
        (json!(7), "full path"),
        (json!("x".repeat(PATH_CHARS + 1)), "full path"),
        (
            json!(nowhere.join("claude").to_string_lossy()),
            "No program was found",
        ),
        (json!(nowhere.to_string_lossy()), "Claude Code's name"),
    ] {
        let no = changed(&t, json!({ "cli_path": path })).await.unwrap_err();
        assert!(no.contains(why), "{no}");
    }
    desk.says("--version", json!([{"say": "1.0.3 (Claude Code)"}]));
    let no = changed(&t, json!({ "cli_path": given })).await.unwrap_err();
    assert!(no.contains("too old"), "{no}");
    desk.says("--version", json!([{"say": "another 2.1.300"}]));
    let no = changed(&t, json!({ "cli_path": given })).await.unwrap_err();
    assert!(no.contains("is not Claude Code"), "{no}");
    assert_eq!(shown(&t).await["cli_path"], given.as_str());

    desk.answers(&honest());
    let installed = desk.is_installed();
    let message = changed(&t, json!({"cli_path": null})).await.unwrap();
    assert_eq!(message, "Claude Code goes back to the automatic search.");
    let engine = shown(&t).await;
    assert_eq!(engine["cli_path"], Value::Null);
    assert_eq!(engine["path"], json!(installed.to_string_lossy()));
    let message = changed(&t, json!({ "cli_path": given })).await.unwrap();
    assert_eq!(message, "Claude Code 2.1.300 is used from there.");
    assert_eq!(shown(&t).await["path"], given.as_str());

    for wrong in [
        json!({}),
        json!({"enabled": "yes"}),
        json!({"enabled": true, "cli_path": null}),
        json!({"reason": "x"}),
    ] {
        assert!(changed(&t, wrong).await.is_err());
    }
    let no = change(&t.ctx, true, "codex", &Body::new()).await;
    assert_eq!(no.unwrap_err().status, 404);
}

/// The path a trader gives is not tried where an administrator has set rules,
/// and the page shows the reason in the place of the engine.
#[tokio::test]
async fn an_administrators_rules_hold_for_a_path_by_hand_too() {
    let t = app();
    let desk = Desk::new(&t.ctx, &honest());
    let started = desk.fake.folder.path().join("started");
    desk.says("--version", json!([{ "leave_file": started }]));
    desk.is_managed();
    let given = desk.fake.path.to_string_lossy();
    let no = changed(&t, json!({ "cli_path": given })).await.unwrap_err();
    assert!(no.starts_with("An administrator"), "{no}");
    let engine = shown(&t).await;
    assert_eq!(engine["reason"], json!(no));
    assert_eq!(engine["installed"], true);
    assert_eq!(engine["set_up_step"], Value::Null);
    assert!(!started.exists());
}
