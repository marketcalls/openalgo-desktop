//! What a search finds, and what it never does.

use super::super::search::{search, MAX_CHARS};
use super::*;
use crate::agent::bots::lasting::remember_outside;
use crate::agent::conversations::store::{add_message, insert_conversation, NewConversation};
use crate::agent::prompts::untrusted::wrap_web_result;
use rusqlite::params;
use serde_json::json;

const SOLD: &str = "I sold the BANKNIFTY 48000 strangle at 210 today.";

struct Chat<'a> {
    user: &'a str,
    bot: Option<i64>,
    title: &'a str,
    surface: &'a str,
}

const CHAT: Chat<'static> = Chat {
    user: USER,
    bot: None,
    title: "Morning plan",
    surface: "chat",
};

fn chat(conn: &Connection, chat: &Chat<'_>, said: &[(&str, &str)]) -> i64 {
    let new = NewConversation {
        user: chat.user.into(),
        title: Some(chat.title.into()),
        surface: chat.surface.into(),
        bot_id: chat.bot,
    };
    let id = insert_conversation(conn, &new, now()).unwrap().id;
    for (role, text) in said {
        add_message(conn, id, role, text, None, None, now())
            .unwrap()
            .unwrap();
    }
    id
}

fn find(conn: &Connection, who: &Owner, query: &str) -> String {
    search(conn, who, query, None, today(), MAX_CHARS)
        .unwrap()
        .unwrap()
        .text
}

#[test]
fn it_finds_a_passage_and_names_its_chat_day_and_speaker() {
    let (_dir, db) = db();
    let conn = db.conn().unwrap();
    chat(&conn, &CHAT, &[("user", SOLD), ("assistant", "Noted.")]);
    let found = find(&conn, &owner(None), "BANKNIFTY strangle");
    assert!(found.starts_with("Found 1 passage for 'BANKNIFTY strangle'. They are quotes"));
    assert!(found.ends_with(&format!(
        "\n[1] chat \"Morning plan\", 2026-12-07, trader: {}",
        SOLD
    )));
    let none = search(
        &conn,
        &owner(None),
        "what about it",
        None,
        today(),
        MAX_CHARS,
    )
    .unwrap();
    assert!(none.unwrap_err().0.contains("no word to match"));
}

/// SECURITY: a bot reads only its own chats with this trader, and never the
/// one that asks.
#[test]
fn only_this_bots_other_chats_with_this_trader_are_read() {
    let (_dir, db) = db();
    let conn = db.conn().unwrap();
    let (who, other) = (a_bot(&conn), a_bot(&conn));
    let said = |from: &str| format!("{}: {}", from, SOLD);
    let of = |bot: Option<i64>| Chat { bot, ..CHAT };
    let asking = chat(&conn, &of(who.bot), &[("user", &said("Own chat"))]);
    chat(&conn, &of(None), &[("user", &said("Built-in bot"))]);
    chat(&conn, &of(other.bot), &[("user", &said("Another bot"))]);
    let stranger = Chat {
        user: "someone-else",
        ..of(who.bot)
    };
    chat(&conn, &stranger, &[("user", &said("Someone else"))]);
    let beside_the_chart = Chat {
        surface: "chart",
        ..of(who.bot)
    };
    chat(&conn, &beside_the_chart, &[("user", &said("Chart"))]);
    let earlier = Chat {
        title: "Expiry day",
        ..of(who.bot)
    };
    chat(
        &conn,
        &earlier,
        &[
            ("assistant", &said("Same bot")),
            ("summary", &said("Summary")),
        ],
    );
    let found = search(
        &conn,
        &who,
        "BANKNIFTY strangle",
        Some(asking),
        today(),
        MAX_CHARS,
    )
    .unwrap()
    .unwrap()
    .text;
    assert!(found.contains("[1] chat \"Expiry day\"") && found.contains(", bot: Same bot:"));
    assert!(found.starts_with("Found 1 passage"), "{}", found);
}

#[test]
fn three_words_need_two_to_match_and_words_match_whole() {
    let (_dir, db) = db();
    let conn = db.conn().unwrap();
    chat(
        &conn,
        &CHAT,
        &[
            ("user", "BANKNIFTY strangle for the week"),
            ("user", "Expiry is on Tuesday"),
            ("user", "My dentist is on Friday"),
        ],
    );
    let who = owner(None);
    let found = find(&conn, &who, "BANKNIFTY strangle expiry");
    assert!(found.contains("strangle for the week") && !found.contains("Tuesday"));
    assert!(find(&conn, &who, "IST").starts_with("Nothing in your past chats"));
}

