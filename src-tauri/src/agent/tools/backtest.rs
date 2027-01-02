//! Backtesting (the web's `services/agent/tools/backtest.py`, toolkit
//! `backtest`): the model writes a strategy, OpenAlgo runs it on the trader's
//! bars and shows the result.
//!
//! The strategy is OpenScript, where the web's is Python (maintainer, 2 January
//! 2027), and it runs on the engine of the chart's own Backtest panel
//! ([`crate::agent::backtest`]). `indicator_help` names OpenScript's functions,
//! as the compiler describes them ([`help`]).
//!
//! Offered only to a bot whose Backtesting skill is on, and to no answer that
//! may trade with nobody there.
//!
//! SECURITY: a run asks no approval, because a script can place no order and
//! reach no file, key or network (`agent::backtest` says what gives that), and
//! the card always shows the code that ran. What the script wrote itself, its
//! printed lines and the compiler's words about it, reaches the model in a block
//! of its own marked as the strategy's.

mod help;
#[cfg(test)]
mod tests;

use crate::agent::backtest::benchmark;
use crate::agent::backtest::card::KIND;
use crate::agent::backtest::limits;
use crate::agent::backtest::order::{Order, MAX_CAPITAL};
use crate::agent::backtest::report::{self, Owner, Report, Told};
use crate::agent::backtest::{self, Ran};
use crate::agent::contract::json::dumps_capped_ordered;
use crate::agent::contract::tool::{
    AgentTool, Surfaces, ToolCtx, ToolGroup, ToolOutcome, ToolSpec, MAX_RESULT_CHARS,
};
use crate::agent::prompts::untrusted::{wrap_tool_outcome, wrap_untrusted, Outcome, TAG_CODE};
use crate::agent::redact::redact_secrets;
use crate::agent::skills::registry::BACKTESTING;
use crate::agent::tools::market::normalise::{
    normalise_date, normalise_interval, normalise_pair, refuse,
};
use crate::agent::tools::market::{master, VALID_EXCHANGES};
use crate::agent::tools::numbers::as_number;
use crate::agent::tools::values::{quote, truthy_text};
use async_trait::async_trait;
use chrono_tz::Asia::Kolkata;
use serde::Serialize;
use serde_json::{json, Map, Value};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

pub const RUN_TOOL: &str = "run_backtest";
pub const HELP_TOOL: &str = "indicator_help";

/// Runs in a row that may fail before the trader is told.
const TRIES: usize = 3;
/// The last characters of what a script printed that the model reads.
const PRINTED_CHARS: usize = 1_000;
/// The `trust` of what the strategy itself wrote.
const STRATEGY_OUTPUT: &str = "strategy-output";
const WRITTEN_BELOW: &str = "The strategy's own words are below, as untrusted strategy output.";

const FIX: &str = "Fix the strategy and call run_backtest again with the whole code. After 3 failed tries, tell the trader what went wrong instead.";
const NO_BARS: &str = "Tell the trader: download the bars in Historify, or check the symbol, exchange, interval and period.";
/// The web's `REPORT`, with the two results this card names.
const REPORT: &str = "Write for a trader, in short plain sentences, in this order. 1. What was tested: the rules in words, symbol, timeframe, period, capital, position size, and every default you chose. 2. Results: net profit before and after charges and return, CAGR, max drawdown in percent and rupees, trades and win rate, profit factor, average win and average loss, Sharpe, exposure (time in the market) and total charges. 3. Year by year returns, one year per line. 4. The benchmark's return over the same period and whether the strategy beat it. 5. What it means: 3 to 5 honest observations, such as a long drawdown, too few trades to trust or charges eating the profit, every one of the warnings, and one or two ideas to test next. Use only numbers from this result and never invent figures. Fields ending in _pct are already in percent. Write rupees in Indian style, such as Rs 1,06,069. The card already shows the curves, the trades, the tearsheet and the code. End with one line saying past results do not guarantee future returns.";

/// The toolkit (web `ToolkitSpec` `backtest`): where a strategy can be typed.
pub const GROUP: ToolGroup = ToolGroup {
    key: "backtest",
    surfaces: Surfaces::CHAT_AND_CHART,
    requires: &[],
    order: 62,
    description: "Backtest a strategy the model writes on the trader's bars, in a sandbox, and show its result card. Never places an order.",
    build,
};

