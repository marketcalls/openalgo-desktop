//! Automations that watch a page, without a model (the cases of the web's
//! `test/test_agent_routine_kinds.py`, `TestPageWatch`): what is kept and
//! compared, which runs ask the bot, and what was turned off while the page
//! was read.

use super::*;
use crate::agent::bots::store::Owner;
use crate::agent::routines::checks::{asked, Asked};
use crate::agent::routines::limits;
use crate::agent::routines::schedule::from_ist;
use crate::agent::routines::store::runs::{Run, Source, Status};
use crate::agent::routines::{changes, service, store, switches};
use crate::agent::unattended::TurnStart;
use crate::agent::websearch::providers::Failure;
use crate::agent::websearch::settings;
use crate::brokers::BrokerRegistry;
use crate::db::sqlite::DbConn;
use crate::security::Unlocked;
use crate::state::testing::{build, TestCtx};
use chrono::{Duration, NaiveDate};
use serde_json::json;

const USER: &str = "trader";
const PAGE: &str = "https://example.com/notices";

/// A moment of Friday 9 October 2026 in India.
fn at(hour: u32, minute: u32) -> DateTime<Utc> {
    let day = NaiveDate::from_ymd_opt(2026, 10, 9).unwrap();
    from_ist(day.and_hms_opt(hour, minute, 0).unwrap())
}

fn read(text: &str) -> Read {
    by("exa", text)
}

fn by(provider: &'static str, text: &str) -> Read {
    Read {
        provider,
        text: text.into(),
    }
}

fn kept(text: &str) -> Kept {
    Kept::of(&read(text), PAGE, at(9, 0))
}

fn changed(before: &str, after: &str) -> String {
    match compare(Some(&kept(before)), &kept(after)) {
        Found::Changed(lines) => lines,
        other => panic!("{:?}", other),
    }
}

// ------------------------------------------------- what is kept and compared

#[test]
fn a_page_is_compared_by_its_words() {
    let first = kept("  Notices \n\n\n Board\tmeeting   on 12 Oct \n");
    assert_eq!(first.text, "Notices\nBoard meeting on 12 Oct");
    assert_eq!(compare(None, &first), Found::First);
    let again = kept("Notices\nBoard meeting on 12 Oct\n\n");
    assert_eq!(compare(Some(&first), &again), Found::Same);
    // Another provider words the same page in another way.
    let other = Kept::of(&by("firecrawl", "# Notices"), PAGE, at(9, 0));
    assert_eq!(compare(Some(&first), &other), Found::OtherReader);
}

#[test]
fn what_changed_is_told_with_the_lines_beside_it() {
    let before = "Notices\nA\nB\nC\nD\nE\nF\nOld line\nEnd";
    let after = "Notices\nA2\nB\nC\nD\nE\nF\nNew line\nAnother\nEnd";
    assert_eq!(
        changed(before, after),
        " Notices\n-A\n+A2\n B\n...\n F\n-Old line\n+New line\n+Another\n End"
    );
    assert_eq!(changed("A\nB", "A"), " A\n-B");
    assert_eq!(changed("A", "New\nA"), "+New\n A");
    assert_eq!(changed("A\nB\nC", "C\nA\nB"), "+C\n A\n B\n-C");
}

#[test]
fn a_long_page_is_cut_and_says_so() {
    let long = kept(&"word ".repeat(10_000));
    assert_eq!(long.text.chars().count(), 20_000);
    let new: Vec<String> = (0..2000).map(|n| format!("line {}", n)).collect();
    let old: Vec<String> = (0..2000).map(|n| format!("was {}", n)).collect();
    let told = changed(&old.join("\n"), &new.join("\n"));
    assert!(told.ends_with("\n(more changed than is shown)"));
    assert!(told.chars().count() < 4050, "{}", told.chars().count());
}

