//! What a run of a script found: its plots and its strategy's state on the
//! newest bar that closed, and the alerts of the bars since the run before it.
//! The page that ran it says so (`src/runner/look.ts`), and here it becomes
//! the words the trader and the bot read.
//!
//! - A script that can raise an alert speaks only when one fired. Any other
//!   tells its values whenever there is a new bar.
//! - One bar is told once: a run looks at the bars after the newest one the run
//!   before it saw. The first run, and the trader's own Run now, look at the
//!   newest bar as well.
//! - A strategy's orders and position are simulated, and called so.

use super::Chart;
use crate::agent::inbox::words::one_line;
use crate::agent::reordering::seen;
use crate::agent::routines::openings::ist_label;
use crate::agent::routines::schedule::ist;
use crate::agent::tools::numbers::grouped;
use chrono::DateTime;
use serde::Deserialize;

/// The longest text a run tells, in characters (the web's).
pub const MOST_CHARS: usize = 4_000;
/// The most alerts and values a run tells of, and how much of each.
const ALERTS: usize = 20;
const VALUES: usize = 30;
const ALERT_CHARS: usize = 300;
const TITLE_CHARS: usize = 80;
const ORDERS: usize = 10;

const SHORTENED: &str = "It found more than fits here.";
const SIMULATED: &str = "The strategy's own position, simulated (no order was placed):";

/// An alert of the script.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Alert {
    /// The bar it fired on, in seconds since 1970.
    pub bar: i64,
    pub text: String,
}

/// A plot's value on the newest bar; none where it has none there.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Plot {
    pub title: String,
    pub value: Option<f64>,
}

/// Where the script's strategy would stand after the newest bar.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Strategy {
    /// `long`, `short` or `flat`.
    pub side: String,
    pub units: f64,
    pub entry: Option<f64>,
    pub profit: Option<f64>,
    /// What it would have sent on that bar, in words.
    pub orders: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Found {
    /// The newest bar that has closed, in seconds since 1970.
    pub bar: i64,
    /// Whether the script can raise an alert at all.
    pub can_alert: bool,
    /// The oldest first.
    pub alerts: Vec<Alert>,
    pub plots: Vec<Plot>,
    pub strategy: Option<Strategy>,
}

/// The bars a run tells of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Since {
    /// The newest bar the run before it saw.
    pub bar: Option<i64>,
    /// The trader started it, to see what it finds now.
    pub asked: bool,
}

impl Since {
    fn is_new(self, bar: i64, newest: i64) -> bool {
        match self.bar {
            Some(saw) => bar > saw || (self.asked && bar == newest),
            None => bar == newest,
        }
    }
}

fn number(value: f64) -> String {
    let text = grouped(&format!("{:.4}", value));
    text.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// One line of the script's own words: nothing hidden, no key, not too long.
fn line(text: &str, most: usize) -> String {
    one_line(&seen(text), most)
}

/// When a bar of `chart` opened; only its day where a bar is a day or longer.
fn label(chart: &Chart, bar: i64) -> String {
    let Some(at) = DateTime::from_timestamp(bar, 0) else {
        return "an unknown time".into();
    };
    match chart.interval.as_str() {
        "D" | "W" | "M" | "Q" | "Y" => ist(at).format("%a %-d %b").to_string(),
        _ => ist_label(at),
    }
}

impl Found {
    fn new_alerts(&self, since: Since) -> Vec<&Alert> {
        let new = |alert: &&Alert| since.is_new(alert.bar, self.bar);
        self.alerts.iter().filter(new).collect()
    }

    /// What there is to tell; none when nothing happened.
    pub fn told(&self, chart: &Chart, since: Since) -> Option<String> {
        let speaks = match self.can_alert {
            true => !self.new_alerts(since).is_empty(),
            false => since.is_new(self.bar, self.bar),
        };
        speaks.then(|| self.text(chart, since))
    }

    /// Whether an alert of it asks for its bot.
    pub fn wakes(&self, since: Since) -> bool {
        !self.new_alerts(since).is_empty()
    }

    fn text(&self, chart: &Chart, since: Since) -> String {
        let mut parts = vec![format!(
            "{} on {}, {}, the bar of {}",
            chart.symbol,
            chart.exchange,
            chart.interval,
            label(chart, self.bar)
        )];
        let alerts = self.new_alerts(since);
        let mut cut = alerts.len() > ALERTS || self.plots.len() > VALUES;
        if !alerts.is_empty() {
            // The newest first: those are kept where there is no room for all.
            let newest = alerts.iter().rev().take(ALERTS);
            let lines = newest
                .map(|a| format!("- {}: {}", label(chart, a.bar), line(&a.text, ALERT_CHARS)));
            parts.push(block("Alerts:", lines));
        }
        if !self.plots.is_empty() {
            let lines = self.plots.iter().take(VALUES).map(|plot| {
                let value = plot.value.filter(|value| value.is_finite());
                let value = value.map_or_else(|| "no value on this bar".into(), number);
                format!("- {}: {}", line(&plot.title, TITLE_CHARS), value)
            });
            parts.push(block("Values:", lines));
        }
        if let Some(strategy) = &self.strategy {
            cut |= strategy.orders.len() > ORDERS;
            parts.push(block(SIMULATED, strategy.lines().into_iter()));
        }
        shortened(parts.join("\n\n"), cut)
    }
}

impl Strategy {
    fn lines(&self) -> Vec<String> {
        let held = match self.side.as_str() {
            "long" | "short" => {
                let entry = self.entry.map(|e| format!(" from {}", number(e)));
                let profit = self.profit.map(|p| format!(", open profit {}", number(p)));
                format!(
                    "- {} {}{}{}",
                    if self.side == "long" { "Long" } else { "Short" },
                    number(self.units),
                    entry.unwrap_or_default(),
                    profit.unwrap_or_default()
                )
            }
            _ => "- No position".into(),
        };
        let orders = self.orders.iter().take(ORDERS);
        let orders = orders.map(|order| format!("- On this bar: {}", line(order, ALERT_CHARS)));
        [held].into_iter().chain(orders).collect()
    }
}

fn block(title: &str, lines: impl Iterator<Item = String>) -> String {
    let lines: Vec<String> = lines.collect();
    format!("{}\n{}", title, lines.join("\n"))
}

/// `text` within [`MOST_CHARS`], with a word on it where some of it is not
/// there.
fn shortened(text: String, mut cut: bool) -> String {
    let room = MOST_CHARS.saturating_sub(SHORTENED.chars().count() + 2);
    let long = text.chars().count() > if cut { room } else { MOST_CHARS };
    let kept: String = match long {
        true => text.chars().take(room).collect(),
        false => text,
    };
    cut |= long;
    match cut {
        true => format!("{}\n\n{}", kept.trim_end(), SHORTENED),
        false => kept,
    }
}
