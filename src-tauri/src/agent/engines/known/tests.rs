use super::super::claude::SPEC;
use super::super::testkit::Desk;
use super::super::{standing, store};
use super::*;
use crate::state::testing::{build, TestCtx};
use serde_json::json;

fn app() -> TestCtx {
    build(
        crate::brokers::BrokerRegistry::new(),
        crate::agent::tools::testkit::friday_morning(),
    )
}

#[tokio::test]
async fn a_look_is_kept_until_it_is_forgotten() {
    let t = app();
    let desk = Desk::new(&t.ctx, &json!([]));
    let engines = t.ctx.agent.engines();
    assert!(engines.known.of(SPEC.kind).is_none());
    let look = engines.known_or_look(&t.ctx, &SPEC).await.unwrap().unwrap();
    assert!(matches!(look.found, Found::Ready(_)), "{:?}", look.found);
    assert!(matches!(look.sign_in, SignIn::In(_)));

    // What is known is not asked for again; what a question hears is kept.
    desk.says("auth", json!([{"say_json": {"loggedIn": false}}]));
    let look = engines.known_or_look(&t.ctx, &SPEC).await.unwrap().unwrap();
    assert!(matches!(look.sign_in, SignIn::In(_)));
    assert!(standing::found(&t.ctx, &SPEC).await.is_err());
    assert_eq!(engines.known.of(SPEC.kind).unwrap().sign_in, SignIn::Out);

    engines.known.forget();
    assert!(engines.known.of(SPEC.kind).is_none());
    // What the program of an earlier look said is not put on a later one.
    engines.known.seen(SPEC.kind, &look, &SignIn::Out, None);
    assert!(engines.known.of(SPEC.kind).is_none());
}

/// The trader gives another path while a look for the old one is under way:
/// what that look found is not kept, and the look that asked for it looks
/// again.
#[tokio::test]
async fn a_look_overtaken_by_another_path_is_not_kept() {
    let t = app();
    let slow = json!([{"wait_ms": 1000}, {"say": "2.1.300 (Claude Code)"}]);
    let desk = Desk::new(&t.ctx, &json!([]));
    desk.says("--version", slow);
    let engines = t.ctx.agent.engines();
    let another = async {
        while !engines.known.is_looking() {
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
        let nowhere = desk.fake.folder.path().join("nowhere");
        let conn = t.ctx.sqlite.conn().unwrap();
        store::give_path(&conn, SPEC.kind, nowhere.to_str(), t.ctx.now()).unwrap();
        engines.known.forget();
    };
    let (looked, ()) = tokio::join!(engines.look(&t.ctx), another);
    looked.unwrap();
    let look = engines.known.of(SPEC.kind).unwrap();
    assert!(!matches!(look.found, Found::Ready(_)), "{:?}", look.found);
}
