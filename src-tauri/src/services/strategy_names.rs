//! What a person calls the strategy, or the page of OpenAlgo, an order came
//! from (web `services/strategy_names.py`).
//!
//! An order carries a tag: a strategy's name, an id that stands for one, or
//! the name one of OpenAlgo's own pages gives its orders. Positions, Order
//! Book and Trade Book show the same words for it, with the id behind a name
//! that two strategies there share.

use crate::error::Result;
use crate::sandbox::events::SQUARE_OFF;
use crate::state::AppState;
use crate::strategy::book::{
    is_carried, position_contract, FilledOrder, StrategyLeg, TaggedOrder, UnfilledOrder,
    NO_STRATEGY, SCALPING_EXIT,
};
use crate::strategy::RunMode;
use crate::trading::names::is_deployment_id;
use crate::trading::runner::store;
use std::collections::{HashMap, HashSet};

/// The page of OpenAlgo behind each name its own pages give an order, as a
/// person reads it. Any other name is a strategy's. A page that places orders
/// under a new name adds it here. An order sent without a strategy's name is
/// OpenAlgo's.
pub const PAGE_NAMES: [(&str, &str); 11] = [
    ("calendar_arbitrage", "Calendar Arbitrage"),
    ("chart-trading", "Charts"),
    ("GTT", "GTT"),
    ("GTT Modify", "GTT"),
    ("Holdings", "Holdings"),
    ("OptionChain", "Option Chain"),
    ("Scalping", "Scalping"),
    (SCALPING_EXIT, "Scalping"),
    ("UI Exit Position", "Positions"),
    (SQUARE_OFF, "Square-off"),
    (NO_STRATEGY, "OpenAlgo"),
];

/// The page an order's name stands for, or `None` for a strategy's.
pub fn page_name(strategy: &str) -> Option<&'static str> {
    let page = PAGE_NAMES.iter().find(|(tag, _)| *tag == strategy);
    page.map(|(_, name)| *name)
}

/// Symbol, exchange and product, as a mode's position book tells positions
/// apart.
pub type PositionKey = (String, String, String);

/// A strategy, or a page, in one contract.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Holder {
    pub strategy: String,
    pub symbol: String,
    pub exchange: String,
    pub product: String,
}

impl Holder {
    pub fn of_leg(leg: &StrategyLeg) -> Self {
        Self {
            strategy: leg.strategy.clone(),
            symbol: leg.symbol.clone(),
            exchange: leg.exchange.clone(),
            product: leg.product.clone(),
        }
    }

    pub fn of_order(order: &UnfilledOrder) -> Self {
        Self {
            strategy: order.strategy.clone(),
            symbol: order.symbol.clone(),
            exchange: order.exchange.clone(),
            product: order.product.clone(),
        }
    }

    pub fn of_filled(order: &FilledOrder) -> Self {
        Self {
            strategy: order.strategy.clone(),
            symbol: order.symbol.clone(),
            exchange: order.exchange.clone(),
            product: order.product.clone(),
        }
    }

    /// Who sent an order. A filter on a name spans the whole book, so two
    /// strategies of one name are told apart whatever they trade. A script
    /// that runs on several symbols is one strategy.
    pub fn of_sender(order: &TaggedOrder) -> Self {
        let by_contract = is_deployment_id(&order.strategy);
        let its = |text: &String| match by_contract {
            true => text.clone(),
            false => String::new(),
        };
        Self {
            strategy: order.strategy.clone(),
            symbol: its(&order.symbol),
            exchange: its(&order.exchange),
            product: its(&order.product),
        }
    }

    /// Whether it is a page of OpenAlgo's, and not a strategy.
    pub fn is_page(&self) -> bool {
        page_name(&self.strategy).is_some()
    }

    /// Whether the position book keeps its position from one day to the next.
    pub fn is_carried(&self) -> bool {
        is_carried(&self.exchange, &self.product)
    }

    /// The position it has a part of in a mode's position book.
    pub fn contract(&self, mode: RunMode) -> PositionKey {
        position_contract(&self.symbol, &self.exchange, &self.product, mode)
    }

    /// [`Holder::contract`] at the broker, whose books settle the orders.
    pub fn position(&self) -> PositionKey {
        self.contract(RunMode::Live)
    }
}

/// What the pages call a part that is no strategy's, besides a page's own: one that no order of OpenAlgo explains, and one that is not
/// confirmed.
const NOT_A_STRATEGY: [&str; 2] = ["Manual", "Not confirmed"];

/// The names of the strategies that are not called by their own.
pub type SavedNames = HashMap<String, String>;

/// What a person calls each deployment among `strategies`: its script and
/// interval.
pub fn saved_names<'a>(
    ctx: &AppState,
    mut strategies: impl Iterator<Item = &'a str>,
) -> Result<SavedNames> {
    if !strategies.any(is_deployment_id) {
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