/// SECURITY: a page may repeat what was masked in its address, in the address
/// or alone. It goes before the text is cut, so no piece of it stays.
#[test]
fn what_was_masked_in_the_address_is_not_kept_of_the_page() {
    let of = |url: &str, text: &str| Kept::of(&read(text), url, at(9, 0)).text;
    let url = "https://example.com/feed?k=AB%2Fcd12&t=AB%2Fcd1234&n=x1&symbol=INFY";
    assert_eq!(
        of(url, "INFY x1: AB/cd12, AB%2Fcd1234 and AB/cd1234"),
        "INFY x1: [redacted], [redacted] and [redacted]"
    );
    let bare = "https://example.com/feed?ABCD1234";
    for url in [
        bare.to_string(),
        format!("{}=", bare),
        format!("{}==", bare),
    ] {
        let kept = of(&url, "Your key is ABCD1234.");
        assert_eq!(kept, "Your key is [redacted].");
    }
    let long = format!("{}ABCD1234", "word ".repeat(3999));
    let kept = of(bare, &long);
    assert!(kept.ends_with("word [reda"), "{}", &kept[kept.len() - 20..]);
}

#[test]
fn a_key_on_a_page_is_not_kept() {
    let key = format!("sk-{}", "AbCdEf0123456789".repeat(3));
    let page = kept(&format!("Use {} here", key));
    assert!(!page.text.contains(&key), "{}", page.text);
    assert!(page.text.starts_with("Use ") && page.text.ends_with(" here"));
}

// --------------------------------------------------------------- the address

fn refused(url: &str, typed: Option<&str>) -> String {
    Check::checked(&json!({"type": "url", "url": url}), typed).unwrap_err()
}

fn address(url: &str, typed: Option<&str>) -> String {
    match Check::checked(&json!({"type": "url", "url": url}), typed).unwrap() {
        Check::Url { url } => url,
        Check::Code => panic!("a page became code"),
    }
}

#[test]
fn a_private_or_odd_address_is_refused() {
    for url in [
        "http://127.0.0.1:5000/agent/api/inbox",
        "http://192.168.1.10/",
        "http://localhost/",
        "http://[::1]/",
        "http://2130706433/",
        "http://router.local/",
        "https://example.com:8080/",
        "https://user:pw@example.com/",
        "ftp://example.com/a",
        "file:///etc/passwd",
        "https://exa mple.com/",
    ] {
        let why = refused(url, None);
        assert!(
            why.starts_with("That page cannot be watched."),
            "{}: {}",
            url,
            why
        );
        assert!(!why.contains("operator"), "{}", why);
    }
    assert_eq!(refused("  ", None), NO_ADDRESS);
}

#[test]
fn an_address_keeps_its_scheme_and_loses_its_fragment() {
    assert_eq!(
        address("http://example.com/a", None),
        "http://example.com/a"
    );
    assert_eq!(
        address(" example.com/a#top ", None),
        "https://example.com/a"
    );
}

/// SECURITY: an address the model made up could carry something out in it.
#[test]
fn a_bot_watches_only_an_address_the_trader_typed() {
    let typed = Some("watch https://example.com/notices for me");
    assert_eq!(address(PAGE, typed), PAGE);
    assert_eq!(
        refused("https://example.com/notices?d=42", typed),
        NOT_TYPED
    );
    assert_eq!(refused("https://evil.example/", typed), NOT_TYPED);
    assert_eq!(refused(PAGE, Some("")), NOT_TYPED);
    // A key in it was taken out of what the bot reads.
    let cut = "https://example.com/feed?key=[redacted]";
    assert_eq!(refused(cut, Some(&format!("watch {}", cut))), HAS_KEY);
}

