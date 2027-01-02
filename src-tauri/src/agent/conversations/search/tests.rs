//! The web's `test/test_agent_search.py`, on the store and through the
//! routes.

use super::super::store::{
    add_message, beside_chart, create_conversation, list_messages, migrate, migrate_identity,
    rows_back_to,
};
use super::*;
use crate::agent::chat::tests::{harness, Harness};
use axum::http::StatusCode;
use chrono::{DateTime, TimeZone, Utc};
use serde_json::json;

const USER: &str = "trader";

fn db() -> Connection {
    let c = Connection::open_in_memory().unwrap();
    migrate(&c).unwrap();
    migrate_identity(&c).unwrap();
    beside_chart::migrate(&c).unwrap();
    crate::agent::follow_ups::store::migrate(&c).unwrap();
    crate::agent::unattended::store::migrate(&c).unwrap();
    c
}

fn t0() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 14, 9, 0, 0).unwrap()
}

/// A chat of `user` with its turns, all written at once.
fn chat_of(c: &Connection, user: &str, title: &str, surface: &str, turns: &[(&str, &str)]) -> i64 {
    let id = create_conversation(c, user, Some(title), surface, t0())
        .unwrap()
        .id;
    for (role, content) in turns {
        add_message(c, id, role, content, None, None, t0()).unwrap();
    }
    id
}

fn chat(c: &Connection, title: &str, turns: &[(&str, &str)]) -> i64 {
    chat_of(c, USER, title, "chat", turns)
}

fn hits(c: &Connection, asked: &str) -> Vec<Hit> {
    search(c, USER, asked, &[], LIMIT).unwrap()
}

/// The title and the line of each hit.
fn found(c: &Connection, asked: &str) -> Vec<(String, String)> {
    hits(c, asked)
        .into_iter()
        .map(|hit| (hit.title.unwrap_or_default(), hit.line.snippet))
        .collect()
}

fn line(content: &str, asked: &str) -> Line {
    line_around(content, finder(asked).as_ref())
}

/// The part of a line the page marks, sliced as the page slices it.
fn marked(line: &Line) -> String {
    let units: Vec<u16> = line.snippet.encode_utf16().collect();
    String::from_utf16(&units[line.match_start..line.match_start + line.match_length]).unwrap()
}

#[test]
fn a_match_in_a_long_message_shows_with_what_is_around_it() {
    let content = format!(
        "{} NIFTY closed higher {}",
        "a".repeat(200),
        "b".repeat(200)
    );
    let shown = line(&content, "nifty");
    assert!(shown.snippet.starts_with(ELLIPSIS) && shown.snippet.ends_with(ELLIPSIS));
    assert_eq!(marked(&shown), "NIFTY");
    assert_eq!(
        shown.snippet.len(),
        BEFORE + AFTER + "NIFTY".len() + 2 * ELLIPSIS.len()
    );
}

#[test]
fn a_match_near_the_start_has_nothing_cut_before_it() {
    let shown = line("NIFTY closed higher", "nifty");
    assert_eq!(shown.snippet, "NIFTY closed higher");
    assert_eq!((shown.match_start, shown.match_length), (0, 5));
}

#[test]
fn line_breaks_read_as_one_space() {
    let shown = line("Levels:\n\n- 24,500\n- BANKNIFTY", "bank");
    assert_eq!(shown.snippet, "Levels: - 24,500 - BANKNIFTY");
    assert_eq!(marked(&shown), "BANK");
}

/// The page slices text in UTF-16 units: an emoji is two of them and one
/// character, a Hindi letter one.
#[test]
fn the_match_is_marked_after_an_emoji_and_in_hindi() {
    assert_eq!(marked(&line("\u{1F4C8} up: NIFTY", "nifty")), "NIFTY");
    let hindi = "\u{0928}\u{093F}\u{092B}\u{094D}\u{091F}\u{0940}";
    assert_eq!(marked(&line(&format!("Kal {} badha", hindi), hindi)), hindi);
}

#[test]
fn a_match_only_the_database_sees_shows_the_start_with_nothing_marked() {
    let content = format!("Up  today {}", "b".repeat(200));
    let shown = line(&content, "elsewhere");
    assert!(shown.snippet.starts_with("Up today bbb") && shown.snippet.ends_with(ELLIPSIS));
    assert_eq!((shown.match_start, shown.match_length), (0, 0));
}

