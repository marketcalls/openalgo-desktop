//! A new bot sets itself up in its first chat (the web's
//! `test/test_agent_bot_setup.py`). Here it only proposes, and the trader
//! saves each part on a card: what it proposed changes nothing by itself, a
//! card is answered once, and no answer but one in that chat can make one.

use super::bots::{change, made, prompt_of, tools_of};
use super::live::{chat_of, idle};
use super::quick_model::{with_quick, CHOSEN, QUICK};
use super::*;
use crate::agent::bots::lasting::Asker;
use crate::agent::bots::setup::proposal::{Chat, Draft};
use crate::agent::bots::setup::service::propose;
use crate::agent::bots::setup::NEW_CHAT_ONLY;
use crate::agent::bots::store::Owner;
use crate::agent::bots::tests::page::{self, answered};
use crate::agent::tools::{bot_setup, memory, routines, TOOLKITS};
use crate::agent::unattended::{StartedFor, TurnOrigin};

const STREAM: &str = "/agent/api/chat/stream";
const TITLE: &str = "SETTING YOURSELF UP";
const RULES: &str = "Report NIFTY open interest at 15:20.";

/// What the bots of these tests can be given, and a page to read.
const GROUPS: &[ToolGroup] = &[
    ToolGroup {
        key: "page",
        surfaces: Surfaces::ALL,
        requires: &[],
        order: 10,
        description: "Read the page.",
        build: page::page,
    },
    memory::GROUP,
    routines::GROUP,
    bot_setup::GROUP,
];

fn said() -> Reply {
    Reply::Text(vec!["The card waits for you."])
}

fn proposes(args: Value) -> Reply {
    Reply::Calls(vec![("c1", bot_setup::TOOL, args.to_string())])
}

/// Everything a bot can propose.
fn everything() -> Value {
    json!({
        "name": "NIFTY desk", "description": "Watches NIFTY options", "instructions": RULES,
        "tools": ["memory"],
        "automation": {"name": "Close", "task": "Report NIFTY.", "when": "every weekday at 15:20"},
    })
}

async fn ask(h: &Harness, body: Value) -> (StatusCode, Vec<Value>, Value) {
    let mut asked = json!({"message": "Watching the market for me"});
    for (field, value) in body.as_object().unwrap() {
        asked[field] = value.clone();
    }
    let (s, frames, raw) = h.chat(STREAM, asked).await;
    idle(h).await;
    (s, frames, serde_json::from_str(&raw).unwrap_or_default())
}

/// A new bot, and the chat the trader opened for it to set itself up in, in
/// which it answered with `script`.
struct New {
    h: Harness,
    bot: i64,
    chat: i64,
}

async fn setting_up(script: Vec<Reply>) -> New {
    let h = harness(script).await;
    h.ctx().agent.set_toolkits(GROUPS);
    let bot = made(&h, json!({"name": "Desk"})).await;
    let (s, frames, v) = ask(&h, json!({"bot_id": bot, "setup": true})).await;
    assert_eq!(s, StatusCode::OK, "{}", v);
    let chat = frames[0]["conversation_id"].as_i64().unwrap();
    New { h, bot, chat }
}

impl New {
    async fn bot(&self) -> Value {
        let (_, v) = self.h.json("GET", "/agent/api/bots", None).await;
        let bots = v["data"].as_array().unwrap();
        bots.iter().find(|b| b["id"] == self.bot).unwrap().clone()
    }

    async fn automations(&self) -> Vec<Value> {
        let path = "/agent/api/bots/all/routines";
        let (_, v) = self.h.json("GET", path, None).await;
        v["data"].as_array().unwrap().clone()
    }

    fn path(&self) -> String {
        format!("/agent/api/conversations/{}/setup", self.chat)
    }

    /// The card as the page reads it.
    async fn card(&self) -> Value {
        let (s, v) = self.h.json("GET", &self.path(), None).await;
        assert_eq!(s, StatusCode::OK, "{}", v);
        v["data"].clone()
    }

