//! Automations made of code (the web's `services/agent/routine_code.py` and
//! `routine_kinds.py`): a script in OpenScript, run over the last bars of one
//! chart. An automation is one of three [`Kind`]s:
//!
//! - **AI**: each run asks the bot.
//! - **Code**: each run runs the script and reports what it found. No model is
//!   asked.
//! - **Check then AI**: each run looks first, and the bot is asked only when
//!   that found something: a page that changed ([`super::pages`]), or an
//!   alert of the script.
//!
//! The web runs a program of the computer here, in Python. The desktop runs
//! none: OpenScript can read bars and nothing else, so a script reaches no
//! file, no address, no account and no order.
//!
//! SECURITY: **a script runs only while the trader has approved it as it is.**
//! What they approve is the whole code with its chart, kept as their SHA-256
//! ([`Script::hash`]) and read again before every run. Whoever changes one of
//! them, a bot, a file or the page without its dialog, leaves a script that
//! does not run until they have read it again.

pub mod found;
mod job;
pub mod run;

use super::schedule::Said;
use crate::agent::bots::memory::text::mask;
use crate::agent::reordering::first;
use crate::agent::unattended::line::Lane;
use crate::services::schemas::{SUPPORTED_INTERVALS, VALID_EXCHANGES};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::ops::RangeInclusive;

/// The longest script, in characters (the web's).
pub const CODE_CHARS: usize = 20_000;
/// How many seconds one run may be given, and how many it has where the
/// trader set none. The web allows 900: a script over 1,000 bars needs few.
const SECONDS: RangeInclusive<i64> = 5..=300;
const USUAL_SECONDS: i64 = 60;
/// The longest name of an instrument.
const SYMBOL_CHARS: usize = 64;

const NO_SCRIPT: &str = "An automation made of code needs its code.";
const HAS_KEY: &str =
    "The code holds what looks like a key. A script cannot use one, so take it out.";
const NO_CHART: &str =
    "The code runs on one chart: give its symbol, its exchange and its interval.";

/// What a run of an automation does. It is set when it is made.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Ai,
    Code,
    Check,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Ai => "ai",
            Kind::Code => "code",
            Kind::Check => "check",
        }
    }

    /// The places its runs take. A check holds one for an answer from the
    /// start: its bot may be asked.
    pub fn lane(self) -> Lane {
        match self {
            Kind::Code => Lane::Script,
            Kind::Ai | Kind::Check => Lane::Ai,
        }
    }

    pub fn named(name: &str) -> Option<Kind> {
        let all = [Kind::Ai, Kind::Code, Kind::Check];
        all.into_iter().find(|kind| kind.as_str() == name)
    }
}

/// The chart a script runs on.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Chart {
    pub symbol: String,
    pub exchange: String,
    pub interval: String,
}

/// The script of an automation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Script {
    pub code: String,
    pub chart: Chart,
    /// How many seconds a run may take, where the trader set it.
    pub time_limit: Option<i64>,
}

impl Script {
    /// What the trader approves, as one value: the code and the chart.
    pub fn hash(&self) -> String {
        let chart = &self.chart;
        let whole = json!([self.code, chart.symbol, chart.exchange, chart.interval]);
        hex::encode(Sha256::digest(whole.to_string().as_bytes()))
    }

    /// The seconds one run may take.
    pub fn seconds(&self) -> i64 {
        self.time_limit.unwrap_or(USUAL_SECONDS)
    }

    /// Whether a request says something of a script.
    pub fn is_named(values: &Map<String, Value>) -> bool {
        ["code", "chart", "time_limit"]
            .iter()
            .any(|field| values.get(*field).is_some_and(|raw| !raw.is_null()))
    }

