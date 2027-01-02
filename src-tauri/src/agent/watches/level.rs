//! The price a watch waits for, how long it waits, and the words for both.

use crate::agent::check_backs::times::one_line;
use crate::agent::tools::numbers::grouped;
use chrono::{DateTime, Duration, Utc};

const LONGEST_DAYS: i64 = 30;

/// At or past a price.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Level {
    /// Met at or above the price, else at or below it.
    pub above: bool,
    pub price: f64,
}

/// `24,450.50` as a number.
fn number(text: &str) -> Option<f64> {
    let digits = |text: &str| !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
    let (whole, fraction) = match text.split_once('.') {
        Some((whole, fraction)) => (whole, Some(fraction)),
        None => (text, None),
    };
    let starts = whole.starts_with(|c: char| c.is_ascii_digit());
    if !starts || !digits(&whole.replace(',', "")) || !fraction.is_none_or(digits) {
        return None;
    }
    text.replace(',', "").parse().ok()
}

impl Level {
    /// `above 24,450` or `below 24,450`.
    pub fn parse(when: &str) -> Result<Level, String> {
        let wanted = || "Say when as \"above <price>\" or \"below <price>\".".to_string();
        let text = one_line(when).to_ascii_lowercase();
        let (side, price) = text.split_once(' ').ok_or_else(wanted)?;
        let above = match side {
            "above" => true,
            "below" => false,
            _ => return Err(wanted()),
        };
        let price = number(price).ok_or_else(wanted)?;
        if !price.is_finite() || price <= 0.0 {
            return Err("The level must be a price above zero.".into());
        }
        Ok(Level { above, price })
    }

    pub fn is_met_by(&self, price: f64) -> bool {
        if self.above {
            price >= self.price
        } else {
            price <= self.price
        }
    }

    /// As it is stored and sent.
    pub fn side(&self) -> &'static str {
        if self.above {
            "above"
        } else {
            "below"
        }
    }

    /// `at or above 24,450.00`.
    pub fn words(&self) -> String {
        format!("at or {} {}", self.side(), price_text(self.price))
    }

    /// What a watch that is met at `price` saw.
    pub fn met_words(&self, symbol: &str, exchange: &str, price: f64) -> String {
        format!(
            "{} ({}) is at {}, {} as you watched for",
            symbol,
            exchange,
            price_text(price),
            self.words()
        )
    }
}

/// `24,450.00`; on a finer tick with the digits it has (`83.4525`), which the
/// web rounds away: a price below its level would read as equal to it.
pub fn price_text(price: f64) -> String {
    let digits = if price.abs() < 1.0 { 8 } else { 4 };
    let exact = format!("{:.*}", digits, price);
    let paise = exact.len() - digits + 2;
    let kept = exact.trim_end_matches('0').len().max(paise);
    grouped(&exact[..kept])
}

/// When a watch set now ends at the latest.
pub fn longest(now: DateTime<Utc>) -> DateTime<Utc> {
    now + Duration::days(LONGEST_DAYS)
}

/// When a watch set now ends, `usual` days on where the call names none.
pub fn until(days: i64, usual: i64, now: DateTime<Utc>) -> Result<DateTime<Utc>, String> {
    let days = if days == 0 { usual } else { days };
    if !(1..=LONGEST_DAYS).contains(&days) {
        return Err(format!("A watch lasts 1 to {} days.", LONGEST_DAYS));
    }
    Ok(now + Duration::days(days))
}