    async fn press(&self, card: &Value, part: &str, action: &str, value: Value) -> (u16, Value) {
        let body = json!({"proposal": card["id"], "part": part, "action": action, "value": value});
        let (s, v) = self.h.json("POST", &self.path(), Some(body)).await;
        (s.as_u16(), v)
    }

    /// Save a part as it was proposed.
    async fn save(&self, card: &Value, part: &str) -> (u16, Value) {
        let value = card["parts"][part].clone();
        self.press(card, part, "save", value).await
    }
}

fn offered(h: &Harness, n: usize) -> bool {
    let told = prompt_of(h, n).contains(TITLE);
    let has = tools_of(h, n).contains(&bot_setup::TOOL.to_string());
    assert_eq!(told, has, "told of a tool it has, and only then");
    has
}

async fn chats(h: &Harness) -> usize {
    let (_, v) = h.json("GET", "/agent/api/conversations", None).await;
    v["data"].as_array().unwrap().len()
}

/// The web's `TestStartingSetup`: the chat is marked, each answer in it is part
/// of the setup until the bot has instructions, and no other chat's is.
#[tokio::test]
async fn a_pick_opens_a_chat_that_sets_the_bot_up_until_it_has_instructions() {
    let new = setting_up(vec![said(), said(), said(), said(), said()]).await;
    let h = &new.h;
    assert_eq!(chat_of(h, new.chat).await["data"]["setting_up"], true);
    assert!(offered(h, 0));
    ask(h, json!({"conversation_id": new.chat})).await;
    assert!(offered(h, 1));
    let (_, frames, _) = ask(h, json!({"bot_id": new.bot})).await;
    let other = frames[0]["conversation_id"].as_i64().unwrap();
    assert_eq!(chat_of(h, other).await["data"]["setting_up"], false);
    assert!(!offered(h, 2), "an ordinary chat of the same bot");

    change(h, new.bot, json!({"instructions": RULES})).await;
    ask(h, json!({"conversation_id": new.chat})).await;
    assert!(!offered(h, 3));
    // It works once: taken away again, the bot is not set up a second time.
    change(h, new.bot, json!({"instructions": ""})).await;
    ask(h, json!({"conversation_id": new.chat})).await;
    assert!(!offered(h, 4));
}

/// The web's `TestRefusingSetup`: a refusal opens no chat and asks no model.
#[tokio::test]
async fn a_bot_that_cannot_set_itself_up_opens_no_chat() {
    let h = harness(vec![said()]).await;
    h.ctx().agent.set_toolkits(GROUPS);
    let set_up = made(&h, json!({"name": "Desk", "description": "Options"})).await;
    let fresh = made(&h, json!({"name": "New"})).await;
    for (body, status, words) in [
        (
            json!({"bot_id": set_up, "setup": true}),
            409,
            "is already set up",
        ),
        (json!({"setup": true}), 409, "built-in bot has no setup"),
        (
            json!({"bot_id": fresh, "setup": "yes"}),
            400,
            "true or false",
        ),
        (
            json!({"bot_id": fresh, "setup": true, "surface": "voice"}),
            400,
            "from the chat",
        ),
    ] {
        let (s, _, v) = ask(&h, body).await;
        let message = v["message"].as_str().unwrap();
        assert!(s.as_u16() == status && message.contains(words), "{message}");
    }
    assert_eq!((chats(&h).await, h.fake.sent().len()), (0, 0));

    let (_, frames, _) = ask(&h, json!({"bot_id": fresh})).await;
    let open = json!({"conversation_id": frames[0]["conversation_id"], "setup": true});
    let (s, _, v) = ask(&h, open).await;
    assert_eq!((s.as_u16(), &v["message"]), (409, &json!(NEW_CHAT_ONLY)));
    assert_eq!(h.fake.sent().len(), 1);
}

