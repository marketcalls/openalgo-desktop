//! Which strategy holds what, as the web answers it.

mod replay;

use super::settle::MANUAL_STRATEGIES;
use regex::Regex;
use std::collections::BTreeSet;
use std::path::Path;

/// Names in the same code that no order dialog sends: alerts a trader copies
/// to another platform, a Flow node's option strategy, and labels.
const NOT_AN_ORDER_BY_HAND: [&str; 7] = [
    "GoCharting Alert",
    "Strategy",
    "TradingView Line Alert",
    "TradingView Strategy",
    "straddle",
    "strategies",
    "strategy:",
];

/// Names the app itself sends for a press on a page.
const SENT_BY_THE_APP: [&str; 2] = ["Scalping", "UI Exit Position"];

fn sources(folder: &Path, found: &mut Vec<String>) {
    for entry in std::fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        if path.is_dir() {
            if name != "test" {
                sources(&path, found);
            }
        } else if (name.ends_with(".ts") || name.ends_with(".tsx")) && !name.contains(".test.") {
            found.push(std::fs::read_to_string(&path).unwrap());
        }
    }
}

/// Web `test_every_name_an_order_dialog_sends_is_known_as_placed_by_hand`: a
/// dialog with a new name would otherwise show the trader's own order as a
/// strategy's.
#[test]
fn every_name_an_order_dialog_sends_is_known_as_placed_by_hand() {
    let named = Regex::new(
        r#"(?:"strategy"|'strategy'|\bstrategy\b) *[:=] *["']([^"']+)["']|STRATEGY\s*=\s*["']([^"']+)["']|placeBasketOrder\(\s*\w+,\s*["']([^"']+)["']"#,
    )
    .unwrap();
    let mut files = Vec::new();
    let pages = Path::new(env!("CARGO_MANIFEST_DIR")).join("../src");
    sources(&pages, &mut files);
    let mut found: BTreeSet<&str> = SENT_BY_THE_APP.into();
    for file in &files {
        for name in named.captures_iter(file) {
            found.extend(name.iter().skip(1).flatten().map(|m| m.as_str()));
        }
    }
    found.retain(|name| !NOT_AN_ORDER_BY_HAND.contains(name));
    assert_eq!(found, MANUAL_STRATEGIES.into());
}
