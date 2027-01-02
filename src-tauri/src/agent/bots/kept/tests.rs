//! The web's `test/test_agent_turn_context.py`, with what the desktop holds
//! besides: nothing that was taken away is told again, whoever took it.

use super::*;
use crate::agent::bots::learned_skills::store as skills;
use crate::agent::bots::learned_skills::Rules;
use crate::agent::bots::memory::store as notes;
use crate::agent::bots::memory::store::{Actor, Change, Outcome};
use crate::agent::bots::memory::State;
use crate::state::testing::{build, TestCtx};
use chrono::{DateTime, TimeZone, Utc};

const USER: &str = "trader";
const MINUTE: Duration = Duration::from_secs(60);

/// A trader's built-in bot, a moment to count from, and its chats.
struct Desk {
    t: TestCtx,
    start: Instant,
}

impl Desk {
    fn new() -> Desk {
        let day = Utc.with_ymd_and_hms(2026, 12, 7, 4, 30, 0).unwrap();
        Desk {
            t: build(crate::brokers::BrokerRegistry::new(), day),
            start: Instant::now(),
        }
    }

    fn owner(&self) -> Owner {
        Owner {
            user: USER.into(),
            bot: None,
        }
    }

    fn now(&self) -> DateTime<Utc> {
        self.t.ctx.now()
    }

    /// What chat `id`, made on `made`, is told `minutes` after the start by a
    /// bot of `scope`.
    fn told_as(&self, id: i64, made: &str, minutes: u32, scope: &BotScope) -> String {
        let chat = Conversation {
            id,
            user_id: USER.into(),
            title: None,
            surface: "chat".into(),
            session_id: None,
            bot_id: scope.bot_id,
            model_id: None,
            kind: None,
            routine_id: None,
            opened_on: None,
            setting_up: false,
            created_at: made.into(),
            updated_at: made.into(),
        };
        let conn = self.t.ctx.sqlite.conn().unwrap();
        let asked = self.start + MINUTE * minutes;
        let found = sections_at(&self.t.ctx, &conn, &chat, scope, Surface::Chat, asked);
        let kept = found.iter().filter(|s| s.key != "memory_rules");
        kept.map(PromptSection::render)
            .collect::<Vec<_>>()
            .join("\n\n")
    }

    fn told(&self, chat: i64, minutes: u32) -> String {
        self.told_as(chat, "2026-12-07", minutes, &BotScope::default())
    }

    /// The notes as `actor` leaves them.
    fn notes(&self, actor: Actor, lines: &[&str]) {
        let conn = self.t.ctx.sqlite.conn().unwrap();
        let before = notes::read(&conn, &self.owner()).unwrap();
        let after = State {
            notes: lines.join("\n"),
            ..before
        };
        let written = notes::write(&conn, &self.owner(), &after, &change(actor), self.now());
        assert!(matches!(written.unwrap(), Outcome::Saved(_)));
    }

    /// A learned skill as `actor` leaves it; deleted with no description.
    fn skill(&self, actor: Actor, name: &str, description: Option<&str>) {
        let conn = self.t.ctx.sqlite.conn().unwrap();
        let owner = self.owner();
        let known = skills::list(&conn, &owner).unwrap();
        let revision = known.iter().find(|s| s.name == name);
        let after = description.map(|description| Rules {
            description: description.into(),
            body: "1. Be short.".into(),
        });
        let written = skills::write(
            &conn,
            &owner,
            name,
            after.as_ref(),
            revision.map_or(0, |s| s.revision),
            &change(actor),
            self.now(),
        );
        assert_eq!(written.unwrap(), skills::Outcome::Saved);
    }

    fn switch(&self, name: &str, on: bool) {
        let conn = self.t.ctx.sqlite.conn().unwrap();
        assert!(skills::switch(&conn, &self.owner(), name, on).unwrap());
    }
}

fn change(actor: Actor) -> Change {
    Change {
        actor,
        summary: "s".into(),
        conversation_id: None,
    }
}