/// SECURITY: a proposal changes nothing. Each part is saved by the trader's
/// press, as the card shows it, and once.
#[tokio::test]
async fn nothing_is_saved_until_the_trader_saves_it() {
    let new = setting_up(vec![proposes(everything()), said()]).await;
    let h = &new.h;
    let before = new.bot().await;
    assert_eq!(
        (
            &before["name"],
            &before["instructions"],
            &before["toolkits"]
        ),
        (&json!("Desk"), &Value::Null, &Value::Null)
    );
    assert!(new.automations().await.is_empty());
    assert!(answered(h, 1).contains("Nothing is saved until the trader saves it"));
    let card = new.card().await;
    assert_eq!(card["reason"], Value::Null);
    assert_eq!(card["answers"], json!({}));
    // What the trader typed is kept for the automation, and is no one's to read.
    assert!(card.get("typed").is_none());

    // The card of the answer is the one the page reads.
    let stored = chat_of(h, new.chat).await;
    let drawn = stored["messages"][1].to_string();
    assert!(drawn.contains(card["id"].as_str().unwrap()), "{drawn}");

    for part in ["name", "description", "instructions", "tools", "automation"] {
        let (s, v) = new.save(&card, part).await;
        assert_eq!(s, 200, "{}", v);
        assert!(v["data"]["answers"][part]["saved"] != Value::Null, "{}", v);
        let (s, v) = new.save(&card, part).await;
        assert_eq!(s, 409, "{part} is saved once: {v}");
    }
    let after = new.bot().await;
    assert_eq!(
        (
            &after["name"],
            &after["description"],
            &after["instructions"]
        ),
        (
            &json!("NIFTY desk"),
            &json!("Watches NIFTY options"),
            &json!(RULES)
        )
    );
    assert_eq!(after["toolkits"], json!(["memory"]));
    assert_eq!(after["may_trade"], false);
    let made = new.automations().await;
    assert_eq!(made.len(), 1);
    assert_eq!(made[0]["bot_id"], json!(new.bot));
    assert_eq!(made[0]["options"]["trading_enabled"], false);
    let changes = format!("/agent/api/bots/{}/changes", new.bot);
    let (_, v) = h.json("GET", &changes, None).await;
    assert!(v["data"]
        .as_array()
        .unwrap()
        .iter()
        .all(|c| c["actor"] == "person"));
}

/// A part is saved as the trader changed it, or left out; what the card
/// cannot save says why and waits on.
#[tokio::test]
async fn a_part_is_changed_or_left_out() {
    let new = setting_up(vec![proposes(everything()), said()]).await;
    let card = new.card().await;
    let (s, v) = new
        .press(&card, "instructions", "save", json!("Answer in two lines."))
        .await;
    assert_eq!(s, 200, "{}", v);
    assert_eq!(
        v["data"]["answers"]["instructions"],
        json!({"saved": "Answer in two lines."})
    );
    let (s, v) = new.press(&card, "name", "leave", Value::Null).await;
    assert_eq!((s, &v["data"]["answers"]["name"]), (200, &json!("left")));
    assert_eq!(new.save(&card, "name").await.0, 409);

    let key = ["sk-", "proj-", &"a1B2c3D4".repeat(5)].concat();
    for (part, value) in [
        ("description", json!("  ")),
        ("description", json!("Watches\u{200b} NIFTY")),
        ("tools", json!(["memory", "orders"])),
        ("tools", Value::Null),
        (
            "automation",
            json!({"name": "Close", "task": "Report.", "when": "sometime"}),
        ),
        (
            "automation",
            json!({"name": "Close", "task": format!("Use {key}."), "when": "weekdays at 15:20"}),
        ),
        (
            "automation",
            json!({"name": "Clo\u{200b}se", "task": "Report.", "when": "weekdays at 15:20"}),
        ),
        ("may_trade", json!(true)),
        ("model_id", json!(1)),
    ] {
        let (s, v) = new.press(&card, part, "save", value.clone()).await;
        assert_eq!(s, 400, "{part} {value}: {v}");
        let why = v["message"].as_str().unwrap();
        assert!(!why.contains("the trader"), "told to the trader: {why}");
    }
    let bot = new.bot().await;
    assert_eq!(
        (&bot["name"], &bot["instructions"], &bot["toolkits"]),
        (&json!("Desk"), &json!("Answer in two lines."), &Value::Null)
    );
    assert!(new.automations().await.is_empty());
    assert_eq!(
        new.save(&card, "description").await.0,
        200,
        "it still waits"
    );
}

