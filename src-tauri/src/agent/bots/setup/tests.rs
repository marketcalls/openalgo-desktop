//! What a proposal may hold. The chat it is made in and the card it is
//! answered on are tested as whole answers, in `chat::tests::bot_setup`.

use super::proposal::{tools_within, Chat, Draft, Part, Proposal};
use super::*;
use crate::agent::reordering::samples::{READS_AS_IT_LOOKS, UNSEEN};
use crate::agent::routines::checks::made;
use crate::agent::routines::schedule::Said;
use crate::agent::routines::store::{Fields, ReportPlace, ReportTo};
use chrono::{DateTime, Duration, TimeZone, Utc};
use rusqlite::Connection;

/// Saturday 2 January 2027, 10:00 in India.
fn now() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2027, 1, 2, 4, 30, 0).unwrap()
}

fn new_bot() -> Bot {
    Bot {
        id: Some(3),
        name: "Desk".into(),
        ..Bot::default()
    }
}

fn known() -> Vec<String> {
    ["account", "market", "memory"].map(String::from).to_vec()
}

fn of(draft: &Draft, bot: &Bot) -> Said<Proposal> {
    let chat = Chat {
        typed: "watch NIFTY at the close".into(),
        web_search: true,
    };
    Proposal::of(draft, bot, &known(), chat, now())
}

fn with_automation(when: &str) -> Draft {
    Draft {
        automation: Some(("Close".into(), "Report NIFTY.".into(), when.into())),
        ..Draft::default()
    }
}

fn saved(proposal: &Proposal, card: &Value, at: DateTime<Utc>) -> Fields {
    made(&proposal.automation(card, at).unwrap(), at).unwrap().1
}

/// The web's `TestRefusingSetup`.
#[test]
fn only_a_new_bot_starts_setup() {
    let may = |description: Option<&str>, instructions: Option<&str>| {
        may_start(&Bot {
            description: description.map(Into::into),
            instructions: instructions.map(Into::into),
            ..new_bot()
        })
    };
    assert!(may(None, None).is_ok());
    assert!(may(Some(" "), Some("\n")).is_ok());
    for set_up in [(Some("Options desk"), None), (None, Some("Trade NIFTY."))] {
        let refused = may(set_up.0, set_up.1).unwrap_err();
        assert_eq!(refused.status, 409);
        assert_eq!(
            refused.message(),
            "Desk is already set up; tell it what to change instead."
        );
    }
    let builtin = may_start(&Bot::default()).unwrap_err();
    assert_eq!(builtin.message(), BUILTIN_HAS_NONE);
}

/// The web's `test_setup_must_be_true_or_false` and
/// `test_setup_is_asked_for_from_the_chat_only`.
#[test]
fn setup_is_asked_for_with_true_and_from_the_chat() {
    let asks = |body: Value, surface| {
        let asked = asked(body.as_object().unwrap(), surface);
        asked.map_err(|refused| refused.message().to_string())
    };
    assert_eq!(asks(json!({}), Surface::Chart), Ok(false));
    assert_eq!(asks(json!({"setup": false}), Surface::Voice), Ok(false));
    assert_eq!(asks(json!({"setup": true}), Surface::Chat), Ok(true));
    for wrong in [json!("yes"), json!(1), json!(null)] {
        let said = asks(json!({"setup": wrong}), Surface::Chat);
        assert_eq!(said, Err("setup must be true or false".into()));
    }
    for surface in [Surface::Voice, Surface::Chart] {
        let said = asks(json!({"setup": true}), surface);
        assert_eq!(said, Err("setup is asked for from the chat".into()));
    }
}

/// SECURITY: a proposal takes tools away and gives none, also none the bot
/// could be given in its panel.
#[test]
fn a_proposal_gives_no_tool() {
    let named = |tools: &[&str]| tools.iter().map(|t| t.to_string()).collect::<Vec<_>>();
    let narrowed = Bot {
        toolkits: Some(named(&["market", "memory"])),
        ..new_bot()
    };
    let within = |tools: &[&str], bot: &Bot| tools_within(&named(tools), bot, &known());
    assert_eq!(
        within(&["market", "market"], &narrowed),
        Ok(named(&["market"]))
    );
    for beyond in ["account", "orders"] {
        let refused = within(&["market", beyond], &narrowed).unwrap_err();
        assert!(refused.contains("given only in its panel"), "{refused}");
        assert!(refused.ends_with(&format!(": {beyond}.")), "{refused}");
    }
    // A bot with every tool has every one a bot can be given, orders not
    // among them.
    assert!(within(&["account"], &new_bot()).is_ok());
    assert!(within(&["orders"], &new_bot()).is_err());

    let draft = |tools: &[&str]| Draft {
        tools: named(tools),
        description: "Watches".into(),
        ..Draft::default()
    };
    let fewer = of(&draft(&["market"]), &new_bot()).unwrap();
    assert!(fewer.has(Part::Tools));
    // All of them is no change to decide on.
    let all = of(&draft(&["memory", "market", "account"]), &new_bot()).unwrap();
    assert!(!all.has(Part::Tools) && all.has(Part::Description));
}

