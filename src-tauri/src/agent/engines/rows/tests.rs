use super::*;
use crate::agent::contract::frames::Billing;
use crate::state::testing::{build, TestCtx};

fn app() -> TestCtx {
    build(
        crate::brokers::BrokerRegistry::new(),
        crate::agent::tools::testkit::friday_morning(),
    )
}

#[test]
fn a_row_names_an_engine_and_one_of_its_models() {
    let claude = about("claude_code").unwrap();
    assert_eq!(claude.row_name(None), "claude_code/default");
    let named = |name| of(KIND, name).map(|(engine, model)| (engine.kind, model));
    assert_eq!(named("claude_code/default"), Some(("claude_code", None)));
    let fable = claude.row_name(Some("claude-fable-5-2"));
    assert_eq!(
        named(&fable),
        Some(("claude_code", Some("claude-fable-5-2")))
    );
    for other in ["claude_code", "nobody/default", ""] {
        assert_eq!(named(other), None, "{other}");
    }
    assert!(of("openai", "claude_code/default").is_none());
}

#[test]
fn a_model_is_added_once_and_answers_as_its_engine() {
    let t = app();
    let conn = t.ctx.sqlite.conn().unwrap();
    let claude = about("claude_code").unwrap();
    let first = add(&conn, claude, None, t.ctx.now()).unwrap();
    assert_eq!(first.display_name, "Claude Code: its default model");
    assert_eq!(add(&conn, claude, None, t.ctx.now()).unwrap().id, first.id);
    let other = add(&conn, claude, Some("claude-sonnet-5"), t.ctx.now()).unwrap();
    assert_ne!(other.id, first.id);
    assert!(add(&conn, claude, Some("gpt-6"), t.ctx.now()).is_err());

    let model = resolved(&other, "high".into());
    if cfg!(not(feature = "desktop")) {
        assert!(model.is_err());
        return;
    }
    let model = model.unwrap();
    assert_eq!(model.pricing.billing(), Billing::Engine);
    assert_eq!(model.capabilities.default_reasoning_effort, "high");
    assert!(model.capabilities.pdf);
}

/// A server has the rows of a data folder that came from a desktop app, and
/// neither offers them nor says they are ready.
#[cfg(not(feature = "desktop"))]
#[tokio::test]
async fn a_server_offers_no_engine() {
    let t = app();
    let conn = t.ctx.sqlite.conn().unwrap();
    let row = add(&conn, about("claude_code").unwrap(), None, t.ctx.now()).unwrap();
    assert!(offered(&t.ctx, &conn).unwrap().is_empty());
    drop(conn);
    let why = test(&t.ctx, &row).await.unwrap_err();
    assert_eq!(why, crate::agent::engines::DESKTOP_ONLY);
}