/// A newer card takes the older one's place, and instructions the trader wrote
/// meanwhile are not written over.
#[tokio::test]
async fn only_the_newest_card_is_answered_and_never_over_the_traders_own_words() {
    let second = json!({"instructions": "Second.", "description": "Second"});
    let script = vec![proposes(everything()), said(), proposes(second), said()];
    let new = setting_up(script).await;
    let first = new.card().await;
    ask(&new.h, json!({"conversation_id": new.chat})).await;
    let newest = new.card().await;
    assert_ne!(first["id"], newest["id"]);
    assert_eq!(new.save(&first, "instructions").await.0, 409);

    change(&new.h, new.bot, json!({"instructions": "My own."})).await;
    assert_eq!(new.save(&newest, "instructions").await.0, 409);
    assert_eq!(new.bot().await["instructions"], "My own.");
    assert_eq!(new.save(&newest, "description").await.0, 200);
}

/// SECURITY: it cannot ask for orders, a model or a tool it has not, in any
/// words, and a call with them draws no card.
#[tokio::test]
async fn orders_and_trading_are_no_part_of_a_proposal() {
    let reaches = json!({"may_trade": true, "paper": false, "model_id": 1, "connectors": ["x"],
        "trading_enabled": true, "toolkits": ["orders"]});
    let orders = json!({"instructions": RULES, "tools": ["orders"]});
    let named: Vec<String> = reaches.as_object().unwrap().keys().cloned().collect();
    let new = setting_up(vec![proposes(reaches), proposes(orders), said()]).await;
    let refused = answered(&new.h, 1);
    assert!(
        refused.contains("propose_setup was not run because its arguments were refused"),
        "{refused}"
    );
    let (_, not_taken) = refused.split_once("Not arguments of this tool: ").unwrap();
    for name in named {
        assert!(not_taken.contains(&name), "{name}: {refused}");
    }
    assert!(answered(&new.h, 2).contains("given only in its panel: orders."));
    assert_eq!(new.card().await, Value::Null);
    let bot = new.bot().await;
    assert_eq!(
        (&bot["may_trade"], &bot["toolkits"]),
        (&json!(false), &Value::Null)
    );
}

/// SECURITY: a page the chat has read, now or before, may have asked for it,
/// and the card says so.
#[tokio::test]
async fn a_card_says_when_the_chat_has_read_text_from_outside() {
    let read = Reply::Calls(vec![("p", "read_page", "{}".into())]);
    let script = vec![
        read,
        proposes(everything()),
        said(),
        proposes(everything()),
        said(),
    ];
    let new = setting_up(script).await;
    for _ in 0..2 {
        let card = new.card().await;
        let reason = card["reason"].as_str().unwrap();
        assert!(
            reason.starts_with("This chat has read a web page"),
            "{reason}"
        );
        ask(&new.h, json!({"conversation_id": new.chat})).await;
    }
}

/// Said aloud, or asked on for the trader by OpenAlgo itself, the chat sets
/// nothing up.
#[tokio::test]
async fn only_the_traders_typed_question_sets_a_bot_up() {
    let new = setting_up(vec![said(), said()]).await;
    ask(
        &new.h,
        json!({"conversation_id": new.chat, "surface": "voice"}),
    )
    .await;
    assert!(!offered(&new.h, 1));

    let scope = |setting_up, started| {
        let mut ctx = crate::agent::tools::testing::ctx(
            new.h.ctx().clone(),
            crate::agent::contract::tool::Surface::Chat,
            crate::agent::contract::tool::Capabilities::default(),
        );
        ctx.scope.setting_up = setting_up;
        ctx.unattended = started;
        (bot_setup::GROUP.build)(&ctx).len()
    };
    let routine = StartedFor {
        origin: TurnOrigin::Routine,
        row: 1,
    };
    assert_eq!(
        (
            scope(true, None),
            scope(false, None),
            scope(true, Some(routine))
        ),
        (1, 0, 0)
    );
}