const NIFTY: &str = "- 2026-12-01 \u{b7} Likes NIFTY";
const BANK: &str = "- 2026-12-02 \u{b7} Likes BANKNIFTY";
const SILVER: &str = "- 2026-12-03 \u{b7} Likes SILVER";

/// The web's `test_a_chat_keeps_the_context_its_first_turn_read`,
/// `test_each_turn_starts_the_quiet_hour_again` and
/// `test_after_an_hour_without_a_turn_it_reads_again`.
#[tokio::test]
async fn what_the_bot_saves_reaches_its_open_chat_after_a_quiet_hour() {
    let desk = Desk::new();
    desk.notes(Actor::Bot, &[NIFTY]);
    desk.skill(Actor::Bot, "plan", Some("A morning plan"));
    let first = desk.told(1, 0);
    assert!(first.contains(NIFTY) && first.contains("- plan: A morning plan"));
    desk.notes(Actor::Bot, &[NIFTY, BANK]);
    desk.skill(Actor::Bot, "report", Some("An evening report"));
    for minutes in [1, 60, 119] {
        assert_eq!(desk.told(1, minutes), first, "{minutes}");
    }
    let other = desk.told(2, 119);
    assert!(
        other.contains(BANK) && other.contains("- report:"),
        "{other}"
    );
    assert_eq!(desk.told(1, 180), other, "after an hour without a question");
}

/// A note that is deleted, replaced, forgotten or undone is gone from the
/// next answer of every chat, whoever did it.
#[tokio::test]
async fn a_note_that_is_taken_away_is_never_told_again() {
    for actor in [Actor::Bot, Actor::Person, Actor::Undo] {
        let desk = Desk::new();
        desk.notes(Actor::Bot, &[NIFTY, BANK]);
        assert!(desk.told(1, 0).contains(NIFTY) && desk.told(2, 0).contains(NIFTY));
        desk.notes(actor, &[BANK]);
        for chat in [1, 2] {
            let told = desk.told(chat, 1);
            assert!(!told.contains(NIFTY) && told.contains(BANK), "{actor:?}");
        }
        desk.notes(actor, &[SILVER]);
        let told = desk.told(1, 2);
        assert!(!told.contains(BANK) && told.contains(SILVER), "{actor:?}");
        desk.notes(actor, &[]);
        assert_eq!(desk.told(1, 3), "", "{actor:?}");
    }
}

/// One line more at the same time does not keep the one that went.
#[tokio::test]
async fn a_note_that_went_while_another_came_is_gone_too() {
    let desk = Desk::new();
    desk.notes(Actor::Bot, &[NIFTY, BANK]);
    desk.told(1, 0);
    desk.notes(Actor::Bot, &[BANK, SILVER]);
    assert!(!desk.told(1, 1).contains(NIFTY));
}

/// The web's `test_the_trader_s_own_edit_reaches_the_open_chat_at_once`; the
/// bot's own later save does not hide it.
#[tokio::test]
async fn what_the_trader_adds_is_told_at_once() {
    for actor in [Actor::Person, Actor::Undo] {
        let desk = Desk::new();
        desk.notes(Actor::Bot, &[NIFTY]);
        desk.told(1, 0);
        desk.notes(actor, &[NIFTY, BANK]);
        desk.notes(Actor::Bot, &[NIFTY, BANK, SILVER]);
        assert!(desk.told(1, 1).contains(BANK), "{actor:?}");
    }
}

/// With its list of changes cleared nobody can say who wrote a line, so what
/// stands now is told.
#[tokio::test]
async fn a_change_nobody_can_answer_for_is_told_at_once() {
    let desk = Desk::new();
    desk.notes(Actor::Bot, &[NIFTY]);
    desk.told(1, 0);
    desk.notes(Actor::Bot, &[NIFTY, BANK]);
    let conn = desk.t.ctx.sqlite.conn().unwrap();
    notes::clear_changes(&conn, &desk.owner()).unwrap();
    assert!(desk.told(1, 1).contains(BANK));
}