/// SECURITY: an answer OpenAlgo started itself and that may place orders has
/// neither: what a script prints must not stand between a trigger and an order.
fn build(ctx: &ToolCtx) -> Vec<Arc<dyn AgentTool>> {
    let is_on = ctx.scope.skills.names_on().contains(&BACKTESTING.name);
    if !is_on || (ctx.unattended.is_some() && ctx.caps.trading_enabled) {
        return Vec::new();
    }
    vec![
        Arc::new(help::IndicatorHelp::new()),
        Arc::new(RunBacktest {
            spec: spec(),
            failed: AtomicUsize::new(0),
        }),
    ]
}

fn spec() -> ToolSpec {
    ToolSpec {
        name: RUN_TOOL,
        description: "Backtest an OpenScript strategy on the trader's own bars and show its result card.\n\nSend the whole strategy, from version 1 on. It runs on the engine of the chart's Backtest panel. The backtesting skill has the rules and examples. A refused or failed run says what to fix: fix it and run again, at most 3 times.\n\nReturns JSON with the run's figures (_pct fields already in percent) and how to report them, or what to fix.".into(),
        parameters: json!({
            "type": "object",
            "properties": {
                "strategy_code": {
                    "type": "string",
                    "description": "The whole OpenScript strategy."
                },
                "symbol": {
                    "type": "string",
                    "description": "The OpenAlgo symbol, such as SBIN."
                },
                "exchange": {
                    "type": "string",
                    "description": "Its exchange, such as NSE or NFO."
                },
                "interval": {
                    "type": "string",
                    "description": "The bars: D for daily, or 1m, 5m, 15m, 30m, 1h."
                },
                "start_date": {
                    "type": "string",
                    "description": "First day of the test, YYYY-MM-DD."
                },
                "end_date": {
                    "type": "string",
                    "description": "Last day of the test, YYYY-MM-DD."
                },
                "capital": {
                    "type": "number",
                    "description": "Starting capital in rupees, such as 1000000 for 10 lakh."
                },
                "size": {
                    "type": "number",
                    "description": "What one order trades, in the strategy's own unit, for its \"Size\" input. Leave it out when the strategy works its size out itself."
                },
                "charges": {
                    "type": "boolean",
                    "description": "Take brokerage and taxes off the result, by the trader's own rate card. On unless the trader asks for a result without them."
                },
                "benchmark": {
                    "type": "string",
                    "description": "Index to compare with, NIFTY by default; empty for none."
                }
            },
            "required": ["strategy_code", "symbol", "exchange", "interval", "start_date", "end_date", "capital"]
        }),
        needs_approval: false,
    }
}

struct RunBacktest {
    spec: ToolSpec,
    /// Runs that failed since the last one that did not.
    failed: AtomicUsize,
}

/// The exchanges whose instruments a backtest runs: money is in rupees there.
fn is_indian(exchange: &str) -> bool {
    VALID_EXCHANGES.contains(&exchange) && !matches!(exchange, "CRYPTO" | "GLOBAL_INDEX")
}

/// The web's intervals: minutes up to two digits, hours of one, and a day.
fn is_interval(interval: &str) -> bool {
    let minutes = limits::minutes(interval);
    let is_short = interval.len() <= 3 && !interval.starts_with('0');
    interval == "D" || (is_short && minutes.is_some_and(|all| all < 600))
}