/// What a bot calls with is checked when it calls: instructions it was given
/// while it answered end its setup, another of its chats is not the one, and
/// what the save would refuse is never shown.
#[tokio::test]
async fn a_proposal_is_checked_when_it_is_made() {
    let new = setting_up(vec![said(), said()]).await;
    let (_, frames, _) = ask(&new.h, json!({"bot_id": new.bot})).await;
    let other = frames[0]["conversation_id"].as_i64().unwrap();
    let propose = |chat, draft| {
        let asker = Asker {
            owner: Owner {
                user: USER.into(),
                bot: Some(new.bot),
            },
            conversation: Some(chat),
            outside: false,
            uploaded_skill: false,
            unattended: false,
            approved: None,
        };
        let typed = Chat {
            typed: "Watch NIFTY".into(),
            web_search: false,
        };
        propose(new.h.ctx(), asker, draft, typed)
    };
    let rules = || Draft {
        instructions: RULES.into(),
        ..Draft::default()
    };
    let long = Draft {
        description: "x".repeat(301),
        ..Draft::default()
    };
    let refused = propose(new.chat, long).await.unwrap_err();
    assert!(refused.contains("longer than 300"), "{refused}");
    assert!(propose(other, rules()).await.is_err());
    assert!(propose(new.chat, rules()).await.is_ok());
    change(&new.h, new.bot, json!({"instructions": "My own."})).await;
    let refused = propose(new.chat, rules()).await.unwrap_err();
    assert!(refused.contains("not setting yourself up"), "{refused}");
}

/// An archived bot is changed by nothing, its setup card included.
#[tokio::test]
async fn the_card_of_an_archived_bot_saves_nothing() {
    let new = setting_up(vec![proposes(everything()), said()]).await;
    let card = new.card().await;
    change(&new.h, new.bot, json!({"archived": true})).await;
    for part in ["instructions", "automation"] {
        assert_eq!(new.save(&card, part).await.0, 409, "{part}");
    }
    change(&new.h, new.bot, json!({"archived": false})).await;
    assert_eq!(new.bot().await["instructions"], Value::Null);
    assert!(new.automations().await.is_empty());
    assert_eq!(new.save(&card, "instructions").await.0, 200);
}

/// Its chats are the built-in bot's once the bot is deleted, which a card of
/// it must not change, and which sets nothing up in them; and a chat without a
/// card has none.
#[tokio::test]
async fn a_card_goes_with_its_bot() {
    let new = setting_up(vec![proposes(everything()), said(), said()]).await;
    let card = new.card().await;
    let path = format!("/agent/api/bots/{}", new.bot);
    let (s, _) = new.h.json("DELETE", &path, None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(new.save(&card, "instructions").await.0, 404);
    assert_eq!(new.card().await, Value::Null);
    ask(&new.h, json!({"conversation_id": new.chat})).await;
    assert!(!offered(&new.h, 2));
    let gone = New { chat: 99, ..new };
    assert_eq!(gone.h.json("GET", &gone.path(), None).await.0, 404);
}

/// The web's `test_a_setup_turn_is_never_moved_to_the_quick_model`.
#[tokio::test]
async fn a_bot_sets_itself_up_with_the_model_it_was_given() {
    let h = with_quick(vec![said(), said()]).await;
    h.ctx().agent.set_toolkits(TOOLKITS);
    let bot = made(&h, json!({"name": "Desk"})).await;
    let question = json!("What is a covered call?");
    ask(
        &h,
        json!({"bot_id": bot, "setup": true, "message": question}),
    )
    .await;
    ask(&h, json!({"bot_id": bot, "message": question})).await;
    let models: Vec<Value> = h.fake.sent().iter().map(|r| r["model"].clone()).collect();
    assert_eq!(models, [json!(CHOSEN), json!(QUICK)]);
    // Among all of a bot's tools it is sent whole, as its section names it.
    assert!(offered(&h, 0));
}