/// The web's `test_a_new_day_reads_again_so_notes_kept_until_yesterday_drop_out`.
#[tokio::test]
async fn a_note_kept_until_a_day_goes_with_that_day() {
    let desk = Desk::new();
    let trip = "- 2026-12-01 \u{b7} Short trip \u{b7} until 2026-12-07";
    desk.notes(Actor::Bot, &[NIFTY, trip]);
    assert!(desk.told(1, 0).contains("Short trip"));
    desk.t.clock.advance(chrono::Duration::days(1));
    let told = desk.told(1, 1);
    assert!(
        !told.contains("Short trip") && told.contains(NIFTY),
        "{told}"
    );
}

/// A learned skill that is switched off, deleted or rewritten is not told
/// again as it was, and one the trader switches on is told at once.
#[tokio::test]
async fn a_skill_is_told_as_the_trader_has_it_now() {
    let desk = Desk::new();
    for name in ["plan", "report", "review"] {
        desk.skill(Actor::Bot, name, Some("First words"));
    }
    desk.switch("review", false);
    let first = desk.told(1, 0);
    assert!(first.contains("- plan: First words") && !first.contains("- review:"));
    desk.switch("plan", false);
    assert!(!desk.told(1, 1).contains("- plan:"));
    desk.skill(Actor::Bot, "report", Some("Other words"));
    let told = desk.told(1, 2);
    assert!(told.contains("- report: Other words") && !told.contains("First words"));
    desk.switch("review", true);
    assert!(desk.told(1, 3).contains("- review: First words"));
    desk.skill(Actor::Bot, "review", None);
    assert!(!desk.told(1, 4).contains("- review:"));
}

/// A bot whose memory is taken away is told none of it from its next answer.
#[tokio::test]
async fn a_bot_that_loses_its_memory_is_told_nothing_of_it() {
    let desk = Desk::new();
    desk.notes(Actor::Bot, &[NIFTY]);
    assert!(desk.told(1, 0).contains(NIFTY));
    let without = BotScope {
        toolkits: Some(["market".to_string()].into()),
        ..BotScope::default()
    };
    assert_eq!(desk.told_as(1, "2026-12-07", 1, &without), "");
}

/// The web's `test_each_chat_and_each_bot_hold_their_own`. A chat that is
/// given the number of a deleted one is another chat.
#[tokio::test]
async fn each_chat_holds_its_own() {
    let desk = Desk::new();
    desk.notes(Actor::Bot, &[NIFTY]);
    desk.told(1, 0);
    desk.notes(Actor::Bot, &[NIFTY, BANK]);
    assert!(!desk.told(1, 1).contains(BANK));
    let all = BotScope::default();
    assert!(desk.told_as(2, "2026-12-07", 1, &all).contains(BANK));
    assert!(desk.told_as(1, "2026-12-08", 1, &all).contains(BANK));
}

/// A sign-out forgets what the chats were told, and lines read across it
/// answer their own question and are not kept (the web's
/// `test_a_release_from_another_thread_mid_read_is_not_lost`).
#[tokio::test]
async fn lines_read_across_a_clear_are_not_kept() {
    let desk = Desk::new();
    desk.notes(Actor::Bot, &[NIFTY]);
    desk.told(1, 0);
    desk.notes(Actor::Bot, &[NIFTY, BANK]);
    crate::services::auth_service::AuthService::clear_caches(&desk.t.ctx);
    assert!(desk.told(1, 1).contains(BANK), "read again after the clear");

    let chats = Chats::default();
    let key = || (USER.to_string(), None, 1, "2026-12-07".to_string());
    let held = || (Told::default(), Told::default());
    let (_, read_at) = chats.0.get_with_generation(&key(), desk.start);
    chats.clear();
    assert!(!chats.0.fill(key(), held(), read_at, desk.start));
    assert_eq!(chats.0.get(&key(), desk.start), None);
}

/// It holds no more chats than it says.
#[tokio::test]
async fn the_chats_held_are_bounded() {
    let desk = Desk::new();
    desk.notes(Actor::Bot, &[NIFTY]);
    for chat in 0..(MAX_CHATS as i64 + 20) {
        desk.told(chat, 0);
    }
    assert_eq!(desk.t.ctx.agent.told_of_bots().0.len(), MAX_CHATS);
}