    /// The script a request leaves, given the `stored` one; or why not.
    pub fn checked(values: &Map<String, Value>, stored: Option<&Script>) -> Said<Script> {
        let named = |field: &str| values.get(field).filter(|raw| !raw.is_null());
        let code = match (named("code"), stored) {
            (Some(raw), _) => code(raw)?,
            (None, Some(stored)) => stored.code.clone(),
            (None, None) => return Err(NO_SCRIPT.into()),
        };
        let chart = match (named("chart"), stored) {
            (Some(raw), _) => chart(raw)?,
            (None, Some(stored)) => stored.chart.clone(),
            (None, None) => return Err(NO_CHART.into()),
        };
        let time_limit = match values.get("time_limit") {
            None => stored.and_then(|stored| stored.time_limit),
            Some(Value::Null) => None,
            Some(raw) => Some(seconds(raw)?),
        };
        Ok(Script {
            code,
            chart,
            time_limit,
        })
    }

    /// The script as the trader is shown it before they say yes to it.
    pub fn shown(&self) -> Value {
        let chart = &self.chart;
        json!({
            "code": self.code,
            "symbol": chart.symbol,
            "exchange": chart.exchange,
            "interval": chart.interval,
        })
    }

    /// Whether `shown`, what the trader had before them when they said yes, is
    /// this script.
    pub fn is_what_was_shown(&self, shown: &Value) -> bool {
        let same = |field: &str, text: &str| shown[field].as_str() == Some(text);
        same("code", &self.code)
            && same("symbol", &self.chart.symbol)
            && same("exchange", &self.chart.exchange)
            && same("interval", &self.chart.interval)
    }
}

/// A script's text as it is stored: its lines ended with a line feed, as the
/// card shows them and the compiler reads them.
fn code(raw: &Value) -> Said<String> {
    let text = raw.as_str().unwrap_or_default();
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    if text.trim().is_empty() {
        return Err(NO_SCRIPT.into());
    }
    if text.chars().count() > CODE_CHARS {
        return Err(format!("The code is at most {} characters.", CODE_CHARS));
    }
    if let Some(place) = first(&text) {
        return Err(format!(
            "The code holds an invisible character ({}), so it may do something else than you read. Delete that character.",
            place
        ));
    }
    if mask(&text) != text {
        return Err(HAS_KEY.into());
    }
    Ok(text)
}

fn chart(raw: &Value) -> Said<Chart> {
    let of = |field: &str| raw[field].as_str().unwrap_or_default().trim().to_string();
    let (symbol, exchange) = (of("symbol").to_uppercase(), of("exchange").to_uppercase());
    let interval = of("interval");
    if symbol.is_empty() || exchange.is_empty() || interval.is_empty() {
        return Err(NO_CHART.into());
    }
    let reads = symbol.chars().all(|c| c.is_ascii_graphic());
    if symbol.chars().count() > SYMBOL_CHARS || !reads {
        return Err("That symbol is not one of an exchange: write it as OpenAlgo does, for example NIFTY30JAN25FUT.".into());
    }
    if !VALID_EXCHANGES.contains(&exchange.as_str()) {
        return Err(format!(
            "The exchange is one of {}.",
            VALID_EXCHANGES.join(", ")
        ));
    }
    let known: Vec<&str> = intervals().collect();
    if !known.contains(&interval.as_str()) {
        return Err(format!("The interval is one of {}.", known.join(", ")));
    }
    Ok(Chart {
        symbol,
        exchange,
        interval,
    })
}

/// The bars a script runs on: OpenAlgo's intervals that the language has a word
/// for, which are whole minutes, hours, days, weeks and months.
fn intervals() -> impl Iterator<Item = &'static str> {
    let all = SUPPORTED_INTERVALS.iter().copied();
    all.filter(|interval| !interval.ends_with(['s', 'Q', 'Y']))
}

fn seconds(raw: &Value) -> Said<i64> {
    raw.as_i64()
        .filter(|seconds| SECONDS.contains(seconds))
        .ok_or_else(|| {
            format!(
                "The time limit is {} to {} seconds.",
                SECONDS.start(),
                SECONDS.end()
            )
        })
}

#[cfg(test)]
mod tests;