#[test]
fn questions_and_answers_are_found_newest_first_whatever_their_case() {
    let c = db();
    let (asked, answered) = ("How did nifty close?", "NIFTY closed at 24,500.");
    chat(&c, "Monday", &[("user", asked), ("assistant", answered)]);
    chat(&c, "Tuesday", &[("user", "And Nifty today?")]);
    let of = |title: &str, line: &str| (title.to_string(), line.to_string());
    assert_eq!(
        found(&c, "NIFTY"),
        [
            of("Tuesday", "And Nifty today?"),
            of("Monday", answered),
            of("Monday", asked),
        ]
    );
}

#[test]
fn a_hit_names_its_chat_message_and_match() {
    let c = db();
    let id = chat(&c, "Monday", &[("user", "Is BANKNIFTY weak?")]);
    let all = hits(&c, "banknifty");
    let hit = &all[0];
    assert_eq!(all.len(), 1);
    assert_eq!(marked(&hit.line), "BANKNIFTY");
    assert_eq!(
        serde_json::to_value(hit).unwrap(),
        json!({
            "conversation_id": id,
            "message_id": list_messages(&c, id, 500).unwrap()[0].id,
            "role": "user",
            "origin": null,
            "created_at": "2026-12-14T09:00:00+00:00",
            "snippet": "Is BANKNIFTY weak?",
            "match_start": 3,
            "match_length": 9,
            "title": "Monday",
            "bot_id": null,
            "surface": "chat",
            "opened_on": null,
        })
    );
}

/// The page names who wrote a line: a check-back's opening is not the
/// trader's words.
#[test]
fn a_hit_says_when_openalgo_wrote_the_message() {
    let c = db();
    chat(
        &c,
        "Monday",
        &[("user", "Has NIFTY held?"), ("user", "NIFTY?")],
    );
    c.execute(
        "UPDATE ag_message SET origin = 'check_back' WHERE content LIKE 'Has%'",
        [],
    )
    .unwrap();
    let origins: Vec<_> = hits(&c, "nifty").into_iter().map(|h| h.origin).collect();
    assert_eq!(origins, [None, Some("check_back".into())]);
}

#[test]
fn another_users_chats_are_never_searched() {
    let c = db();
    chat(&c, "Mine", &[("user", "NIFTY levels")]);
    chat_of(
        &c,
        "someone-else",
        "Theirs",
        "chat",
        &[("user", "NIFTY levels")],
    );
    assert_eq!(
        found(&c, "nifty"),
        [("Mine".to_string(), "NIFTY levels".to_string())]
    );
}

#[test]
fn wildcards_and_backslashes_are_searched_as_typed() {
    let c = db();
    let asked = ("user", "Up 50% on SBIN_EQ at C:\\data");
    chat(&c, "Odd", &[asked, ("assistant", "Up 500 on SBINXEQ")]);
    for typed in ["50%", "SBIN_EQ", "C:\\data"] {
        assert_eq!(hits(&c, typed).len(), 1, "{}", typed);
    }
}

#[test]
fn one_letter_finds_nothing() {
    let c = db();
    chat(&c, "Monday", &[("user", "a question")]);
    assert!(hits(&c, "a").is_empty() && hits(&c, "  q ").is_empty());
}

#[test]
fn tool_calls_and_summaries_are_not_searched() {
    let c = db();
    let id = chat(&c, "Monday", &[("user", "Quote please")]);
    let tools = json!([{"name": "get_quote", "args": "NIFTY"}]);
    add_message(&c, id, "assistant", "Done.", Some(&tools), None, t0()).unwrap();
    add_message(
        &c,
        id,
        "compaction",
        "Summary: NIFTY talk",
        None,
        None,
        t0(),
    )
    .unwrap();
    assert!(hits(&c, "nifty").is_empty());
}

