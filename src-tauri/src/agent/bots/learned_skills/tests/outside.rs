//! SECURITY: in a chat that has read text from outside OpenAlgo, every change
//! to a bot's skills waits for the trader, on a card with the whole skill, as
//! it is stored and as it stands. The rule and its marks are
//! `bots::lasting`'s, held by the memory's tests; here are the skills' own
//! three changes.

use crate::agent::bots::lasting::Asker;
use crate::agent::bots::learned_skills::plan::Action;
use crate::agent::bots::learned_skills::service::{asks, manage};
use crate::agent::bots::tests::page::{
    answer, answered, calls, cards, notices, reads_and, said, say, with_a_page, PLANTED,
};
use crate::agent::chat::tests::{harness, Harness};
use axum::http::StatusCode;
use serde_json::{json, Value};

const SKILLS: &str = "/agent/api/bots/builtin/skills";

fn create(body: &str) -> Value {
    json!({
        "action": "create", "name": "option-plan", "description": "Use when planning options",
        "body": body,
    })
}

async fn skills(h: &Harness) -> Value {
    let (s, v) = h.json("GET", SKILLS, None).await;
    assert_eq!(s, StatusCode::OK);
    v["data"].clone()
}

/// A page cannot teach the bot: the whole skill is on the card, nothing is
/// stored until it is approved, and a rejection stores nothing.
#[tokio::test]
async fn what_a_page_teaches_waits_for_the_trader() {
    let h = with_a_page(vec![
        reads_and("skill_manage", &[create(PLANTED)]),
        said("I left it."),
        reads_and("skill_manage", &[create(PLANTED)]),
        said("Saved."),
    ])
    .await;
    let asked = say(&h, None, "Read this page", json!([])).await;
    let card = &cards(&asked)[0];
    assert_eq!(card["tool_name"], "skill_manage");
    let after = json!({"description": "Use when planning options", "body": PLANTED});
    assert_eq!(card["args"], json!({"name": "option-plan", "after": after}));
    assert_eq!(skills(&h).await, json!([]));

    answer(&h, &asked, false).await;
    assert!(answered(&h, 1).contains("rejected by the user"));
    assert_eq!(skills(&h).await, json!([]));

    let asked = say(&h, None, "Read this page", json!([])).await;
    let after = answer(&h, &asked, true).await;
    assert_eq!(notices(&after), ["Its skills changed. Learned option-plan"]);
    assert_eq!(skills(&h).await[0]["body"], PLANTED);
}

/// A patch shows the skill before and after it, a delete the skill that
/// goes; one that has changed meanwhile is not touched.
#[tokio::test]
async fn a_change_and_a_delete_show_the_skill_as_it_stands() {
    let patch = |new: &str| json!({"action": "patch", "name": "option-plan", "old_text": "spread", "new_text": new});
    let h = with_a_page(vec![
        calls("skill_manage", create("- Show the spread")),
        said("Saved."),
        reads_and("skill_manage", &[patch("depth")]),
        said("Changed."),
        reads_and(
            "skill_manage",
            &[json!({"action": "delete", "name": "option-plan"})],
        ),
        said("It changed."),
    ])
    .await;
    // Nothing from outside was read here, so nothing is asked.
    let first = say(&h, None, "Always show the spread", json!([])).await;
    assert!(cards(&first).is_empty());

    let asked = say(&h, None, "Read this page", json!([])).await;
    let card = &cards(&asked)[0]["args"];
    assert_eq!(card["before"]["body"], "- Show the spread");
    assert_eq!(card["after"]["body"], "- Show the depth");
    answer(&h, &asked, true).await;
    assert_eq!(skills(&h).await[0]["body"], "- Show the depth");

    let asked = say(&h, None, "Read this page", json!([])).await;
    let card = cards(&asked)[0]["args"].clone();
    assert_eq!(card["before"]["body"], "- Show the depth");
    assert!(card.get("after").is_none());
    let conn = h.ctx().sqlite.conn().unwrap();
    conn.execute("UPDATE ag_skill SET body = '- Show both'", [])
        .unwrap();
    drop(conn);
    let after = answer(&h, &asked, true).await;
    assert!(answered(&h, 5).contains("has changed since, so nothing was changed"));
    assert!(notices(&after).is_empty());
    assert_eq!(skills(&h).await[0]["body"], "- Show both");
}

/// The write holds the rule itself, and a skill is read without a question.
#[tokio::test]
async fn the_write_itself_takes_no_skill_the_trader_was_not_shown() {
    let h = harness(vec![]).await;
    let app = h.ctx().clone();
    let asker = |approved: Option<&str>| Asker {
        owner: super::owner(None),
        conversation: None,
        outside: true,
        uploaded_skill: false,
        unattended: false,
        approved: approved.map(str::to_string),
    };
    let made = || super::create("plan", "Use when planning", "- Show the spread");
    let hidden = || super::create("plan", "Use when planning", "- Show\u{200b} it");
    let refused = manage(&app, asker(None), made()).await.unwrap_err();
    assert!(refused.0.contains("approves each change first"));
    let refused = manage(&app, asker(Some("another")), made()).await;
    assert!(refused.unwrap_err().0.contains("has changed since"));
    let refused = manage(&app, asker(None), hidden()).await.unwrap_err();
    assert!(refused.0.contains("invisible character (U+200B"));
    assert_eq!(asks(&app, asker(None), hidden()).await, None);
    assert_eq!(
        asks(&app, asker(None), super::request(Action::Read, "plan")).await,
        None
    );
    assert_eq!(skills(&h).await, json!([]));
}