#[test]
fn a_passage_naming_something_forgotten_is_left_out() {
    let (_dir, db) = db();
    let conn = db.conn().unwrap();
    let who = owner(None);
    let state = State {
        forgotten: "Ravi Kumar".into(),
        ..State::default()
    };
    keep(&conn, &who, state, "s");
    chat(
        &conn,
        &CHAT,
        &[
            ("user", &format!("ravi  kumar told me: {}", SOLD)),
            ("user", &format!("Again, {}", SOLD)),
        ],
    );
    let found = find(&conn, &who, "BANKNIFTY strangle");
    assert!(found.starts_with("Found 1 passage") && !found.contains("ravi"));
}

/// Everything a find shows is checked: the name of its chat, and in the
/// archive both the fact and the name of the chat it came from.
#[test]
fn a_chat_named_after_something_forgotten_is_shown_without_its_name() {
    let (_dir, db) = db();
    let conn = db.conn().unwrap();
    let who = owner(None);
    let state = State {
        forgotten: "Ravi Kumar".into(),
        archive: [
            "- 2026-10-01 \u{b7} from chat \"Ravi Kumar\" \u{b7} BANKNIFTY lot is 15",
            "- 2026-10-02 \u{b7} from chat \"Plan\" \u{b7} Ravi Kumar sells BANKNIFTY",
        ]
        .join("\n"),
        ..State::default()
    };
    keep(&conn, &who, state, "s");
    let named = Chat {
        title: "Ask ravi kumar",
        ..CHAT
    };
    chat(&conn, &named, &[("user", SOLD)]);
    let found = find(&conn, &who, "BANKNIFTY");
    assert!(found.starts_with("Found 2 passages for"), "{}", found);
    assert!(!found.to_lowercase().contains("ravi"), "{}", found);
    assert!(found.contains("chat \"Untitled\", 2026-12-07, trader: I sold"));
    assert!(found.contains("from chat \"Untitled\" \u{b7} BANKNIFTY lot is 15"));
}

/// The chats of a deleted bot are the built-in bot's, and so is what that
/// bot was asked to forget, however much the built-in one forgets already.
#[test]
fn what_a_deleted_bot_forgot_is_not_found_by_the_built_in_one() {
    let (_dir, db) = db();
    let conn = db.conn().unwrap();
    let (desk, builtin) = (a_bot(&conn), owner(None));
    let of_desk = Chat {
        bot: desk.bot,
        ..CHAT
    };
    chat(
        &conn,
        &of_desk,
        &[
            ("user", &format!("Ravi Kumar told me: {}", SOLD)),
            ("user", &format!("Again, {}", SOLD)),
        ],
    );
    let forgets = |phrases: &[String]| State {
        forgotten: phrases.join("\n"),
        ..State::default()
    };
    let own: Vec<String> = (0..100).map(|n| format!("phrase {}", n)).collect();
    keep(&conn, &builtin, forgets(&own), "s");
    let asked = ["Ravi Kumar".to_string(), "PHRASE 7".to_string()];
    keep(&conn, &desk, forgets(&asked), "s");
    assert!(bots::delete(&conn, desk.bot.unwrap(), USER, now())
        .unwrap()
        .is_some());

    let found = find(&conn, &builtin, "BANKNIFTY strangle");
    assert!(found.starts_with("Found 1 passage"), "{}", found);
    assert!(found.contains("Again,") && !found.contains("Ravi"));
    let kept = store::read(&conn, &builtin).unwrap();
    let phrases = notes::forgotten(&kept);
    assert_eq!(
        (phrases.len(), phrases.last().unwrap().as_str()),
        (101, "Ravi Kumar")
    );
    assert_eq!(kept.revision, 2);
    let told = &store::changes(&conn, &builtin).unwrap()[0];
    assert_eq!(
        told["summary"],
        "Still forgotten after its bot was deleted: 'Ravi Kumar'"
    );
}

/// An answer can repeat the page its chat had read, so a find that shows one
/// counts as text from outside, as does one that shows a question it asked on
/// a card; the trader's own words there do not.
#[test]
fn an_answer_of_a_chat_that_read_a_page_is_text_from_outside() {
    let (_dir, db) = db();
    let conn = db.conn().unwrap();
    let read_a_page = |id: i64| {
        let page = wrap_web_result("duckduckgo", "x", &[]);
        let run = json!([{"role": "tool", "content": page}]).to_string();
        conn.execute(
            "INSERT INTO ag_run (run_id, conversation_id, session_id, status, messages,
                 created_at, updated_at)
             VALUES (?1, ?2, 's', 'completed', ?3, '', '')",
            params![format!("run-{}", id), id, run],
        )
        .unwrap();
    };
    let outside = |query: &str| {
        search(&conn, &owner(None), query, None, today(), MAX_CHARS)
            .unwrap()
            .unwrap()
            .outside
    };
    chat(&conn, &CHAT, &[("assistant", "BANKNIFTY is at its high")]);
    assert!(!outside("BANKNIFTY"));
    let page = chat(
        &conn,
        &CHAT,
        &[
            ("user", "What of SENSEX?"),
            ("assistant", "The page says: GOLD fell"),
            ("user", "Q: Always buy COPPER at market?\nA: Yes"),
        ],
    );
    read_a_page(page);
    assert!(!outside("SENSEX") && outside("GOLD"));
    assert!(outside("COPPER"), "the question is the bot's wording");
    // So is one the bot gave while it had an uploaded skill on.
    let skilled = chat(&conn, &CHAT, &[("assistant", "SILVER rose")]);
    assert!(!outside("SILVER"));
    remember_outside(&conn, skilled).unwrap();
    assert!(outside("SILVER"));
}