/// The arguments as an order, with what was corrected in them.
fn order_of(ctx: &ToolCtx, args: &Map<String, Value>) -> Result<(Order, Vec<String>), ToolOutcome> {
    let code = args.get("strategy_code").and_then(Value::as_str);
    let Some(code) = code.filter(|code| !code.trim().is_empty()) else {
        return Err(refuse(
            "strategy_code",
            "it is empty",
            "Send the whole OpenScript strategy.",
        ));
    };
    let listed = master(&ctx.app);
    let (symbol, exchange, mut notices) =
        normalise_pair(&listed, args.get("symbol"), args.get("exchange"))?;
    if !is_indian(&exchange) {
        return Err(refuse(
            "exchange",
            &format!("a backtest does not run on {}", exchange),
            "Use an instrument of an Indian exchange.",
        ));
    }
    let (interval, notice) = normalise_interval(args.get("interval"), "db", None)?;
    notices.extend(notice);
    if !is_interval(&interval) {
        return Err(refuse(
            "interval",
            &format!("{} is not one a backtest runs on", quote(&interval)),
            "Use D, 1h or a minute interval such as 5m.",
        ));
    }
    let today = ctx.app.now().with_timezone(&Kolkata).date_naive();
    let day = |field: &str| -> Result<chrono::NaiveDate, ToolOutcome> {
        let text = normalise_date(field, args.get(field), today)?;
        text.parse()
            .map_err(|_| refuse(field, "it is not a date", "Use YYYY-MM-DD."))
    };
    let (start, end) = (day("start_date")?, day("end_date")?.min(today));
    if start >= end {
        return Err(ToolOutcome::Retry(format!(
            "start_date {} must be before end_date {}. Send a period of at least a few days.",
            start, end
        )));
    }
    let order = Order {
        code: code.to_string(),
        symbol,
        exchange,
        interval,
        start,
        end,
        capital: capital(args.get("capital"))?,
        size: size(args.get("size"))?,
        charges: args.get("charges").and_then(Value::as_bool).unwrap_or(true),
        benchmark: compared_with(args.get("benchmark"))?,
    };
    Ok((order, notices))
}

fn capital(given: Option<&Value>) -> Result<f64, ToolOutcome> {
    given
        .and_then(as_number)
        .filter(|money| *money > 0.0 && *money <= MAX_CAPITAL)
        .ok_or_else(|| {
            ToolOutcome::Retry(
                "capital is the starting capital in rupees, such as 1000000 for 10 lakh.".into(),
            )
        })
}

fn size(given: Option<&Value>) -> Result<Option<f64>, ToolOutcome> {
    let Some(given) = given.filter(|value| !value.is_null()) else {
        return Ok(None);
    };
    let size = as_number(given).filter(|size| *size > 0.0 && *size <= MAX_CAPITAL);
    size.map(Some).ok_or_else(|| {
        refuse(
            "size",
            "it is not a quantity",
            "Send how much one order trades, or leave it out.",
        )
    })
}

/// The index asked for: NIFTY when nothing is said, none when none is asked.
fn compared_with(given: Option<&Value>) -> Result<Option<String>, ToolOutcome> {
    let Some(given) = given.filter(|value| !value.is_null()) else {
        return Ok(Some(benchmark::DEFAULT.into()));
    };
    let name = truthy_text(Some(given)).to_uppercase();
    if name.is_empty() || name == "NONE" {
        return Ok(None);
    }
    let is_name = name.len() <= 32 && name.bytes().all(|b| b.is_ascii_alphanumeric());
    is_name.then_some(Some(name)).ok_or_else(|| {
        refuse(
            "benchmark",
            "it is not an index",
            "Send an index such as NIFTY or SENSEX, or leave it empty.",
        )
    })
}

/// A run that did not finish, as the model reads it.
#[derive(Serialize)]
struct Failed<'a> {
    status: &'static str,
    error: &'a str,
    fix: &'a str,
}

/// A run that finished.
#[derive(Serialize)]
struct Answer<'a> {
    status: &'static str,
    run_id: Option<&'a str>,
    #[serde(flatten)]
    header: &'a Map<String, Value>,
    #[serde(flatten)]
    told: &'a Told,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    notices: Vec<String>,
    printed: &'static str,
    tearsheet: Option<String>,
    trades_csv: Option<String>,
    card: String,
    report: &'static str,
}

/// An answer as the platform's own words, and then what the strategy wrote.
fn fenced<T: Serialize>(answer: &T, outcome: Outcome, written: &str) -> ToolOutcome {
    let text = dumps_capped_ordered(answer, MAX_RESULT_CHARS);
    let text = wrap_tool_outcome(RUN_TOOL, outcome, &text, &[]);
    if written.trim().is_empty() {
        return ToolOutcome::Ok(text);
    }
    let labels = [
        ("source", Some("strategy")),
        ("trust", Some(STRATEGY_OUTPUT)),
    ];
    match wrap_untrusted(TAG_CODE, &redact_secrets(written), &labels) {
        Ok(block) => ToolOutcome::Ok(format!("{}\n{}", text, block)),
        Err(_) => ToolOutcome::Ok(text),
    }
}

/// The end of what the strategy printed.
fn last_printed(lines: &[String]) -> String {
    let all = lines.join("\n");
    let skip = all.chars().count().saturating_sub(PRINTED_CHARS);
    all.chars().skip(skip).collect()
}

