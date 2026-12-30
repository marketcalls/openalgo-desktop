//! What a person calls who holds a position: a strategy, an OpenScript run or
//! a page of OpenAlgo (web `services/position_strategies_service.py`).

use super::pages::{page_name, PAGE_NAMES};
use super::settle::{Holder, PositionKey};
use crate::error::Result;
use crate::state::AppState;
use crate::strategy::book::OpenBook;
use crate::strategy::RunMode;
use crate::trading::names::is_deployment_id;
use crate::trading::runner::store;
use std::collections::{HashMap, HashSet};

/// What the Positions page calls a part that is no strategy's, besides the
/// pages: one that no order of OpenAlgo explains, and one that is not
/// confirmed.
const NOT_A_STRATEGY: [&str; 2] = ["Manual", "Not confirmed"];

/// The names of the strategies that are not called by their own.
pub type SavedNames = HashMap<String, String>;

/// What a person calls each deployment in the book: its script and interval.
pub fn saved_names(ctx: &AppState, book: &OpenBook) -> Result<SavedNames> {
    let legs = [
        &book.legs,
        &book.closed_legs,
        &book.unknown_legs,
        &book.undecided_legs,
    ];
    let mut strategies = legs
        .into_iter()
        .flatten()
        .map(|leg| &leg.strategy)
        .chain(book.unfilled_orders.iter().map(|order| &order.strategy));
    if !strategies.any(|name| is_deployment_id(name)) {
        return Ok(SavedNames::new());
    }
    let deployments = store::all_deployments(&*ctx.sqlite.conn()?)?;
    let named = deployments.into_values().filter(|d| !d.script.is_empty());
    Ok(named
        .map(|d| {
            let script = store::stem(&d.script);
            let name = if d.interval.is_empty() {
                script.to_string()
            } else {
                format!("{script} ({})", d.interval)
            };
            (d.deployment, name)
        })
        .collect())
}

/// What each holder is called on the page.
pub struct Names(HashMap<String, String>);

impl Names {
    /// The name of each of `holders`, with its id behind one that two
    /// strategies on a contract have: the page tells the holders of a
    /// position apart by name.
    pub fn of<'a>(
        holders: impl Iterator<Item = &'a Holder>,
        saved: &SavedNames,
        mode: RunMode,
    ) -> Self {
        let mut names = HashMap::new();
        let mut called: HashMap<(PositionKey, String), HashSet<&str>> = HashMap::new();
        for holder in holders {
            let strategy = holder.strategy.as_str();
            let name = saved.get(strategy).map_or(strategy, String::as_str);
            let name = own_name(strategy, name);
            if !holder.is_page() {
                let alike = called.entry((holder.contract(mode), name.clone()));
                alike.or_default().insert(strategy);
            }
            names.insert(strategy.to_string(), name);
        }
        for strategy in called
            .into_values()
            .filter(|strategies| strategies.len() > 1)
            .flatten()
            .collect::<HashSet<&str>>()
        {
            if let Some(name) = names.get_mut(strategy).filter(|n| n.as_str() != strategy) {
                *name = format!("{name} ({strategy})");
            }
        }
        Self(names)
    }

    pub fn get(&self, strategy: &str) -> String {
        let known = self.0.get(strategy).cloned();
        known.unwrap_or_else(|| own_name(strategy, strategy))
    }
}

/// A strategy that is called what a page is, or "Manual", says that it is a
/// strategy.
fn own_name(strategy: &str, name: &str) -> String {
    if let Some(page) = page_name(strategy) {
        return page.to_string();
    }
    let said = name.trim().to_lowercase();
    let pages = PAGE_NAMES.iter().map(|(_, page)| *page);
    if pages
        .chain(NOT_A_STRATEGY)
        .any(|other| other.to_lowercase() == said)
    {
        format!("\"{name}\" (strategy)")
    } else {
        name.to_string()
    }
}
