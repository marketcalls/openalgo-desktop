//! What this device sent lately, so that a copy of it coming back is not read
//! as the owner's (the web's `SentTexts`).
//!
//! A message the device sends to its own account lands in the same chat, from
//! the same account, as one the owner types there. Only digests are kept, for
//! ten minutes, and a copy is recognised once.

use chrono::{DateTime, Duration, Utc};
use parking_lot::Mutex;
use sha2::{Digest, Sha256};
use std::collections::VecDeque;

const KEPT_MINUTES: i64 = 10;
const MOST: usize = 256;

#[derive(Default)]
pub(super) struct SentTexts(Mutex<VecDeque<([u8; 32], DateTime<Utc>)>>);

fn digest(text: &str) -> [u8; 32] {
    Sha256::digest(text.trim().as_bytes()).into()
}

impl SentTexts {
    pub(super) fn add(&self, text: &str, now: DateTime<Utc>) {
        if text.trim().is_empty() {
            return;
        }
        let mut sent = self.0.lock();
        while sent.len() >= MOST {
            sent.pop_front();
        }
        sent.push_back((digest(text), now));
    }

    /// Whether `text` is a copy of one sent lately; each matches once.
    pub(super) fn came_back(&self, text: &str, now: DateTime<Utc>) -> bool {
        let (looked_for, oldest) = (digest(text), now - Duration::minutes(KEPT_MINUTES));
        let mut sent = self.0.lock();
        sent.retain(|(_, at)| *at >= oldest);
        let found = sent.iter().position(|(one, _)| *one == looked_for);
        found.and_then(|i| sent.remove(i)).is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn at(seconds: i64) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2027, 1, 4, 5, 0, 0).unwrap() + Duration::seconds(seconds)
    }

    /// The web's `test_a_sent_text_is_recognised_once`.
    #[test]
    fn a_sent_text_is_recognised_once() {
        let sent = SentTexts::default();
        sent.add(" Done. \n", at(0));
        assert!(!sent.came_back("Something else", at(1)));
        assert!(sent.came_back("Done.", at(1)));
        assert!(!sent.came_back("Done.", at(1)));
    }

    /// The web's `test_a_text_sent_ten_minutes_ago_is_forgotten`.
    #[test]
    fn a_text_sent_ten_minutes_ago_is_forgotten() {
        let sent = SentTexts::default();
        sent.add("Done.", at(0));
        assert!(!sent.came_back("Done.", at(601)));
    }

    /// The web's `test_blank_texts_are_not_kept`.
    #[test]
    fn blank_texts_are_not_kept() {
        let sent = SentTexts::default();
        sent.add("  \n", at(0));
        assert!(!sent.came_back("", at(1)));
    }

    #[test]
    fn the_oldest_goes_when_there_are_too_many() {
        let sent = SentTexts::default();
        for n in 0..=MOST {
            sent.add(&n.to_string(), at(0));
        }
        assert!(!sent.came_back("0", at(1)));
        assert!(sent.came_back("1", at(1)));
        assert!(sent.came_back(&MOST.to_string(), at(1)));
    }
}