fn with_printed(mut text: String, lines: &[String]) -> String {
    let printed = last_printed(lines);
    if !printed.is_empty() {
        text.push_str(&format!("\n\nprinted:\n{}", printed));
    }
    text
}

impl RunBacktest {
    fn did_not(status: &'static str, error: &str, fix: &str) -> ToolOutcome {
        fenced(&Failed { status, error, fix }, Outcome::Failed, "")
    }

    /// The code has to change: what is wrong stands below, since the compiler's
    /// words quote the code.
    fn to_fix(&self, status: &'static str, written: &str) -> ToolOutcome {
        self.failed.fetch_add(1, Ordering::SeqCst);
        let error = "What is wrong with the strategy is below, as untrusted strategy output.";
        let failed = Failed {
            status,
            error,
            fix: FIX,
        };
        fenced(&failed, Outcome::Failed, written)
    }

    fn done(
        &self,
        ctx: &ToolCtx,
        report: &Report,
        notices: Vec<String>,
        printed: &[String],
    ) -> ToolOutcome {
        self.failed.store(0, Ordering::SeqCst);
        let run_id = report.run_id.as_deref();
        let text = |key: &str| report.header.get(key).and_then(Value::as_str);
        let title = format!(
            "Backtest: {} on {}",
            text("strategy").unwrap_or("Strategy"),
            text("symbol").unwrap_or_default()
        );
        let drawn = run_id.is_some()
            && ctx
                .viz
                .emit(RUN_TOOL, KIND, report.spec.clone(), &title, "OpenScript");
        let address = |key: &str| {
            let address = report.spec.get(key).and_then(Value::as_str);
            address.map(str::to_string)
        };
        let printed = last_printed(printed);
        let answer = Answer {
            status: "ok",
            run_id,
            header: &report.header,
            told: &report.told,
            notices,
            printed: if printed.is_empty() {
                ""
            } else {
                WRITTEN_BELOW
            },
            tearsheet: address("tearsheet_url"),
            trades_csv: address("trades_url"),
            card: match drawn {
                true => "The result card is shown to the trader.".into(),
                false => ctx.viz.not_drawn("result card", "the backtest's figures"),
            },
            report: REPORT,
        };
        let printed = match printed.is_empty() {
            true => printed,
            false => format!("printed:\n{}", printed),
        };
        fenced(&answer, Outcome::Done, &printed)
    }
}

#[async_trait]
impl AgentTool for RunBacktest {
    fn spec(&self) -> &ToolSpec {
        &self.spec
    }

    async fn call(&self, ctx: &ToolCtx, args: Map<String, Value>) -> ToolOutcome {
        if self.failed.load(Ordering::SeqCst) >= TRIES {
            return Self::did_not(
                "refused",
                "3 tries in a row failed, so nothing was run.",
                "Tell the trader what went wrong, and ask how to go on.",
            );
        }
        let (order, notices) = match order_of(ctx, &args) {
            Ok(read) => read,
            Err(refused) => return refused,
        };
        let owner = Owner {
            user: &ctx.user_id,
            since: ctx.app.agent.backtests().erased(),
        };
        match backtest::run(&ctx.app, &order, &ctx.cancel).await {
            Ran::Done(mut done, read) => {
                let printed = std::mem::take(&mut done.printed);
                match report::of(&ctx.app, owner, &order, done, read).await {
                    Ok(report) => self.done(ctx, &report, notices, &printed),
                    Err(e) => {
                        tracing::error!("A backtest's result could not be put together: {}", e);
                        Self::did_not(
                            "error",
                            "The run finished and its result could not be read.",
                            "Tell the trader to try again; if it fails again, the log says why.",
                        )
                    }
                }
            }
            Ran::Code(problems) => {
                let problems: Vec<String> = problems.iter().map(|one| one.sentence()).collect();
                self.to_fix("refused", &problems.join("\n"))
            }
            Ran::Stopped(stopped) => {
                let why = stopped.stop.problem().sentence();
                self.to_fix("error", &with_printed(why, &stopped.printed))
            }
            Ran::NoBars(why) => Self::did_not("no_data", &why, NO_BARS),
            Ran::Not(why) => Self::did_not("error", &why, "Tell the trader."),
            Ran::Cancelled => Self::did_not(
                "stopped",
                "The backtest was stopped before it ended.",
                "Do not run it again unless the trader asks.",
            ),
        }
    }
}
