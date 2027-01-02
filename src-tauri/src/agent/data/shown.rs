//! Numbers of a dashboard as text, written the way the dashboard draws them
//! (the web's `shown_numbers.py`).
//!
//! The rules are those of `shared/format` in `@openuidev/dashboard-library`:
//! a format decides the unit, the decimals and the scale, so 0.245 as a
//! `ratio` reads 24.5% in a report as it does on the screen. Whole numbers
//! and rupees keep the Indian grouping of every other text of the Agent. A
//! figure that is missing is [`NOTHING`], never a zero.

use super::text::{in_groups, LAKHS};
use crate::agent::openui::budget::number_text;
use crate::agent::openui::constant::Constant;
use crate::agent::openui::tree::Text;
use rust_decimal::prelude::ToPrimitive;
use rust_decimal::{Decimal, RoundingStrategy};
use std::str::FromStr;

/// What stands for a value that is not there.
pub const NOTHING: &str = "-";

/// The groups of every currency but the rupee.
pub const THOUSANDS: usize = 3;

const SCALES: [&str; 5] = ["", "K", "M", "B", "T"];
const MOST_DECIMALS: f64 = 20.0;
/// From here on a figure is written with an exponent: a decimal holds no
/// more, and no market has such a figure.
const TOO_LARGE: f64 = 1e24;

#[derive(Debug, Clone, Copy, Default, PartialEq)]
enum Unit {
    #[default]
    Number,
    Compact,
    Money,
    MoneyCompact,
    MoneyPrecise,
    Days,
    Duration,
    Milliseconds,
    Multiplier,
    Percent,
    Ratio,
    /// None that is known, drawn as a number.
    Other,
}

impl Unit {
    fn named(name: &str) -> Unit {
        match name {
            "number" => Unit::Number,
            "compact" => Unit::Compact,
            "currency" => Unit::Money,
            "currency-compact" => Unit::MoneyCompact,
            "currency-precise" => Unit::MoneyPrecise,
            "days" => Unit::Days,
            "duration" => Unit::Duration,
            "ms" => Unit::Milliseconds,
            "multiplier" => Unit::Multiplier,
            "percent" => Unit::Percent,
            "ratio" => Unit::Ratio,
            _ => Unit::Other,
        }
    }
}

/// How a figure is written. The default is a plain number.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Format {
    unit: Unit,
    decimals: Option<u32>,
    currency: Text,
    prefix: Text,
    suffix: Text,
}

impl Format {
    pub fn percent() -> Format {
        Format {
            unit: Unit::Percent,
            ..Format::default()
        }
    }

    /// A preset's name or a format object as a program gives it; `None` for
    /// neither.
    pub fn of(given: &Constant) -> Option<Format> {
        let entries = match given {
            Constant::Text(name) if !name.is_empty() => {
                return Some(Format {
                    unit: Unit::named(name),
                    ..Format::default()
                })
            }
            Constant::Object(entries) if !entries.is_empty() => entries.iter().rev(),
            _ => return None,
        };
        let entry = |name: &str| {
            let found = entries.clone().find(|(key, _)| &**key == name);
            found.map(|(_, value)| value)
        };
        let words = |name: &str| match entry(name) {
            Some(Constant::Text(text)) => Text::clone(text),
            Some(Constant::Number(number)) if *number != 0.0 => number_text(*number).into(),
            _ => Text::default(),
        };
        let decimals = entry("decimals").and_then(Constant::number);
        Some(Format {
            unit: Unit::named(&words("type")),
            decimals: decimals.map(|given| given.clamp(0.0, MOST_DECIMALS) as u32),
            currency: words("currency").to_uppercase().into(),
            prefix: words("prefix"),
            suffix: words("suffix"),
        })
    }

    /// How many bytes of its own it adds to every figure.
    pub fn words(&self) -> usize {
        self.currency.len() + self.prefix.len() + self.suffix.len()
    }

    /// Whether it measures a rate, whose change reads in points.
    fn is_rate(&self) -> bool {
        matches!(self.unit, Unit::Percent | Unit::Ratio)
            || (self.unit == Unit::Number && self.suffix.trim() == "%")
    }
}

/// `value` with at most `decimals` decimals, a half rounded up.
fn rounded(value: Decimal, decimals: u32) -> Decimal {
    value.round_dp_with_strategy(decimals, RoundingStrategy::MidpointAwayFromZero)
}

/// `value` without its sign, with at least `least` and at most `most`
/// decimals.
fn digits(value: Decimal, most: u32, least: usize, groups: usize) -> String {
    let text = rounded(value.abs(), most).normalize().to_string();
    let (whole, fraction) = text.split_once('.').unwrap_or((&text, ""));
    let whole = in_groups(whole, groups);
    match format!("{fraction:0<least$}") {
        fraction if fraction.is_empty() => whole,
        fraction => format!("{whole}.{fraction}"),
    }
}

