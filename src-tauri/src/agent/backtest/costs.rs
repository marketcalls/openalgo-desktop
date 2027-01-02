//! What a backtest's trades would have cost, by the app's own rate card
//! (`sandbox::charges`, `/sandbox/commissions`): the trader's brokerage, STT or
//! CTT, exchange charges, SEBI charges, stamp duty and GST. The source and the
//! date of every rate stand in `sandbox/charges/rates.rs`.
//!
//! The run itself never sees them. An OpenScript strategy cannot read its own
//! equity (engine 0.9.0), so charges change no trade, and the result before them
//! is the number the chart's Backtest panel shows.
//!
//! - The card holds the rates of one day ([`RateCard::as_of`]), and a trade of an
//!   earlier year pays those, as on the web.
//! - Every fill counts as an order of its own. A reversal is one order at the
//!   exchange and two fills here, so its brokerage is counted twice: too much
//!   rather than too little.
//! - Shares pay the intraday rates only where the strategy is an intraday one
//!   and the trade opened and closed on one day. Everything else is delivery.
//! - Left out, as on the app's card: the depository's charge for a sale of
//!   delivered shares, which the web's engine takes, and interest.

use super::figures::day;
use super::order::Order;
use super::result::{Done, Fill as Filled};
use crate::sandbox::charge_manager::read_plan;
use crate::sandbox::charges::{
    classify_segment, compute_charges, describe_brokerage, schedule_as_of, trade_value, Charges,
    Fill, Plan, Segment,
};
use chrono::NaiveDate;
use rusqlite::Connection;
use rust_decimal::prelude::{FromPrimitive, ToPrimitive};
use rust_decimal::Decimal;
use serde::Serialize;

/// What the trader knows the rate card as.
const CARD: &str = "OpenAlgo's rate card";

/// Whose charges a result names.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RateCard {
    pub name: &'static str,
    /// What the trades were billed as, each with its brokerage.
    pub billed_as: Vec<String>,
    /// The day the rates are of.
    pub as_of: NaiveDate,
}

/// One segment of the rate card, with the trader's brokerage for it.
#[derive(Debug, Clone, Copy)]
pub struct Rate {
    segment: &'static Segment,
    plan: Plan,
}

/// What an instrument is billed as, held for the day and carried over. Only
/// shares have two.
#[derive(Debug, Clone, Copy)]
pub struct Rates {
    intraday: Rate,
    delivery: Rate,
}

impl Rates {
    /// Those of what `order` trades, or nothing where the card has none for it:
    /// an index is not traded. Whether the sandbox charges its own fills does
    /// not matter here.
    pub fn read(conn: &Connection, order: &Order) -> rusqlite::Result<Option<Rates>> {
        let of = |product: &str| -> rusqlite::Result<Option<Rate>> {
            let Some(segment) = classify_segment(&order.exchange, product, &order.symbol) else {
                return Ok(None);
            };
            let plan = read_plan(conn, segment)?;
            Ok(Some(Rate { segment, plan }))
        };
        Ok(match (of("MIS")?, of("CNC")?) {
            (Some(intraday), Some(delivery)) => Some(Rates { intraday, delivery }),
            _ => None,
        })
    }
}

/// The charges of a run.
#[derive(Debug, Clone, Default)]
pub struct Costs {
    /// Of each trade, in the run's order.
    pub per_trade: Vec<f64>,
    /// Of each fill, with its time.
    pub at: Vec<(i64, f64)>,
    pub lines: Charges,
    pub card: Option<RateCard>,
}

impl Costs {
    /// A run nothing is charged for.
    pub fn none(done: &Done) -> Costs {
        Costs {
            per_trade: vec![0.0; done.trades.len()],
            ..Costs::default()
        }
    }

    pub fn total(&self) -> f64 {
        self.lines.total().to_f64().unwrap_or(0.0)
    }
}

/// Whether a trade was opened and closed on one day of an intraday strategy.
fn is_intraday(order: &Order, done: &Done, trade: usize) -> bool {
    let held = done.trades.get(trade);
    order.is_intraday()
        && done.declared.product != "overnight"
        && held.is_some_and(|one| one.closed().is_some_and(|at| day(at) == day(one.opened())))
}

/// What one fill costs, and the day it is of.
fn of_fill(order: &Order, fill: &Filled, rate: &Rate) -> Option<(Charges, NaiveDate)> {
    let on = day(fill.at())?;
    let worth = trade_value(
        Decimal::from_f64(fill.price())?,
        Decimal::from_f64(fill.units())?,
        Decimal::ONE,
    )?;
    let fill = Fill {
        exchange: &order.exchange,
        symbol: &order.symbol,
        action: if fill.is_buy() { "BUY" } else { "SELL" },
        trade_value: worth,
        on,
    };
    let plan = &rate.plan;
    let charges = compute_charges(Some(rate.segment), &fill, plan.flat, plan.percent);
    Some((charges, on))
}

/// The charges on every fill of `done`.
pub fn of(order: &Order, done: &Done, rates: &Rates) -> Costs {
    let mut costs = Costs::none(done);
    let mut billed: Vec<&Rate> = Vec::new();
    let mut last: Option<NaiveDate> = None;
    for fill in &done.fills {
        let rate = match is_intraday(order, done, fill.trade()) {
            true => &rates.intraday,
            false => &rates.delivery,
        };
        let Some((charges, on)) = of_fill(order, fill, rate) else {
            continue;
        };
        let cost = charges.total().to_f64().unwrap_or(0.0);
        costs.at.push((fill.at(), cost));
        if let Some(trade) = costs.per_trade.get_mut(fill.trade()) {
            *trade += cost;
        }
        costs.lines = costs.lines + charges;
        last = last.max(Some(on));
        if !billed.iter().any(|one| one.segment.key == rate.segment.key) {
            billed.push(rate);
        }
    }
    costs.card = last.map(|on| RateCard {
        name: CARD,
        billed_as: billed.into_iter().map(billed_as).collect(),
        as_of: schedule_as_of(on),
    });
    costs
}

fn billed_as(rate: &Rate) -> String {
    format!(
        "{}, brokerage {}",
        rate.segment.label,
        describe_brokerage(rate.plan.flat, rate.plan.percent)
    )
}
