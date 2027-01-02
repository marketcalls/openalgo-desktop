//! What the page answers (`src/runner/backtest.ts`, `JobResult`).

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

#[derive(Debug, Deserialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum Outcome {
    Done(Box<Done>),
    Code { problems: Vec<Problem> },
    Stopped(Box<Stopped>),
    NoData { message: String },
    Failed { message: String },
}

/// Something about the code that has to change, with its line where it has one.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Problem {
    pub message: String,
    pub line: Option<u32>,
    pub code: Option<String>,
    pub fix: Option<String>,
    pub source: Option<String>,
}

impl Problem {
    /// As the model reads it: the line, what is wrong, what to write instead.
    pub fn sentence(&self) -> String {
        let mut text = match self.line.filter(|line| *line > 0) {
            Some(line) => format!("line {}: {}", line, self.message),
            None => self.message.clone(),
        };
        if let Some(code) = self.code.as_deref().filter(|code| !code.is_empty()) {
            text.push_str(&format!(" ({})", code));
        }
        if let Some(source) = self.source.as_deref().filter(|s| !s.trim().is_empty()) {
            text.push_str(&format!("\n    {}", source.trim_end()));
        }
        if let Some(fix) = self.fix.as_deref().filter(|fix| !fix.is_empty()) {
            text.push_str(&format!("\n  Fix: {}", fix));
        }
        text
    }
}

/// A script that failed on a bar.
#[derive(Debug, Deserialize)]
pub struct Stopped {
    pub stop: Stop,
    #[serde(default)]
    pub printed: Vec<String>,
}

/// Where and why (`RunStop` of `backtestWorkerProtocol.ts`).
#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Stop {
    pub code: String,
    pub title: String,
    pub fix: Option<String>,
    pub line: u32,
    /// The bar's open time, in epoch milliseconds.
    pub bar_time: Option<i64>,
}

impl Stop {
    /// The same as something to put right.
    pub fn problem(&self) -> Problem {
        let what = match self.title.as_str() {
            "" => "the script failed on a bar",
            title => title,
        };
        let on = self.bar_time.and_then(super::figures::stamp);
        Problem {
            message: match on {
                Some(on) => format!("{} (on the bar of {})", what, on),
                None => what.to_string(),
            },
            line: Some(self.line),
            code: Some(self.code.clone()),
            fix: self.fix.clone(),
            source: None,
        }
    }
}

/// What the strategy declares of itself.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Declared {
    pub qty: f64,
    pub qty_type: String,
    pub product: String,
    pub fill_on: String,
    pub slippage: f64,
}

/// An input of the strategy, and what it ran with.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Input {
    pub name: String,
    #[serde(default)]
    pub value: Value,
}

/// A run that reached its last bar.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Done {
    #[serde(default)]
    pub title: String,
    #[serde(default, deserialize_with = "or_default")]
    pub declared: Declared,
    #[serde(default)]
    pub inputs: Vec<Input>,
    /// The script declares a commission, which its figures have paid.
    pub own_charges: bool,
    /// It had earlier bars to begin with.
    pub warm: bool,
    /// The tick size or the lot size was not known and stood in for.
    pub assumed: bool,
    pub lot: f64,
    pub summary: Summary,
    pub trades: Vec<Trade>,
    pub fills: Vec<Fill>,
    pub equity: Vec<Point>,
    #[serde(default)]
    pub printed: Vec<String>,
}

fn or_default<'de, D: Deserializer<'de>>(from: D) -> Result<Declared, D::Error> {
    Ok(Option::<Declared>::deserialize(from)?.unwrap_or_default())
}

/// The engine's own summary, as the chart's panel shows it.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Summary {
    /// Of the trades that were closed.
    pub net_profit: f64,
}

/// `TradeRow`: times in epoch milliseconds, prices in rupees.
#[derive(Debug, Clone, Deserialize)]
pub struct Trade(
    i64,
    Option<i64>,
    String,
    f64,
    f64,
    Option<f64>,
    Option<f64>,
    f64,
    String,
);

impl Trade {
    pub fn opened(&self) -> i64 {
        self.0
    }
    /// Nothing while it is open.
    pub fn closed(&self) -> Option<i64> {
        self.1
    }
    pub fn is_long(&self) -> bool {
        self.2 == "long"
    }
    pub fn units(&self) -> f64 {
        self.3
    }
    pub fn entry(&self) -> f64 {
        self.4
    }
    pub fn exit(&self) -> Option<f64> {
        self.5
    }
    /// Before any charge.
    pub fn gross(&self) -> f64 {
        self.6.unwrap_or(0.0)
    }
    /// What the script's own commission came to.
    pub fn own_charges(&self) -> f64 {
        self.7
    }
    pub fn tag(&self) -> &str {
        &self.8
    }
}

/// `FillRow`.
#[derive(Debug, Clone, Deserialize)]
pub struct Fill(usize, i64, String, String, f64, f64, String);

impl Fill {
    /// The trade it is part of.
    pub fn trade(&self) -> usize {
        self.0
    }
    pub fn at(&self) -> i64 {
        self.1
    }
    pub fn is_exit(&self) -> bool {
        self.2 == "exit"
    }
    pub fn is_buy(&self) -> bool {
        self.3 == "buy"
    }
    pub fn units(&self) -> f64 {
        self.4
    }
    pub fn price(&self) -> f64 {
        self.5
    }
    pub fn tag(&self) -> &str {
        &self.6
    }
}

/// `EquityRow`: a bar's time, the account's worth and what is invested.
#[derive(Debug, Clone, Copy, Deserialize)]
pub struct Point(pub i64, pub f64, pub f64);