/// `text` with the sign of `value`, unless it shows nothing but zeros.
fn signed(value: Decimal, text: String) -> String {
    let shows = text.contains(|letter: char| matches!(letter, '1'..='9'));
    match value.is_sign_negative() && shows {
        true => format!("-{text}"),
        false => text,
    }
}

fn plain(value: Decimal, most: u32, least: usize) -> String {
    signed(value, digits(value, most, least, LAKHS))
}

/// `value` without its sign, in thousands, millions, billions or trillions.
fn scaled(value: Decimal, decimals: Option<u32>) -> String {
    let size = value.abs();
    let is_one_digit = |of: u64| size >= Decimal::from(of) && size < Decimal::from(of * 10);
    let decimals = decimals.unwrap_or_else(|| {
        if is_one_digit(1_000_000) || is_one_digit(1_000_000_000) {
            return 2;
        }
        u32::from(size >= Decimal::ONE_THOUSAND)
    });
    let at = |scale: usize| size * Decimal::new(1, 3 * scale as u32);
    let mut scale = 0;
    while scale + 1 < SCALES.len() && rounded(at(scale), decimals) >= Decimal::ONE_THOUSAND {
        scale += 1;
    }
    digits(at(scale), decimals, 0, LAKHS) + SCALES[scale]
}

fn symbol(currency: &str) -> Option<&'static str> {
    Some(match currency {
        "AUD" => "A$",
        "BRL" => "R$",
        "CAD" => "CA$",
        "CNY" => "CN\u{a5}",
        "EUR" => "\u{20ac}",
        "GBP" => "\u{a3}",
        "HKD" => "HK$",
        "INR" => "\u{20b9}",
        "JPY" => "\u{a5}",
        "KRW" => "\u{20a9}",
        "MXN" => "MX$",
        "NZD" => "NZ$",
        "" | "USD" => "$",
        _ => return None,
    })
}

fn money(value: Decimal, format: &Format) -> String {
    let currency = &*format.currency;
    let digits = if format.unit == Unit::MoneyCompact {
        scaled(value, format.decimals)
    } else {
        let is_precise = format.unit == Unit::MoneyPrecise;
        let most = format.decimals.unwrap_or(if is_precise { 2 } else { 0 });
        let cents = if matches!(currency, "JPY" | "KRW") {
            0
        } else {
            2
        };
        let least = if is_precise { most } else { most.min(cents) };
        let groups = if currency == "INR" { LAKHS } else { THOUSANDS };
        digits(value, most, least as usize, groups)
    };
    let named = match symbol(currency) {
        Some(symbol) => symbol.to_string(),
        None => format!("{currency} "),
    };
    signed(value, named + &digits)
}

fn percent(value: Decimal, decimals: Option<u32>) -> String {
    let size = value.abs();
    let decimals = match decimals {
        Some(decimals) => decimals,
        None if !size.is_zero() && size < Decimal::new(5, 2) => {
            let sign = if value.is_sign_negative() { "-" } else { "" };
            return format!("{sign}<0.1%");
        }
        None if size >= Decimal::ONE_THOUSAND => 0,
        None if size >= Decimal::new(9_995, 2) && size < Decimal::ONE_HUNDRED => 3,
        None => 1,
    };
    plain(value, decimals, 0) + "%"
}

fn duration(value: Decimal) -> String {
    let size = value.abs();
    let sign = if value.is_sign_negative() && !size.is_zero() {
        "-"
    } else {
        ""
    };
    let (ms, short) = (size * Decimal::ONE_THOUSAND, rounded(size, 1));
    if !size.is_zero() && size < Decimal::new(1, 1) {
        return format!("{sign}{}ms", rounded(ms, 0).normalize());
    }
    let whole = rounded(size, 0).to_u128();
    let Some(seconds) = whole.filter(|_| short >= Decimal::TEN) else {
        return format!("{sign}{}s", digits(size, 1, 0, LAKHS));
    };
    let parts = |large: u128, name: &str, small: u128, under: &str| match small {
        0 => format!("{sign}{large}{name}"),
        small => format!("{sign}{large}{name} {small}{under}"),
    };
    match seconds {
        0..60 => format!("{sign}{seconds}s"),
        60..3_600 => parts(seconds / 60, "m", seconds % 60, "s"),
        3_600..172_800 => parts(seconds / 3_600, "h", seconds % 3_600 / 60, "m"),
        _ => {
            let hours = (seconds + 1_800) / 3_600;
            parts(hours / 24, "d", hours % 24, "h")
        }
    }
}

fn milliseconds(value: Decimal) -> String {
    if value.abs() >= Decimal::ONE_THOUSAND {
        return plain(value * Decimal::new(1, 3), 2, 0) + " s";
    }
    plain(value, 0, 0) + " ms"
}

fn number(value: Decimal, decimals: Option<u32>) -> String {
    let most = decimals.unwrap_or(2);
    let smallest = Decimal::new(1, most);
    if !value.is_zero() && value.abs() * Decimal::TWO < smallest {
        return format!("<{}", digits(smallest, most, 0, LAKHS));
    }
    plain(value, most, 0)
}

