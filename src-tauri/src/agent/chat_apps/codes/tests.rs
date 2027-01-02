//! The web's `TestCodes` (`test/test_agent_chat_apps.py`), and what the
//! desktop adds: a code ends with the session it was made in.

use super::*;
use chrono::TimeZone;
use std::collections::HashSet;

const TELEGRAM: ChannelName = ChannelName::Telegram;
const SESSION: Option<&str> = Some("s1");

fn at(minutes: i64) -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 4, 5, 0, 0).unwrap() + Duration::minutes(minutes)
}

fn make(codes: &Codes, now: DateTime<Utc>) -> String {
    codes.make("trader", "s1", TELEGRAM, now).text
}

fn take(
    codes: &Codes,
    account: &str,
    typed: &str,
    now: DateTime<Utc>,
) -> Result<String, &'static str> {
    codes.take(TELEGRAM, account, typed, SESSION, now)
}

#[test]
fn a_code_is_twelve_plain_symbols_in_groups_of_four() {
    let codes = Codes::default();
    let mut seen = HashSet::new();
    for _ in 0..200 {
        let text = make(&codes, at(0));
        let groups: Vec<&str> = text.split('-').collect();
        assert_eq!(
            groups.iter().map(|g| g.len()).collect::<Vec<_>>(),
            [4, 4, 4]
        );
        let symbols: Vec<u8> = groups.concat().into_bytes();
        assert!(symbols.iter().all(|s| ALPHABET.contains(s)), "{}", text);
        seen.insert(text);
    }
    assert!(ALPHABET.iter().all(|s| !b"01ILO".contains(s)));
    assert_eq!(seen.len(), 200);
}

/// Only its digest is kept: nothing that is held can be sent as the code.
#[test]
fn a_code_is_kept_as_a_digest_only() {
    let codes = Codes::default();
    let text = make(&codes, at(0)).replace('-', "");
    let state = codes.0.lock();
    let kept = &state.open[&TELEGRAM];
    assert_eq!(kept.digest, digest(&text));
    assert_ne!(kept.digest.as_slice(), text.as_bytes());
}

#[test]
fn a_code_pairs_the_account_that_sends_it_once() {
    let codes = Codes::default();
    let text = make(&codes, at(0));
    assert_eq!(take(&codes, "5550001", &text, at(1)), Ok("trader".into()));
    assert_eq!(take(&codes, "5550002", &text, at(1)), Err(WRONG));
}

#[test]
fn spaces_dashes_and_case_do_not_matter() {
    let codes = Codes::default();
    let text = make(&codes, at(0)).to_lowercase().replace('-', " ");
    assert!(take(&codes, "5550001", &format!("  {} ", text), at(1)).is_ok());
}

#[test]
fn an_expired_code_pairs_nobody() {
    let codes = Codes::default();
    let text = make(&codes, at(0));
    assert_eq!(take(&codes, "5550001", &text, at(10)), Err(WRONG));
    let text = make(&codes, at(0));
    let just = at(10) - Duration::seconds(1);
    assert!(take(&codes, "5550001", &text, just).is_ok());
}

#[test]
fn a_new_code_replaces_the_traders_earlier_one() {
    let codes = Codes::default();
    let first = make(&codes, at(0));
    let second = make(&codes, at(1));
    assert_eq!(take(&codes, "5550001", &first, at(2)), Err(WRONG));
    assert!(take(&codes, "5550001", &second, at(2)).is_ok());
}

#[test]
fn a_code_pairs_only_the_app_it_was_made_for() {
    let codes = Codes::default();
    let text = make(&codes, at(0));
    let slack = codes.take(ChannelName::Slack, "U1", &text, SESSION, at(1));
    assert_eq!(slack, Err(WRONG));
    assert!(take(&codes, "5550001", &text, at(1)).is_ok());
}

/// The code of a trader who signed out pairs nobody, though its ten minutes
/// are not over.
#[test]
fn a_code_ends_with_the_session_it_was_made_in() {
    let codes = Codes::default();
    let text = make(&codes, at(0));
    for session in [None, Some("s2")] {
        let taken = codes.take(TELEGRAM, "5550001", &text, session, at(1));
        assert_eq!(taken, Err(WRONG), "{:?}", session);
    }
}

/// Five wrong codes, and not even the right one is taken for five minutes.
#[test]
fn five_wrong_codes_pause_the_account_for_five_minutes() {
    let codes = Codes::default();
    for n in 0..4 {
        assert_eq!(take(&codes, "5550001", "WRONG", at(0)), Err(WRONG), "{}", n);
    }
    assert_eq!(take(&codes, "5550001", "WRONG", at(0)), Err(LOCKED));
    let text = make(&codes, at(0));
    assert_eq!(take(&codes, "5550001", &text, at(4)), Err(LOCKED));
    // Another account is not held up by it.
    assert!(take(&codes, "5550002", &text, at(4)).is_ok());
    let text = make(&codes, at(5));
    assert!(take(&codes, "5550001", &text, at(5)).is_ok());
}

#[test]
fn wrong_codes_spread_out_never_pause() {
    let codes = Codes::default();
    for n in 0..20 {
        let told = take(&codes, "5550001", "WRONG", at(n * 2));
        assert_eq!(told, Err(WRONG), "{}", n);
    }
}

/// A code sent where others can read it stops working, whichever app it was
/// made for.
#[test]
fn a_code_sent_in_public_is_burnt() {
    let codes = Codes::default();
    let text = make(&codes, at(0));
    assert!(codes.burn(&text.to_lowercase()));
    assert!(!codes.burn(&text));
    assert_eq!(take(&codes, "5550001", &text, at(1)), Err(WRONG));
}

#[test]
fn what_is_remembered_of_strangers_is_bounded() {
    let codes = Codes::default();
    for n in 0..(MAX_TRYING + 50) {
        let _ = take(&codes, &n.to_string(), "WRONG", at(0));
    }
    assert_eq!(codes.0.lock().wrong.len(), MAX_TRYING);
    // A right code is taken all the same, and old ones make room.
    let text = make(&codes, at(0));
    assert!(take(&codes, "5550001", &text, at(1)).is_ok());
    let _ = take(&codes, "5550002", "WRONG", at(30));
    assert_eq!(codes.0.lock().wrong.len(), 1);
}