#[test]
fn an_address_is_told_without_its_keys() {
    let as_told = |url: &str| address::told(url).address;
    let site = "https://example.com/feed";
    for (query, told) in [
        ("apikey=ABCD1234", "apikey=[redacted]"),
        ("symbol=INFY&sig=x1", "symbol=INFY&sig=[redacted]"),
        ("X-Api-Key=ab&day=3", "X-Api-Key=[redacted]&day=3"),
        (
            "accessKey=ab&key2=cd",
            "accessKey=[redacted]&key2=[redacted]",
        ),
        ("api%5Fkey=ab", "api%5Fkey=[redacted]"),
        (
            "access_token=ab&token=12",
            "access_token=[redacted]&token=[redacted]",
        ),
        ("X-Amz-Signature=ab", "X-Amz-Signature=[redacted]"),
        (
            "PHPSESSID=ab&session_id=cd",
            "PHPSESSID=[redacted]&session_id=[redacted]",
        ),
        ("auth=ab&code=cd", "auth=[redacted]&code=[redacted]"),
        (
            "pin=1234&hash=ab&ticket=ab&cred=ab",
            "pin=[redacted]&hash=[redacted]&ticket=[redacted]&cred=[redacted]",
        ),
        // No name says that this is one.
        ("k=ABCD1234", "k=[redacted]"),
        ("ABCD1234", "[redacted]"),
        ("ABCD1234=&page=2", "[redacted]&page=2"),
        ("ABCD1234==", "[redacted]"),
        ("a=1;apikey=ab", "a=[redacted]"),
        ("q=board+meeting", "q=[redacted]"),
        (
            "a=abcdefghijkl&b=abcdefghijklm",
            "a=abcdefghijkl&b=[redacted]",
        ),
        // What says which page it is stays.
        (
            "scrip_code=500325&author=Rao&keyword=bonus&page=2",
            "scrip_code=500325&author=Rao&keyword=bonus&page=2",
        ),
        (
            "symbol=INFY&page=2&from=2026-12-31&at=09:15",
            "symbol=INFY&page=2&from=2026-12-31&at=09:15",
        ),
    ] {
        let url = format!("{}?{}", site, query);
        assert_eq!(as_told(&url), format!("{}?{}", site, told));
    }
    assert_eq!(as_told(PAGE), PAGE);
    assert_eq!(
        as_told("https://me:ab@example.com/a@b?c=d#token=ab"),
        "https://example.com/a@b?c=d"
    );
    // One that looks like a key goes wherever it stands.
    let key = format!("sk-{}", "AbCdEf0123456789".repeat(3));
    assert_eq!(
        as_told(&format!("https://example.com/{}/feed?q={}", key, key)),
        "https://example.com/[redacted]/feed?q=[redacted]"
    );
}

// ------------------------------------------------------------------ its runs

struct Bench {
    t: TestCtx,
    id: i64,
}

fn owner() -> Owner {
    Owner {
        user: USER.into(),
        bot: None,
    }
}

fn watch(more: Value) -> Value {
    let mut values = json!({
        "name": "Notices", "task": "Tell me if it matters.", "kind": "check",
        "check": {"type": "url", "url": PAGE},
        "schedule": {"kind": "interval", "at": "09:15", "until": "15:30", "every_minutes": 5},
    });
    for (field, value) in more.as_object().unwrap() {
        values[field] = value.clone();
    }
    values
}

/// A page watch every five minutes from 09:15, its trader signed in.
fn bench(more: Value) -> Bench {
    let t = build(BrokerRegistry::new(), at(9, 0));
    t.ctx.security.install(&Unlocked::random().unwrap());
    let s = t.ctx.sessions.create(at(9, 0));
    t.ctx.sessions.update(&s.id, |x| x.user = Some(USER.into()));
    let id = {
        let conn = t.ctx.sqlite.conn().unwrap();
        let made = service::make(&conn, &owner(), &asked(watch(more)), at(9, 0));
        made.unwrap().unwrap().id
    };
    Bench { t, id }
}

impl Bench {
    fn conn(&self) -> DbConn {
        self.t.ctx.sqlite.conn().unwrap()
    }

    fn claims(&self, source: Source, due: DateTime<Utc>) -> Option<Look> {
        let conn = self.conn();
        let claimed = running::claim(&conn, USER, self.id, source, due, due).unwrap();
        claimed.map(|claim| match claim {
            running::Claim::Reads(look) => look,
            running::Claim::Asks(_) => panic!("it asked the bot before it read the page"),
            running::Claim::Runs(_) => panic!("it runs code"),
        })
    }

