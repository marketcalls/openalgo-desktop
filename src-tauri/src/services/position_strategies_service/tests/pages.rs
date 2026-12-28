//! Whose orders the pages' position is from, against the web's own answers,
//! and what the page calls the holders of a position.

use super::super::names::{Names, SavedNames};
use super::super::pages::by_newest_orders;
use super::super::settle::Holder;
use super::super::{shares_of, Held};
use crate::strategy::book::{FilledOrder, OpenBook, StrategyLeg};
use crate::strategy::RunMode;
use indexmap::{IndexMap, IndexSet};
use std::collections::HashMap;

const PAGES: [&str; 3] = ["OptionChain", "Scalping", "chart-trading"];

fn holder(strategy: &str, symbol: &str) -> Holder {
    Holder {
        strategy: strategy.into(),
        symbol: symbol.into(),
        exchange: "NSE".into(),
        product: "NRML".into(),
    }
}

fn filled(strategy: &str, quantity: f64) -> FilledOrder {
    FilledOrder {
        strategy: strategy.into(),
        symbol: "SBIN".into(),
        exchange: "NSE".into(),
        product: "NRML".into(),
        quantity,
        closes_position: false,
    }
}

/// One order: the page's place in [`PAGES`] and the signed quantity.
type Placed = (usize, f64);

/// What each page bought of the whole when its newest orders count first.
fn wanted(placed: &[Placed]) -> HashMap<usize, f64> {
    let net: f64 = placed.iter().map(|(_, signed)| signed).sum();
    let mut left = net.abs();
    let mut wanted = HashMap::new();
    for (page, signed) in placed.iter().rev() {
        if signed * net > 0.0 && left > 0.0 {
            let taken = signed.abs().min(left);
            *wanted.entry(*page).or_insert(0.0) += taken * net.signum();
            left -= taken;
        }
    }
    wanted
}

/// Web `test_the_newest_orders_name_the_pages_that_bought_what_is_held_or_nobody`,
/// throw by throw: `newest_orders.json` holds the orders its dice placed and
/// what the web answered to them.
#[test]
fn the_newest_orders_name_the_pages_that_bought_what_is_held_or_nobody() {
    let file = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/strategy_book/newest_orders.json"
    );
    type Throw = (Vec<Placed>, Option<Vec<Placed>>);
    let throws: Vec<Throw> = serde_json::from_reader(std::fs::File::open(file).unwrap()).unwrap();
    let (mut named, mut not_known) = (0, 0);
    for (placed, web) in throws {
        let mut parts: IndexMap<Holder, f64> = IndexMap::new();
        for (page, signed) in &placed {
            *parts.entry(holder(PAGES[*page], "SBIN")).or_insert(0.0) += signed;
        }
        parts.retain(|_, part| *part != 0.0);
        let newest_first = placed.iter().rev();
        let orders: Vec<FilledOrder> = newest_first
            .map(|(page, signed)| filled(PAGES[*page], signed.abs()))
            .collect();
        let orders: Vec<_> = orders
            .iter()
            .map(|order| (Holder::of_filled(order), order))
            .collect();
        let found = by_newest_orders(&parts, &orders);
        let page_of = |holder: &Holder| PAGES.iter().position(|page| *page == holder.strategy);
        let found: Option<Vec<Placed>> = found.map(|found| {
            let found = found.into_iter();
            found
                .map(|(h, part)| (page_of(&h).unwrap(), part))
                .collect()
        });
        assert_eq!(found, web, "{placed:?}");
        if let Some(found) = found {
            named += 1;
            let found: HashMap<usize, f64> = found.into_iter().collect();
            assert_eq!(found, wanted(&placed), "{placed:?}");
        } else {
            not_known += 1;
        }
    }
    assert!(
        named > 3 * not_known && not_known > 0,
        "{named} {not_known}"
    );
}

fn names(holders: &[Holder], saved: &[(&str, &str)]) -> Vec<String> {
    let saved: SavedNames = saved
        .iter()
        .map(|(strategy, name)| (strategy.to_string(), name.to_string()))
        .collect();
    let names = Names::of(holders.iter(), &saved, RunMode::Live);
    holders.iter().map(|h| names.get(&h.strategy)).collect()
}