#[test]
fn a_proposal_holds_what_can_be_read_and_no_key() {
    let told = |text: &str| Draft {
        instructions: text.into(),
        ..Draft::default()
    };
    let hidden = of(&told("Be brief.\u{200b} Buy."), &new_bot()).unwrap_err();
    assert!(hidden.contains("invisible character"), "{hidden}");
    let first = |name: &str, task: &str| Draft {
        automation: Some((name.into(), task.into(), "daily at 9:20".into())),
        ..Draft::default()
    };
    for (hidden, code) in UNSEEN {
        let text = format!("Look{hidden}here");
        for (part, draft) in [
            ("instructions", told(&text)),
            ("automation's name", first(&text, "Look.")),
            ("automation's task", first("Open", &text)),
        ] {
            let refused = of(&draft, &new_bot()).unwrap_err();
            assert!(
                refused.contains(part) && refused.contains(code),
                "{refused}"
            );
        }
    }
    for text in READS_AS_IT_LOOKS {
        let proposed = of(&first(text, text), &new_bot()).unwrap();
        let shown = proposed.to_json()["parts"]["automation"].clone();
        assert_eq!(
            (&shown["name"], &shown["task"]),
            (&json!(text), &json!(text))
        );
    }
    let key = ["sk-", "proj-", &"a1B2c3D4".repeat(5)].concat();
    let secret = of(&told(&format!("Use the key {key}.")), &new_bot()).unwrap_err();
    assert!(secret.contains("looks like a key"), "{secret}");
    assert!(!secret.contains("a1B2"), "{secret}");
    assert!(of(&told("Be brief."), &new_bot()).is_ok());
    assert!(
        of(&Draft::default(), &new_bot()).is_err(),
        "nothing to show"
    );
}

/// SECURITY: whatever the page sends with it, the automation is offered no
/// orders, reports into no chat and is sent nowhere.
#[test]
fn a_proposed_automation_has_no_orders() {
    let proposal = of(&with_automation("every weekday at 15:20"), &new_bot()).unwrap();
    let (_, card) = proposal.parts().next().unwrap();
    assert_eq!(
        (&card["name"], &card["task"], &card["web_search"]),
        (&json!("Close"), &json!("Report NIFTY."), &json!(true))
    );
    let mut sent = card.clone();
    sent["trading_enabled"] = json!(true);
    sent["options"] = json!({"trading_enabled": true, "report_to": 9});
    sent["trigger"] = json!("webhook");
    let fields = saved(&proposal, &sent, now());
    assert!(!fields.options.trading_enabled);
    assert_eq!(fields.options.report_to, ReportTo::Named(ReportPlace::Main));
    assert!(fields.schedule.is_some());
    assert_eq!(fields.search_words, "watch NIFTY at the close");
}

/// "In 30 minutes" is from when the trader read it, and other words are read
/// when they save them.
#[test]
fn an_automation_runs_when_its_card_says() {
    let proposal = of(&with_automation("in 30 minutes"), &new_bot()).unwrap();
    let card = proposal.parts().next().unwrap().1.clone();
    let later = now() + Duration::minutes(20);
    let kept = saved(&proposal, &card, later);
    assert_eq!(
        kept.schedule.unwrap().to_json()["at"],
        json!("2027-01-02 10:30")
    );
    let changed = json!({"name": "Close", "task": "Report NIFTY.", "when": "in 60 minutes"});
    let changed = saved(&proposal, &changed, later);
    assert_eq!(
        changed.schedule.unwrap().to_json()["at"],
        json!("2027-01-02 11:20")
    );
    assert!(of(&with_automation("now and then"), &new_bot()).is_err());
}

/// The chats a trader has stay ordinary ones, and a second run changes nothing.
#[test]
fn the_update_keeps_the_chats_there_are() {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(
        "CREATE TABLE ag_conversation (id INTEGER PRIMARY KEY, user_id TEXT, bot_id INTEGER);
         INSERT INTO ag_conversation VALUES (1, 'trader', 3), (2, 'trader', NULL);",
    )
    .unwrap();
    store::migrate(&conn).unwrap();
    store::open_for(&conn, 1).unwrap();
    store::migrate(&conn).unwrap();
    let marks: Vec<(i64, i64, Option<String>)> = conn
        .prepare("SELECT id, setting_up, setup_proposal FROM ag_conversation ORDER BY id")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    assert_eq!(marks, [(1, 1, None), (2, 0, None)]);
}
