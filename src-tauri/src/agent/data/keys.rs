//! What a column's figures are, read from the whole words of its key.
//!
//! A key's words are split at underscores, dots and camel case
//! (`totalTradedVolume`). Brokers also glue words together
//! (`availablecash`), which the endings below read.

use serde::Serialize;

/// How a figure is written.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Format {
    Percent,
    Count,
    Money,
    Number,
}

const PERCENT_WORDS: &[&str] = &[
    "pct",
    "percent",
    "perc",
    "percentage",
    "weight",
    "weightage",
    "%",
];
const PERCENT_KEYS: &[&str] = &[
    "pchange",
    "pnlpercent",
    "changepercent",
    "percentchange",
    "perchange",
];
const PERCENT_ENDINGS: &[&str] = &["pct", "percent", "percentage"];
const COUNT_WORDS: &[&str] = &[
    "qty", "quantity", "volume", "count", "lots", "oi", "orders", "trades", "shares",
];
const COUNT_ENDINGS: &[&str] = &["qty", "quantity", "volume", "openinterest"];
const MONEY_WORDS: &[&str] = &[
    "pnl",
    "value",
    "amount",
    "cash",
    "margin",
    "collateral",
    "investment",
    "cost",
    "turnover",
    "payout",
    "charges",
];
const MONEY_ENDINGS: &[&str] = &[
    "value", "cash", "amount", "pnl", "margin", "debits", "realized", "charges",
];
const CHANGE_WORDS: &[&str] = &[
    "chg", "change", "pnl", "return", "returns", "gain", "loss", "growth", "diff", "delta", "move",
];
const CHANGE_ENDINGS: &[&str] = &["change", "chg", "pnl", "pnlpercent", "return", "returns"];
const CHANGE_STARTS: &[&str] = &["pchange", "m2m"];

/// Words in column keys as a trader reads them in a heading.
const SPOKEN: &[(&str, &str)] = &[
    ("ltp", "LTP"),
    ("pnl", "P&L"),
    ("pnlpercent", "P&L %"),
    ("pct", "%"),
    ("pchange", "Change %"),
    ("oi", "OI"),
    ("fii", "FII"),
    ("dii", "DII"),
    ("pe", "PE"),
    ("pb", "PB"),
    ("eps", "EPS"),
    ("roe", "ROE"),
    ("nav", "NAV"),
    ("iv", "IV"),
    ("rsi", "RSI"),
    ("sma", "SMA"),
    ("ema", "EMA"),
    ("vwap", "VWAP"),
    ("atr", "ATR"),
    ("isin", "ISIN"),
    ("ce", "CE"),
    ("52w", "52 week"),
    ("availablecash", "Available cash"),
    ("utiliseddebits", "Utilised debits"),
    ("m2mrealized", "Realised M2M"),
    ("m2munrealized", "Unrealised M2M"),
    ("averageprice", "Average price"),
    ("pricetype", "Price type"),
    ("orderid", "Order ID"),
];

/// The whole words of a key, lower case.
pub fn words(key: &str) -> Vec<String> {
    let mut spaced = String::with_capacity(key.len() + 4);
    let mut before = ' ';
    for c in key.chars() {
        if c.is_ascii_uppercase() && (before.is_ascii_lowercase() || before.is_ascii_digit()) {
            spaced.push('_');
        }
        spaced.push(c);
        before = c;
    }
    spaced
        .to_lowercase()
        .split(|c: char| !is_word(c))
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect()
}

fn is_word(c: char) -> bool {
    c.is_ascii_lowercase() || c.is_ascii_digit() || c == '%'
}

/// A key without what separates its words.
pub fn glued(key: &str) -> String {
    key.to_lowercase().chars().filter(|c| is_word(*c)).collect()
}

/// Whether any of `words` is one of `known`.
pub fn any_of(words: &[String], known: &[&str]) -> bool {
    words.iter().any(|w| known.contains(&w.as_str()))
}

fn ends(text: &str, endings: &[&str]) -> bool {
    endings.iter().any(|e| text.ends_with(e))
}

fn is_percent(key: &str) -> bool {
    let (words, glued) = (words(key), glued(key));
    if key.contains('%')
        || any_of(&words, PERCENT_WORDS)
        || PERCENT_KEYS.contains(&glued.as_str())
        || ends(&glued, PERCENT_ENDINGS)
    {
        return true;
    }
    any_of(&words, &["share"]) && !any_of(&words, COUNT_WORDS)
}

/// Whether a key's figure is a move up or down: a change, a return, P&L.
pub fn is_change(key: &str) -> bool {
    let glued = glued(key);
    any_of(&words(key), CHANGE_WORDS)
        || ends(&glued, CHANGE_ENDINGS)
        || CHANGE_STARTS.iter().any(|s| glued.starts_with(s))
}

/// How a column's figures read, from its key.
pub fn figure_format(key: &str) -> Format {
    let (words, glued) = (words(key), glued(key));
    if is_percent(key) {
        Format::Percent
    } else if any_of(&words, COUNT_WORDS) || ends(&glued, COUNT_ENDINGS) {
        Format::Count
    } else if any_of(&words, MONEY_WORDS) || ends(&glued, MONEY_ENDINGS) {
        Format::Money
    } else {
        Format::Number
    }
}

/// A column's key as a trader reads it in a heading: `ce_ltp` is CE LTP.
pub fn heading(key: &str) -> String {
    let text = key
        .split(['.', '_'])
        .filter(|w| !w.is_empty())
        .map(|word| {
            let lower = word.to_lowercase();
            SPOKEN
                .iter()
                .find(|(k, _)| *k == lower)
                .map_or(word, |(_, spoken)| *spoken)
        })
        .collect::<Vec<_>>()
        .join(" ");
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => key.to_string(),
    }
}

/// Whether `key` is `word` or ends in `_word`.
pub fn last_word_is(key: &str, known: &[&str]) -> bool {
    known.iter().any(|word| {
        key.strip_suffix(word)
            .is_some_and(|rest| rest.is_empty() || rest.ends_with('_'))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The cases of the web's tests, which name what each key means.
    #[test]
    fn a_figure_is_read_from_the_whole_words_of_its_key() {
        for (key, format) in [
            ("change_pct", Format::Percent),
            ("totalTradedVolume", Format::Count),
            ("availablecash", Format::Money),
            ("ltp", Format::Number),
            ("promoter_share", Format::Percent),
            ("shares_held", Format::Count),
            ("turnover", Format::Money),
            // `point` holds `oi`, but not as a word.
            ("pivot_point", Format::Number),
            ("m2munrealized", Format::Money),
        ] {
            assert_eq!(figure_format(key), format, "{key}");
        }
        assert!(is_change("day_change") && is_change("m2mrealized") && is_change("pChange"));
        assert!(!is_change("ltp") && !is_change("exchange_rate"));
    }

    #[test]
    fn a_heading_reads_as_a_trader_says_it() {
        for (key, text) in [
            ("ce_ltp", "CE LTP"),
            ("change_pct", "Change %"),
            ("availablecash", "Available cash"),
            ("prev_close", "Prev close"),
            ("_", "_"),
        ] {
            assert_eq!(heading(key), text);
        }
    }

    #[test]
    fn an_ending_counts_only_as_a_whole_word() {
        assert!(last_word_is("order_id", &["id"]) && last_word_is("id", &["id"]));
        assert!(!last_word_is("bid", &["id"]) && last_word_is("ce_lot_size", &["lot_size"]));
    }
}