#[test]
fn a_surface_narrows_the_chats_searched_and_a_limit_the_hits() {
    let c = db();
    chat(&c, "Typed", &[("user", "NIFTY 1"), ("user", "NIFTY 2")]);
    chat_of(&c, USER, "Spoken", "voice", &[("user", "NIFTY?")]);
    // The web's `test_a_trading_panel_chat_is_searched_with_the_typed_chats`.
    chat_of(&c, USER, "Trading", "chart", &[("user", "NIFTY?")]);
    let typed = search(&c, USER, "nifty", &["chat".to_string()], LIMIT).unwrap();
    assert!(typed.iter().all(|hit| hit.surface == "chat") && typed.len() == 3);
    let beside: Vec<_> = typed.iter().filter(|hit| hit.opened_on.is_some()).collect();
    assert_eq!(beside.len(), 1);
    assert_eq!(beside[0].title.as_deref(), Some("Trading"));
    assert_eq!(search(&c, USER, "nifty", &[], 1).unwrap().len(), 1);
}

#[test]
fn a_chat_opens_far_enough_back_to_show_an_older_message() {
    let c = db();
    let asked: Vec<String> = (0..8).map(|i| format!("Question {}", i)).collect();
    let turns: Vec<(&str, &str)> = asked.iter().map(|q| ("user", q.as_str())).collect();
    let id = chat(&c, "Long", &turns);
    let all = list_messages(&c, id, 500).unwrap();
    let back = |message: i64, most: i64| rows_back_to(&c, id, message, 3, most).unwrap();
    let shown = list_messages(&c, id, back(all[1].id, 5000)).unwrap();
    assert_eq!(shown, all[1..]);
    assert_eq!(back(all[7].id, 5000), 3, "one already shown");
    assert_eq!(back(all[0].id, 5), 5, "never more than that");
}

fn asked_before(h: &Harness, title: &str, turns: &[(&str, &str)]) -> i64 {
    chat(&h.ctx().sqlite.conn().unwrap(), title, turns)
}

async fn get(h: &Harness, path: &str) -> (StatusCode, Value) {
    h.json("GET", &format!("/agent/api/conversations{}", path), None)
        .await
}

#[tokio::test]
async fn the_route_answers_the_traders_hits_and_refuses_what_it_cannot_read() {
    let h = harness(vec![]).await;
    asked_before(&h, "Monday", &[("user", "How did NIFTY close?")]);
    let (s, v) = get(&h, "/search?q=nifty&surface=chat,voice").await;
    assert_eq!(s, StatusCode::OK, "{}", v);
    assert_eq!(v["data"][0]["title"], "Monday");
    for (query, message) in [
        ("q=nifty&limit=many", "limit must be a whole number"),
        ("q=nifty&surface=desk", "surface must be one of"),
    ] {
        let (s, v) = get(&h, &format!("/search?{}", query)).await;
        assert_eq!(s, StatusCode::BAD_REQUEST);
        assert!(v["message"].as_str().unwrap().contains(message), "{}", v);
    }
}

/// Nothing found and could not look are two different answers.
#[tokio::test]
async fn a_search_that_could_not_be_made_says_so() {
    let h = harness(vec![]).await;
    let conn = h.ctx().sqlite.conn().unwrap();
    conn.execute_batch("PRAGMA foreign_keys=OFF; DROP TABLE ag_message;")
        .unwrap();
    drop(conn);
    let (s, v) = get(&h, "/search?q=nifty").await;
    assert_eq!(s, StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(
        v["message"],
        "Could not search your chats. Try again in a moment."
    );
}

#[tokio::test]
async fn a_chat_opened_through_an_older_message_includes_it() {
    let h = harness(vec![]).await;
    let asked: Vec<String> = (0..502).map(|i| format!("Question {}", i)).collect();
    let turns: Vec<(&str, &str)> = asked.iter().map(|q| ("user", q.as_str())).collect();
    let id = asked_before(&h, "Long", &turns);
    let first = |v: &Value| v["messages"][0]["content"].clone();
    let (_, v) = get(&h, &format!("/{}", id)).await;
    assert_eq!(first(&v), "Question 2");
    let second = v["messages"][0]["id"].as_i64().unwrap() - 1;
    let (s, v) = get(&h, &format!("/{}?through={}", id, second)).await;
    assert_eq!((s, first(&v)), (StatusCode::OK, json!("Question 1")));
    let (s, v) = get(&h, &format!("/{}?through=first", id)).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert_eq!(v["message"], "through must be a message id");
}