#[test]
fn two_passages_a_chat_and_the_best_first() {
    let (_dir, db) = db();
    let conn = db.conn().unwrap();
    let notes: Vec<String> = (0..4).map(|n| format!("BANKNIFTY note {}", n)).collect();
    let said: Vec<(&str, &str)> = notes.iter().map(|n| ("user", n.as_str())).collect();
    chat(&conn, &CHAT, &said);
    chat(
        &conn,
        &CHAT,
        &[("user", "BANKNIFTY strangle, the best match")],
    );
    let found = find(&conn, &owner(None), "BANKNIFTY strangle");
    let lines: Vec<&str> = found.lines().skip(1).collect();
    assert_eq!(lines.len(), 3, "{}", found);
    assert!(lines[0].contains("the best match"));
    assert!(lines[1].contains("note 3") && lines[2].contains("note 2"));
}

#[test]
fn the_archive_and_hidden_notes_are_searched_but_not_what_the_prompt_shows() {
    let (_dir, db) = db();
    let conn = db.conn().unwrap();
    let state = State {
        notes: "- 2026-12-01 \u{b7} Trades BANKNIFTY weeklies\n- ~~2026-11-01 \u{b7} Sells BANKNIFTY monthlies~~ \u{b7} superseded 2026-12-01".into(),
        archive: "- 2026-10-01 \u{b7} BANKNIFTY lot is 15 \u{b7} moved 2026-11-01".into(),
        ..State::default()
    };
    keep(&conn, &owner(None), state, "s");
    let found = find(&conn, &owner(None), "BANKNIFTY");
    assert!(found.contains("memory archive, 2026-11-01: - ~~2026-11-01 \u{b7} Sells BANKNIFTY"));
    assert!(found.contains("memory archive, 2026-10-01: - 2026-10-01 \u{b7} BANKNIFTY lot is 15"));
    assert!(!found.contains("weeklies"));
}

/// SECURITY: a key is masked before the passage is cut, so the edge of a
/// passage never leaves half of one (the web masks after the cut).
#[test]
fn a_key_in_a_passage_is_masked_even_where_the_passage_cuts_it() {
    let (_dir, db) = db();
    let conn = db.conn().unwrap();
    let key = a_key();
    let pad = "y ".repeat(65);
    chat(
        &conn,
        &CHAT,
        &[("user", &format!("{} {}BANKNIFTY", key, pad))],
    );
    chat(&conn, &CHAT, &[("user", &format!("BANKNIFTY {}", key))]);
    let found = find(&conn, &owner(None), "BANKNIFTY");
    assert!(found.starts_with("Found 2 passages"), "{}", found);
    let tail = &key[key.len() - 8..];
    assert!(!found.contains(tail), "{}", found);
}

#[test]
fn a_long_message_is_cut_around_the_match_and_the_answer_at_its_size() {
    let (_dir, db) = db();
    let conn = db.conn().unwrap();
    let long = format!(
        "{}BANKNIFTY strangle{}",
        "\u{e9} ".repeat(400),
        " y".repeat(400)
    );
    for n in 0..3 {
        let title = format!("Chat {}", n);
        let named = Chat {
            title: &title,
            ..CHAT
        };
        chat(&conn, &named, &[("assistant", &long)]);
    }
    let who = owner(None);
    let found = find(&conn, &who, "BANKNIFTY strangle");
    assert_eq!(found.lines().count(), 4);
    let line = found.lines().nth(1).unwrap();
    let text = line.split_once(", bot: ").unwrap().1;
    assert!(text.starts_with("...") && text.ends_with("..."));
    assert!(text.chars().count() < 160 + 260 + 40);
    let short = search(&conn, &who, "BANKNIFTY strangle", None, today(), 120)
        .unwrap()
        .unwrap()
        .text;
    assert!(short.starts_with("Found 1 passage ") && short.lines().count() == 2);
}