    /// The page is read for the time `due`; the run that asks the bot, when
    /// it does.
    fn reads(
        &self,
        due: DateTime<Utc>,
        page: std::result::Result<Read, Unread>,
    ) -> Option<Claimed> {
        let look = self.claims(Source::Schedule, due).expect("it is claimed");
        self.comes_to(&look, page, due)
    }

    fn comes_to(
        &self,
        look: &Look,
        page: std::result::Result<Read, Unread>,
        now: DateTime<Utc>,
    ) -> Option<Claimed> {
        match look.settle(&self.t.ctx, page, now).unwrap() {
            Next::Asks(claimed) => Some(*claimed),
            Next::Over(_) | Next::Told { .. } => None,
        }
    }

    /// The bot's answer to a change begins, or does not.
    fn asked(&self, run: &Claimed, answer: TurnStart, now: DateTime<Utc>) {
        running::settle(&self.conn(), run, &answer, now).unwrap();
    }

    fn change(&self, values: Value) {
        let conn = self.conn();
        let stored = store::get(&conn, self.id, USER).unwrap().unwrap();
        let changed = service::change(&conn, stored, &asked(values), true, at(9, 30));
        changed.unwrap().unwrap();
    }

    fn history(&self) -> Vec<Run> {
        let mut all = runs::newest(&self.conn(), self.id, 50).unwrap();
        all.reverse();
        all
    }

    fn page(&self) -> Option<String> {
        let kept = rows::kept(&self.conn(), self.id).unwrap();
        kept.map(|kept| kept.text)
    }

    fn used(&self) -> i64 {
        limits::used_today(&self.conn(), self.id, at(9, 30)).unwrap()
    }
}

fn began() -> TurnStart {
    TurnStart::Started {
        run_id: "run-1".into(),
    }
}

/// Web `test_it_wakes_the_bot_only_when_the_page_changes_with_what_changed`.
#[tokio::test]
async fn the_bot_is_asked_only_when_the_page_changed() {
    let b = bench(json!({}));
    assert!(b.reads(at(9, 15), Ok(read("Notices\nOld line"))).is_none());
    assert!(b
        .reads(at(9, 20), Ok(read("Notices\n  Old   line")))
        .is_none());
    assert!(b.reads(at(9, 25), Ok(read("Notices\nOld line"))).is_none());
    assert_eq!(b.used(), 0, "no AI run was used");
    let history = b.history();
    let told: Vec<_> = history
        .iter()
        .map(|run| (run.status.as_str(), run.outcome.as_deref(), run.times))
        .collect();
    assert_eq!(
        told,
        [("ran", Some(FIRST_READ), 1), ("ran", Some(SAME), 2)],
        "the quiet ones are one row"
    );
    assert!(history.iter().all(|run| !run.ai && run.chat.is_none()));

    let run = b.reads(at(9, 30), Ok(read("Notices\nNew line"))).unwrap();
    let block = "<outside_event source=\"check\" trust=\"outside\" routine=\"Notices\">";
    let (task, rest) = run.message.split_once(block).expect("it is marked");
    assert!(task.contains("Task: Tell me if it matters."), "{}", task);
    let said = format!(
        "The page {} changed since it was read at 09:25 IST on Fri 9 Oct.",
        PAGE
    );
    assert!(rest.contains(&said), "{}", rest);
    assert!(rest.contains("-Old line\n+New line"), "{}", rest);
    assert!(run.carries_outside, "its chat has read text from outside");
    assert!(!run.trading, "it was not allowed to offer orders");
    assert_eq!(b.used(), 1, "the run that asks the bot counts");
    b.asked(&run, began(), at(9, 30));
    assert_eq!(b.page().as_deref(), Some("Notices\nNew line"));
    assert_eq!(b.history().last().unwrap().status, "started");
}

