//! A finished run put together: its charges, its figures, its card, what its
//! page draws, and what of it is kept.

use super::benchmark::{self, Benchmark};
use super::card::{best_and_worst, points, thinned, Shown};
use super::costs::{self, Costs, Rates};
use super::figures::{self, percent, Figures, Listed};
use super::job::Read;
use super::order::Order;
use super::result::Done;
use super::{card, notes, store};
use crate::agent::redact::redact_secrets;
use crate::sandbox::charges::CHARGE_COLUMNS;
use crate::services::sandbox_export_service::sanitize;
use crate::services::symbol_service::csv_field;
use crate::state::AppState;
use serde::Serialize;
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;
use std::sync::Arc;

/// Points of the curve, and trades, a run's own page draws; the trades file has
/// every one.
const PAGE_POINTS: usize = 2_000;
const PAGE_TRADES: usize = 500;

/// A run, ready for the trader and for the model.
pub struct Report {
    /// Nothing when it could not be kept: it has no page then, and no card.
    pub run_id: Option<String>,
    pub header: Map<String, Value>,
    pub spec: Map<String, Value>,
    pub told: Told,
}

/// The figures the model is told (the web's `child.py` `shaped`).
#[derive(Debug, Serialize)]
pub struct Told {
    pub metrics: Map<String, Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rate_card: Option<costs::RateCard>,
    pub benchmark_return_pct: Option<f64>,
    pub yearly_returns_pct: BTreeMap<String, f64>,
    pub trades_by_exit_reason: BTreeMap<String, usize>,
    pub best_trades: Vec<Listed>,
    pub worst_trades: Vec<Listed>,
    pub warnings: Vec<String>,
    pub data: Read,
}

/// Whose run it is, and how often the kept runs had been removed when it began.
pub struct Owner<'a> {
    pub user: &'a str,
    pub since: u64,
}

/// Put `done` together and keep it under the trader's name.
pub async fn of(
    app: &Arc<AppState>,
    owner: Owner<'_>,
    order: &Order,
    done: Box<Done>,
    read: Read,
) -> crate::error::Result<Report> {
    let (index, note) = match benchmark::read(app, order).await {
        Ok(index) => (index, None),
        Err(why) => (None, Some(why)),
    };
    let (user, since, mut order) = (owner.user.to_string(), owner.since, order.clone());
    // What is shown, sent and stored holds no key, whatever the model wrote.
    order.code = redact_secrets(&order.code);
    app.blocking(move |app| {
        let costs = charged(app, &order, &done)?;
        let found = figures::of(&done, &costs, order.first_moment(), order.capital);
        let warnings = notes::of(&order, &done, &read, &costs, &found, note);
        let run = Run {
            order: &order,
            done: &done,
            costs: &costs,
            found: &found,
            index: index.as_ref(),
            warnings: &warnings,
        };
        let owner = Owner { user: &user, since };
        let run_id = run.keep(app, &owner, &read);
        Ok(run.report(run_id, read))
    })
    .await
}

/// The charges on a run's trades, or none where there are none to take.
fn charged(app: &AppState, order: &Order, done: &Done) -> crate::error::Result<Costs> {
    if !order.charges || done.own_charges {
        return Ok(Costs::none(done));
    }
    let conn = app.sqlite.conn()?;
    Ok(match Rates::read(&conn, order)? {
        Some(rates) => costs::of(order, done, &rates),
        None => Costs::none(done),
    })
}

struct Run<'a> {
    order: &'a Order,
    done: &'a Done,
    costs: &'a Costs,
    found: &'a Figures,
    index: Option<&'a Benchmark>,
    warnings: &'a [String],
}

