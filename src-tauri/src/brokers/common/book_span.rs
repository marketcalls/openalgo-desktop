//! How far back the books of a venue that never closes go (Delta Exchange,
//! CoinDCX). The pages show today in IST, as on the web. As proof about an
//! order a book goes back 24 hours: one that filled just before midnight is not
//! missing from it just after.

use crate::clock::IST_OFFSET_SECS;

const DAY_MS: i64 = 86_400_000;

/// The time that a book covers. Every time here is in epoch ms.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Span {
    /// Today in IST, for the pages.
    Today,
    /// The last 24 hours, as proof. A row whose time cannot be read may be the
    /// order that is looked for, so it counts.
    LastDay,
}

impl Span {
    pub fn start_ms(self, now_ms: i64) -> i64 {
        match self {
            Span::Today => {
                let offset = IST_OFFSET_SECS * 1000;
                (now_ms + offset).div_euclid(DAY_MS) * DAY_MS - offset
            }
            Span::LastDay => now_ms - DAY_MS,
        }
    }

    /// Whether a row with these times, `None` where one cannot be read, is in
    /// the book.
    pub fn has(self, now_ms: i64, times: &[Option<i64>]) -> bool {
        match latest(times) {
            Some(at) => at >= self.start_ms(now_ms),
            None => self == Span::LastDay,
        }
    }

    /// Whether such a row is from before it. A page that lists the newest
    /// first, and has one, shows all that is in the book.
    pub fn begins_after(self, now_ms: i64, times: &[Option<i64>]) -> bool {
        latest(times).is_some_and(|at| at < self.start_ms(now_ms))
    }
}

fn latest(times: &[Option<i64>]) -> Option<i64> {
    times.iter().copied().flatten().max()
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{DateTime, Utc};

    fn ms(at: &str) -> i64 {
        at.parse::<DateTime<Utc>>().unwrap().timestamp_millis()
    }

    #[test]
    fn today_begins_at_midnight_in_ist_and_the_last_day_24_hours_ago() {
        // 09:30 IST on the 18th, and five minutes past midnight.
        let morning = ms("2026-12-18T04:00:00Z");
        let midnight = ms("2026-12-17T18:30:00Z");
        assert_eq!(Span::Today.start_ms(morning), midnight);
        assert_eq!(Span::LastDay.start_ms(morning), ms("2026-12-17T04:00:00Z"));
        let just_after = midnight + 300_000;
        assert_eq!(Span::Today.start_ms(just_after), midnight);
        let filled = [Some(midnight - 10_000)];
        assert!(!Span::Today.has(just_after, &filled));
        assert!(Span::LastDay.has(just_after, &filled));
    }

    /// A row is as new as its latest time. One without any is in the book only
    /// as proof, and does not say that the page reaches further back.
    #[test]
    fn a_row_counts_by_its_latest_time() {
        let now = ms("2026-12-18T04:00:00Z");
        let (old, new) = (Some(now - 3 * DAY_MS), Some(now));
        for span in [Span::Today, Span::LastDay] {
            for (times, inside) in [
                ([old, new], true),
                ([old, None], false),
                ([old, old], false),
            ] {
                assert_eq!(span.has(now, &times), inside, "{span:?} {times:?}");
                assert_eq!(span.begins_after(now, &times), !inside, "{span:?}");
            }
            assert_eq!(span.has(now, &[None, None]), span == Span::LastDay);
            assert!(!span.begins_after(now, &[None, None]), "{span:?}");
        }
    }
}