/// A figure as it is drawn with `format`. What is rounded is its shortest
/// decimal text, so 1.005 reads 1.01.
fn figure(value: f64, format: &Format) -> String {
    let exact = (value.abs() < TOO_LARGE).then(|| Decimal::from_str(&value.to_string()).ok());
    let text = match exact.flatten() {
        None => number_text(value),
        Some(value) => match format.unit {
            Unit::Compact => signed(value, scaled(value, format.decimals)),
            Unit::Money | Unit::MoneyCompact | Unit::MoneyPrecise => money(value, format),
            Unit::Days => plain(value, format.decimals.unwrap_or(1), 0) + "d",
            Unit::Duration => duration(value),
            Unit::Milliseconds => milliseconds(value),
            Unit::Multiplier => {
                let decimals = format.decimals.unwrap_or(1);
                plain(value, decimals, decimals as usize) + "x"
            }
            Unit::Percent => percent(value, format.decimals),
            Unit::Ratio => percent(value * Decimal::ONE_HUNDRED, format.decimals),
            Unit::Number | Unit::Other => number(value, format.decimals),
        },
    };
    format!("{}{text}{}", format.prefix, format.suffix)
}

/// One value as the dashboard draws it with `format`.
pub fn shown(value: &Constant, format: &Format) -> String {
    match value {
        Constant::Flag(flag) => flag.to_string(),
        Constant::Number(number) => figure(*number, format),
        Constant::Text(text) if !text.is_empty() => text.to_string(),
        _ => NOTHING.into(),
    }
}

/// The first number in `text`: what ends with its whole part, its decimals
/// and what follows it.
fn first_number(text: &str) -> Option<(&str, &str, &str)> {
    let start = text.find(|letter: char| letter.is_ascii_digit())?;
    let end_of = |from: usize, is_part: fn(char) -> bool| {
        let rest = &text[from..];
        from + rest
            .find(|letter: char| !is_part(letter))
            .unwrap_or(rest.len())
    };
    let whole = end_of(start, |c| c.is_ascii_digit() || c == ',');
    let has_point = text[whole..].starts_with('.');
    let fraction = match has_point {
        true => end_of(whole + 1, |c| c.is_ascii_digit()),
        false => whole,
    };
    if fraction <= whole + 1 {
        return Some((&text[..whole], "", &text[whole..]));
    }
    Some((
        &text[..whole],
        &text[whole + 1..fraction],
        &text[fraction..],
    ))
}

/// The decimals that line a list up: the most any figure of it has, when all
/// share a unit.
fn shared_decimals(values: &[Constant], format: &Format) -> usize {
    let figures = values.iter().filter_map(Constant::number);
    let texts: Vec<String> = figures.map(|n| figure(n.abs(), format)).collect();
    let found: Vec<_> = texts.iter().filter_map(|text| first_number(text)).collect();
    let [(_, _, unit), _, ..] = found.as_slice() else {
        return 0;
    };
    if found.iter().any(|(_, _, other)| other != unit) {
        return 0;
    }
    let decimals = found.iter().map(|(_, fraction, _)| fraction.len());
    decimals.max().unwrap_or(0)
}

fn padded(text: String, decimals: usize) -> String {
    match first_number(&text) {
        Some((whole, fraction, rest)) if decimals > 0 => {
            format!("{whole}.{fraction:0<decimals$}{rest}")
        }
        _ => text,
    }
}

/// The values of one column or list, their figures with one number of
/// decimals.
pub fn shown_list(values: &[Constant], format: &Format) -> Vec<String> {
    let decimals = shared_decimals(values, format);
    let texts = values.iter().map(|value| match value {
        Constant::Number(number) => padded(figure(*number, format), decimals),
        other => shown(other, format),
    });
    texts.collect()
}

/// The values of a table's column of changes: `+11.4%`, or `+0.4 pts` for a
/// rate.
pub fn shown_changes(values: &[Constant], format: Option<&Format>) -> Vec<String> {
    let is_rate = format.is_some_and(Format::is_rate);
    let with = |unit: Unit, decimals: u32| Format {
        unit,
        decimals: Some(decimals),
        ..Format::default()
    };
    let (usual, small) = match is_rate {
        true => (with(Unit::Number, 1), with(Unit::Number, 2)),
        false => (
            format.cloned().unwrap_or_else(Format::percent),
            with(Unit::Percent, 2),
        ),
    };
    let decimals = shared_decimals(values, &usual);
    let texts = values.iter().map(|value| {
        let Constant::Number(number) = value else {
            return shown(value, &usual);
        };
        let is_tiny = *number != 0.0 && number.abs() < 0.1;
        let text = match is_tiny {
            true => figure(*number, &small),
            false => padded(figure(*number, &usual), decimals),
        };
        let sign = if *number > 0.0 { "+" } else { "" };
        let unit = if is_rate { " pts" } else { "" };
        format!("{sign}{text}{unit}")
    });
    texts.collect()
}

#[cfg(test)]
mod tests;