impl Run<'_> {
    fn header(&self) -> Map<String, Value> {
        card::header(self.order, self.done, self.index)
    }

    fn benchmark_return(&self) -> Option<f64> {
        self.index.and_then(Benchmark::grown).map(percent)
    }

    /// Keep the run; nothing when the disk would not take it.
    fn keep(&self, app: &AppState, owner: &Owner, read: &Read) -> Option<String> {
        let settings = Value::Object(self.header()).to_string();
        let page = Value::Object(self.page(read)).to_string();
        let trades = trades_csv(&self.found.trades);
        let kept = store::Kept {
            code: &self.order.code,
            settings: settings.as_bytes(),
            result: page.as_bytes(),
            trades: trades.as_bytes(),
        };
        let runs = app.agent.backtests();
        runs.keep(&app.data_dir, owner.user, app.now(), &kept, owner.since)
            .inspect_err(|e| tracing::error!("A backtest could not be kept: {}", e))
            .ok()
    }

    /// What the run's own page draws.
    fn page(&self, read: &Read) -> Map<String, Value> {
        let trades = &self.found.trades;
        let from = trades.len().saturating_sub(PAGE_TRADES);
        let lines = CHARGE_COLUMNS.iter().zip(self.costs.lines.columns());
        let lines: Map<String, Value> = lines
            .map(|(name, value)| (name.to_string(), json!(value.to_string())))
            .collect();
        let monthly = self.found.monthly.iter();
        let monthly: Vec<Value> = monthly
            .map(|((year, month), share)| json!([year, month, percent(*share)]))
            .collect();
        let curve = thinned(&self.found.curve, PAGE_POINTS);
        let mut page = self.header();
        for (key, value) in [
            ("metrics", json!(self.found.metrics)),
            ("rate_card", json!(self.costs.card)),
            ("charges", Value::Object(lines)),
            ("warnings", json!(self.warnings)),
            ("benchmark_return_pct", json!(self.benchmark_return())),
            (
                "curve",
                json!(points(&curve, self.order.capital, self.index)),
            ),
            ("yearly", json!(card::yearly(self.found))),
            ("monthly", json!(monthly)),
            ("trades", json!(trades.get(from..))),
            ("trades_in_all", json!(trades.len())),
            ("exit_reasons", json!(self.found.by_exit_reason)),
            ("inputs", json!(self.done.inputs)),
            ("data", json!(read)),
            ("code", json!(self.order.code)),
        ] {
            page.insert(key.into(), value);
        }
        page
    }

    fn yearly(&self) -> BTreeMap<String, f64> {
        let yearly = self.found.yearly.iter();
        yearly
            .map(|(year, share)| (year.to_string(), percent(*share)))
            .collect()
    }

    fn report(&self, run_id: Option<String>, read: Read) -> Report {
        let spec = run_id.as_deref().map(|run_id| {
            Shown {
                run_id,
                order: self.order,
                done: self.done,
                costs: self.costs,
                found: self.found,
                benchmark: self.index,
                warnings: self.warnings,
            }
            .spec()
        });
        let (best, worst) = best_and_worst(&self.found.trades);
        let owned = |trades: Vec<&Listed>| trades.into_iter().cloned().collect();
        Report {
            run_id,
            header: self.header(),
            spec: spec.unwrap_or_default(),
            told: Told {
                metrics: self.found.metrics.clone(),
                rate_card: self.costs.card.clone(),
                benchmark_return_pct: self.benchmark_return(),
                yearly_returns_pct: self.yearly(),
                trades_by_exit_reason: self.found.by_exit_reason.clone(),
                best_trades: owned(best),
                worst_trades: owned(worst),
                warnings: self.warnings.to_vec(),
                data: read,
            },
        }
    }
}

const COLUMNS: [&str; 13] = [
    "entry_time",
    "exit_time",
    "side",
    "quantity",
    "entry_price",
    "exit_price",
    "gross_pnl",
    "charges",
    "net_pnl",
    "return_pct",
    "days_held",
    "entry_reason",
    "exit_reason",
];

/// Every trade, one a line. A tag is the script's own text, so one that a
/// spreadsheet would run as a formula is kept from that.
fn trades_csv(trades: &[Listed]) -> String {
    let number = |value: Option<f64>| value.map_or_else(String::new, |value| value.to_string());
    let mut out = COLUMNS.join(",");
    out.push_str("\r\n");
    for trade in trades {
        let row = [
            trade.entry_time.clone(),
            trade.exit_time.clone().unwrap_or_default(),
            trade.side.to_string(),
            trade.quantity.to_string(),
            trade.entry_price.to_string(),
            number(trade.exit_price),
            trade.gross_pnl.to_string(),
            trade.charges.to_string(),
            trade.net_pnl.to_string(),
            number(trade.return_pct),
            number(trade.days_held),
            sanitize(&trade.entry_reason),
            sanitize(&trade.exit_reason),
        ];
        let row: Vec<String> = row.iter().map(|field| csv_field(field)).collect();
        out.push_str(&row.join(","));
        out.push_str("\r\n");
    }
    out
}