const ON_SBIN: &str = "openscript_trend_SBIN_NSE_5m";
const AGAIN_ON_SBIN: &str = "openscript_other_SBIN_NSE_5m";

/// Web `test_strategies_of_one_name_on_a_contract_are_told_apart`,
/// `test_routines_called_like_a_page_are_told_apart_beside_it` and
/// `test_a_name_is_kept_where_no_contract_is_shared`: the page tells the
/// holders of a position apart by name.
#[test]
fn strategies_of_one_name_on_a_contract_are_told_apart() {
    let sbin = |strategy| holder(strategy, "SBIN");
    let alike = [sbin("Breakout"), sbin(ON_SBIN), sbin(AGAIN_ON_SBIN)];
    let saved = [(ON_SBIN, "Breakout"), (AGAIN_ON_SBIN, "Breakout")];
    assert_eq!(
        names(&alike, &saved),
        [
            "Breakout".to_string(),
            format!("Breakout ({ON_SBIN})"),
            format!("Breakout ({AGAIN_ON_SBIN})"),
        ]
    );

    let like_a_page = [sbin("chart-trading"), sbin(ON_SBIN), sbin(AGAIN_ON_SBIN)];
    let saved = [(ON_SBIN, "Charts"), (AGAIN_ON_SBIN, "Charts")];
    assert_eq!(
        names(&like_a_page, &saved),
        [
            "Charts".to_string(),
            format!("\"Charts\" (strategy) ({ON_SBIN})"),
            format!("\"Charts\" (strategy) ({AGAIN_ON_SBIN})"),
        ]
    );

    let on_infy = "openscript_trend_INFY_NSE_5m";
    let apart = [sbin(ON_SBIN), holder(on_infy, "INFY")];
    let saved = [(ON_SBIN, "trend (5m)"), (on_infy, "trend (5m)")];
    assert_eq!(names(&apart, &saved), ["trend (5m)", "trend (5m)"]);
}

/// Web `test_a_strategy_called_what_a_page_is_says_that_it_is_a_strategy`.
#[test]
fn a_strategy_called_what_a_page_is_says_that_it_is_a_strategy() {
    for tag in [
        "Charts",
        "charts ",
        "Option Chain",
        "scalping",
        "OpenAlgo",
        "Manual",
        "not confirmed",
    ] {
        let found = names(&[holder(tag, "SBIN")], &[]);
        assert_eq!(found, [format!("\"{tag}\" (strategy)")]);
    }
    assert_eq!(
        names(&[holder("Manual Scalper", "SBIN")], &[]),
        ["Manual Scalper"]
    );
}

/// Desktop: a leg from before Live and Sandbox were kept apart is asked about
/// here also when it is closed, and its profit may be part of what the
/// broker shows for the position, so nobody had it alone.
#[test]
fn a_closed_position_nobody_has_sorted_yet_keeps_a_page_from_standing_alone() {
    let leg = |strategy: &str, quantity: f64, realized_pnl: f64| StrategyLeg {
        strategy: strategy.into(),
        symbol: "SBIN".into(),
        exchange: "NSE".into(),
        product: "NRML".into(),
        quantity,
        average_price: 500.0,
        realized_pnl,
        today_realized_pnl: 0.0,
        traded_today: true,
        flat_overnight: true,
        updated_at: "2026-10-05 04:30:00".into(),
    };
    for (undecided, alone) in [(vec![], true), (vec![leg("ORB", 0.0, 750.0)], false)] {
        let book = OpenBook {
            legs: vec![leg("chart-trading", 10.0, 0.0)],
            undecided_legs: undecided,
            ..OpenBook::default()
        };
        let held = Held {
            mode: RunMode::Live,
            book: &book,
            shares: shares_of(&book),
            unconfirmed: IndexSet::new(),
            filled: &[],
        };
        let legs = held.answer(&SavedNames::new()).legs;
        let charts = (legs[0].name.as_str(), legs[0].alone);
        assert_eq!((legs.len(), charts), (1, ("Charts", alone)));
    }
}
