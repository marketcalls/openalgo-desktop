//! What a kind of short script job hands to the host: what the script is
//! given, which bars it may read, how long it may take and what it may say.
//!
//! The host ([`super::ScriptJobs`]) knows nothing of what a job is for. A kind
//! asks for its bounds, and gets them up to the host's own ceilings.

use super::bars::Bars;
use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::time::Duration;

/// The most any kind may ask for, whatever it asks.
pub const MAX_TIME: Duration = Duration::from_secs(300);
pub const MAX_BARS: usize = 100_000;
pub const MAX_OTHER_SERIES: usize = 5;
pub const MAX_ANSWER_BYTES: usize = 16 * 1024 * 1024;
pub const MAX_WAIT: Duration = Duration::from_secs(300);

/// Whose places a job takes. Every kind has its own, so no kind waits behind
/// another, and a live run has nothing to do with either.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Places {
    /// A backtest the Agent runs for the trader.
    Backtest,
    /// A look at a script's last bars (an automation made of code).
    Look,
}

impl Places {
    pub const ALL: [Places; 2] = [Places::Backtest, Places::Look];

    /// The name the page knows the kind by (`src/runner/job.ts`).
    pub fn name(self) -> &'static str {
        match self {
            Places::Backtest => "backtest",
            Places::Look => "look",
        }
    }

    pub(super) fn index(self) -> usize {
        match self {
            Places::Backtest => 0,
            Places::Look => 1,
        }
    }
}

/// What one job may use.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Bounds {
    /// From the moment it has a place to its answer, bars included.
    pub time: Duration,
    /// Bars of one series. More than these are refused, never cut: a kind that
    /// wants only the last of them drops the others in [`JobKind::take`].
    pub bars: usize,
    /// Series beside the job's own.
    pub other_series: usize,
    pub answer_bytes: usize,
    /// How long it waits for a place of its kind. Nothing: it is told at once
    /// that there is none.
    pub wait: Duration,
}

impl Bounds {
    /// These, and never more than the host allows.
    pub(super) fn within_ceilings(self) -> Self {
        Self {
            time: self.time.min(MAX_TIME),
            bars: self.bars.min(MAX_BARS),
            other_series: self.other_series.min(MAX_OTHER_SERIES),
            answer_bytes: self.answer_bytes.min(MAX_ANSWER_BYTES),
            wait: self.wait.min(MAX_WAIT),
        }
    }
}

/// One instrument on one timeframe.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Series {
    pub symbol: String,
    pub exchange: String,
    pub interval: String,
}

/// The bars a script asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asked {
    pub series: Series,
    /// Whether this is the series the job runs on, or one its script reads.
    pub own: bool,
    /// Whether it asked for the bars before its period too.
    pub warm: bool,
}

/// The days to read, both included.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Span {
    pub from: NaiveDate,
    pub to: NaiveDate,
}

/// One job of one kind.
pub trait JobKind: Send + Sync {
    fn places(&self) -> Places;
    fn bounds(&self) -> Bounds;
    /// The instrument and timeframe the script runs on.
    fn series(&self) -> Series;
    /// What the page is given, as the kind's own part of the page reads it.
    /// Never a key, a session or an account: a script sees all of it.
    fn job(&self) -> Value;
    /// The days to read for what the script asks. An error is a sentence.
    fn span(&self, asked: &Asked) -> Result<Span, String>;
    /// What of the bars read the script gets. An error is a sentence.
    fn take(&self, _asked: &Asked, bars: Bars) -> Result<Vec<Value>, String> {
        Ok(bars.rows)
    }
}

/// Why a job has no answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Stop {
    /// Every place of its kind is taken.
    Busy(usize),
    /// Whoever started it ended it, or the trader signed out.
    Cancelled,
    TimedOut(Duration),
    OutOfMemory,
    /// Its answer was larger than it may be.
    TooLarge,
    /// The page stopped answering.
    Silent,
    /// It could not be started; the sentence says why.
    NotStarted(String),
    /// The engine failed; the log says how.
    Failed,
}

impl Stop {
    /// What the trader is told, for a kind with no words of its own.
    pub fn sentence(&self) -> String {
        match self {
            Self::Busy(n) => format!(
                "{} of these are running already. Try again in a minute; nothing was run.",
                n
            ),
            Self::Cancelled => "The script was stopped.".into(),
            Self::TimedOut(limit) => format!(
                "The script was stopped because it took longer than {} seconds. Use fewer bars or a simpler script.",
                limit.as_secs()
            ),
            Self::OutOfMemory => "The script was stopped because it needed too much memory. Use fewer bars or a simpler script.".into(),
            Self::TooLarge => "The script's answer was too large to read. Use fewer bars or a simpler script.".into(),
            Self::Silent => "The script was stopped because its page stopped answering. Try again.".into(),
            Self::NotStarted(why) => why.clone(),
            Self::Failed => "The script could not be run. Try again; if it fails again, send the log to support.".into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_kind_gets_no_more_than_the_host_allows() {
        let asked = Bounds {
            time: Duration::from_secs(3_600),
            bars: 10_000_000,
            other_series: 50,
            answer_bytes: usize::MAX,
            wait: Duration::from_secs(86_400),
        };
        assert_eq!(
            asked.within_ceilings(),
            Bounds {
                time: MAX_TIME,
                bars: MAX_BARS,
                other_series: MAX_OTHER_SERIES,
                answer_bytes: MAX_ANSWER_BYTES,
                wait: MAX_WAIT,
            }
        );
        let small = Bounds {
            time: Duration::from_secs(60),
            bars: 1_000,
            other_series: 0,
            answer_bytes: 1_000,
            wait: Duration::ZERO,
        };
        assert_eq!(small.within_ceilings(), small);
    }

    #[test]
    fn every_kind_has_a_name_and_places_of_its_own() {
        for (i, kind) in Places::ALL.iter().enumerate() {
            assert_eq!(kind.index(), i);
        }
        assert_ne!(Places::Backtest.name(), Places::Look.name());
    }
}