/// Web `test_a_page_that_cannot_be_read_fails_and_is_no_change`.
#[tokio::test]
async fn a_page_that_cannot_be_read_fails_and_is_no_change() {
    let b = bench(json!({}));
    b.reads(at(9, 15), Ok(read("Old line")));
    assert!(b
        .reads(at(9, 20), Err(Unread::By("exa", Failure::NoAnswer)))
        .is_none());
    let failed = b.history().pop().unwrap();
    assert_eq!(failed.status, "failed");
    let why = failed.outcome.unwrap();
    assert_eq!(why, "The page could not be read: No answer came from Exa.");
    let told: String = b
        .conn()
        .query_row("SELECT text FROM ag_inbox WHERE state = 'open'", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert!(told.contains(&why), "{}", told);
    assert_eq!(b.page().as_deref(), Some("Old line"), "what it said stays");
    // The next good read settles that, and finds what changed meanwhile.
    assert!(b.reads(at(9, 25), Ok(read("New line"))).is_some());
}

/// SECURITY: a short key has no look of one. It goes by the name it stands
/// under, whatever the run comes to, and the page names itself with it too.
#[tokio::test]
async fn a_key_in_the_address_reaches_no_bot_and_no_reason() {
    for (url, told, key) in [
        (
            "https://example.com/feed?apikey=ABCD1234",
            "https://example.com/feed?apikey=[redacted]",
            "ABCD1234",
        ),
        (
            "https://example.com/feed?symbol=INFY&sig=wxyz",
            "https://example.com/feed?symbol=INFY&sig=[redacted]",
            "wxyz",
        ),
    ] {
        let b = bench(json!({"check": {"type": "url", "url": url}}));
        b.reads(at(9, 15), Ok(read("Old line")));
        let page = format!("New line {}\nThis page: {}", key, url);
        let run = b.reads(at(9, 20), Ok(read(&page))).unwrap();
        assert!(
            run.message.contains(&format!("The page {} changed", told))
                && run
                    .message
                    .contains(&format!("+New line [redacted]\n+This page: {}", told)),
            "{}",
            run.message
        );
        assert!(!run.message.contains(key), "{}", run.message);
        b.asked(&run, TurnStart::Busy, at(9, 20));

        let failed = Err(Unread::By("tinyfish", Failure::NotReadable));
        assert!(b.reads(at(9, 25), failed).is_none());
        let said = b.history().pop().unwrap().outcome.unwrap();
        assert_eq!(
            said,
            "The page could not be read: TinyFish found nothing there that it can read."
        );
    }
}

/// A change that could not be told is found again at the next time, and one
/// that was told is told once.
#[tokio::test]
async fn a_change_is_kept_once_its_answer_began() {
    let b = bench(json!({}));
    b.reads(at(9, 15), Ok(read("Old line")));
    for (minute, answer) in [
        (20, TurnStart::Refused("No model is set up.".into())),
        (25, TurnStart::Busy),
        (30, began()),
    ] {
        let run = b.reads(at(9, minute), Ok(read("New line")));
        let run = run.expect("the change is there");
        b.asked(&run, answer, at(9, minute));
        b.conn()
            .execute("UPDATE ag_routine_run SET finished_at = created_at", [])
            .unwrap();
    }
    assert!(b.reads(at(9, 35), Ok(read("New line"))).is_none());
}

#[tokio::test]
async fn another_provider_or_address_begins_again() {
    let b = bench(json!({}));
    b.reads(at(9, 15), Ok(by("exa", "Notices")));
    assert!(b
        .reads(at(9, 20), Ok(by("tinyfish", "# Notices")))
        .is_none());
    assert_eq!(b.history().pop().unwrap().outcome.unwrap(), OTHER_READER);
    assert!(b.reads(at(9, 25), Ok(by("tinyfish", "# News"))).is_some());
    b.conn().execute("DELETE FROM ag_routine_run", []).unwrap();
    // Web `test_changing_the_address_forgets_the_page`.
    b.change(json!({"name": "The notices"}));
    assert!(b.page().is_some());
    b.change(json!({"check": {"type": "url", "url": "https://example.com/other"}}));
    assert_eq!(b.page(), None);
    // Undo brings the address back, and not what its page said.
    let conn = b.conn();
    let stored = store::get(&conn, b.id, USER).unwrap().unwrap();
    assert_eq!(stored.undo.as_ref().unwrap().changed, ["check_spec"]);
    let back = changes::undo(&conn, stored, at(9, 31)).unwrap().unwrap();
    assert_eq!(back.fields.check, Some(Check::Url { url: PAGE.into() }));
    assert_eq!(b.page(), None);
}

/// SECURITY: reading a page takes a while. What was turned off or changed
/// meanwhile asks nobody, and leaves no row that counts.
#[tokio::test]
async fn what_was_turned_off_while_the_page_was_read_asks_nobody() {
    type Meanwhile = fn(&Bench);
    let ways: [(&str, Meanwhile); 6] = [
        ("paused", |b| b.change(json!({"enabled": false}))),
        ("another page", |b| {
            b.change(json!({"check": {"type": "url", "url": "https://example.com/other"}}))
        }),
        ("Pause all", |b| {
            switches::set_all_paused(&b.conn(), true, at(9, 21)).unwrap()
        }),
        ("the bot's switch", |b| {
            let told = switches::set_bot(&b.conn(), &owner(), false, at(9, 21));
            assert!(told.unwrap());
        }),
        ("a full day", |b| {
            let sql = "UPDATE ag_routine SET ai_runs_per_day = 0";
            b.conn().execute(sql, []).unwrap();
        }),
        ("signed out", |b| {
            b.t.ctx.sessions.clear();
        }),
    ];
    for (what, turn_off) in ways {
        let b = bench(json!({}));
        b.reads(at(9, 15), Ok(read("Old line")));
        let look = b.claims(Source::Schedule, at(9, 20)).unwrap();
        turn_off(&b);
        let asks = b.comes_to(&look, Ok(read("New line")), at(9, 21));
        assert!(asks.is_none(), "{}", what);
        assert_eq!(b.history().len(), 1, "{}: its row is given back", what);
    }
    // And deleted: nothing is left to write to.
    let b = bench(json!({}));
    let look = b.claims(Source::Schedule, at(9, 15)).unwrap();
    store::delete(&b.conn(), b.id, USER).unwrap();
    assert!(b.comes_to(&look, Ok(read("A")), at(9, 16)).is_none());
}

/// A run that was closed while its page was read writes nothing more.
#[tokio::test]
async fn a_run_that_was_closed_meanwhile_stays_closed() {
    let b = bench(json!({}));
    let look = b.claims(Source::Schedule, at(9, 15)).unwrap();
    let closed = runs::failed(&b.conn(), look.of.run, "It was closed.", at(9, 21));
    assert!(closed.unwrap());
    assert!(b.comes_to(&look, Ok(read("A")), at(9, 22)).is_none());
    assert_eq!(b.history()[0].status, "failed");
    assert_eq!(b.page(), None);
}

/// Web `test_a_check_past_its_daily_limit_does_not_run`, and only the runs
/// that asked the bot bring it there.
#[tokio::test]
async fn only_what_asks_the_bot_counts_for_its_day() {
    let b = bench(json!({"ai_runs_per_day": 1}));
    b.reads(at(9, 15), Ok(read("One")));
    let run = b.reads(at(9, 20), Ok(read("Two"))).unwrap();
    b.asked(&run, began(), at(9, 20));
    let sql = "UPDATE ag_routine_run SET finished_at = created_at";
    b.conn().execute(sql, []).unwrap();
    assert!(
        b.claims(Source::Schedule, at(9, 25)).is_none(),
        "its day is full"
    );
    // The trader's own run is not held back.
    let look = b.claims(Source::Manual, at(9, 26)).unwrap();
    assert!(b.comes_to(&look, Ok(read("Three")), at(9, 26)).is_some());
}

/// A page watch that stops after so many runs counts every read, as the web
/// does; a run now counts for nothing.
#[tokio::test]
async fn each_read_uses_up_a_run_of_its_schedule() {
    let schedule = json!({"kind": "interval", "at": "09:15", "until": "15:30",
                          "every_minutes": 5, "repeat": 2});
    let b = bench(json!({"schedule": schedule}));
    let left = || store::get(&b.conn(), b.id, USER).unwrap().unwrap();
    b.reads(at(9, 15), Ok(read("One")));
    let look = b.claims(Source::Manual, at(9, 16)).unwrap();
    b.comes_to(&look, Ok(read("One")), at(9, 16));
    assert_eq!(left().runs_left, Some(1));
    b.reads(at(9, 20), Ok(read("One")));
    assert_eq!((left().runs_left, left().fields.enabled), (Some(0), false));
}

/// Web `test_the_turn_a_page_wakes_never_trades_on_its_own`: one that may
/// offer orders has the tools for it, and the guard holds each.
#[tokio::test]
async fn it_offers_orders_only_where_the_trader_said_so() {
    let b = bench(json!({"options": {"trading_enabled": true}}));
    b.reads(at(9, 15), Ok(read("One")));
    assert!(b.reads(at(9, 20), Ok(read("Two"))).unwrap().trading);
    let alone = json!({"options": {"trading_enabled": true, "may_trade": true}});
    let refused = service::make(&b.conn(), &owner(), &asked(watch(alone)), at(9, 0));
    assert!(refused.unwrap().unwrap_err().contains("on its own"));
}

// ------------------------------------------------------------- what is asked

#[tokio::test]
async fn a_page_is_watched_on_a_schedule_and_has_no_code() {
    let b = bench(json!({}));
    let made = |values: Value| service::make(&b.conn(), &owner(), &asked(values), at(9, 0));
    let refused = |values: Value| made(values).unwrap().unwrap_err();
    let on_event = json!({"name": "A", "task": "B", "kind": "check", "trigger": "event",
                          "event": {"on": "order_filled"},
                          "check": {"type": "url", "url": PAGE}});
    assert!(refused(on_event).contains("on a schedule"));
    assert!(refused(watch(json!({"check": {"type": "code"}}))).contains("needs its code"));
    let only = "Only an automation that checks first";
    assert!(refused(watch(json!({"kind": "code"}))).contains(only));
    assert!(refused(watch(json!({"code": "plot(close)"}))).contains("watches a page"));
    assert_eq!(refused(watch(json!({"check": null}))), NO_ADDRESS);
    assert!(refused(watch(json!({"kind": "ai"}))).contains(only));
    // What it is stays as it was made.
    let conn = b.conn();
    let stored = || store::get(&conn, b.id, USER).unwrap().unwrap();
    let change = |values: Value| {
        let changed = service::change(&conn, stored(), &asked(values), true, at(9, 1));
        changed.unwrap()
    };
    assert!(change(json!({"kind": "ai"}))
        .unwrap_err()
        .contains("when it is made"));
    assert!(
        change(json!({"check": {"type": "code"}, "code": "plot(close)"}))
            .unwrap_err()
            .contains("when it is made")
    );
    assert!(change(json!({"kind": "check", "name": "Same"})).is_ok());
}

/// This computer reads a page where no provider has a key. With that switched
/// off nothing does, which is said when one is made.
#[tokio::test]
async fn it_needs_something_that_reads_pages() {
    let b = bench(json!({}));
    let values = watch(json!({})).as_object().cloned().unwrap();
    let on_page = || Asked::on_page(&b.t.ctx, values.clone(), &Default::default());
    assert!(on_page().unwrap().is_ok());
    settings::update(
        &b.t.ctx,
        json!({"fetch_direct": false}).as_object().unwrap(),
    )
    .unwrap();
    let why = on_page().unwrap().unwrap_err();
    assert!(why.contains("Exa, Firecrawl or TinyFish key"), "{}", why);
}

#[tokio::test]
async fn its_times_ahead_are_not_held_to_its_ai_runs() {
    let b = bench(json!({"ai_runs_per_day": 1}));
    let routine = store::get(&b.conn(), b.id, USER).unwrap().unwrap();
    let ahead = crate::agent::routines::ahead::next_runs;
    let next = ahead(&routine, 1, 3, at(10, 1), &|_| true);
    assert_eq!(next, [at(10, 5), at(10, 10), at(10, 15)]);
    assert_eq!(next[1] - next[0], Duration::minutes(5));
}
