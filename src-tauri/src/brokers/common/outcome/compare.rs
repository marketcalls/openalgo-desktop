//! Comparing an order as it was sent with a row of the broker's book: when
//! the row is from, and whether it has the order's price type and prices
//! (P1-4). Read by the order reconciler, and by an adapter that judges its
//! own rows.

use chrono::{DateTime, Datelike, NaiveDateTime, TimeZone, Utc};

/// How far the broker's clock and this computer's may be apart: a row from
/// more than this before the placement cannot be it (P1-4 tightened it from
/// 120 s).
pub const CLOCK_SLACK_SECS: i64 = 60;

/// A book row's own time, read as IST (the brokers' local time) unless it says
/// its offset. A date from before there were such books stands for none
/// (`0001-01-01`, 1970 or 1980): it does not say that the row is an old one.
pub fn row_time(text: &str) -> Option<DateTime<Utc>> {
    parsed(text).filter(|t| t.year() >= 2000)
}

fn parsed(text: &str) -> Option<DateTime<Utc>> {
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    if let Ok(t) = DateTime::parse_from_rfc3339(text) {
        return Some(t.with_timezone(&Utc));
    }
    for f in [
        "%Y-%m-%d %H:%M:%S",
        "%Y-%m-%d %H:%M:%S%.f",
        "%d-%m-%Y %H:%M:%S",
        "%d-%b-%Y %H:%M:%S",
        "%d/%m/%Y %H:%M:%S",
        "%H:%M:%S %d-%m-%Y",
        "%Y-%m-%dT%H:%M:%S",
    ] {
        if let Ok(n) = NaiveDateTime::parse_from_str(text, f) {
            return chrono_tz::Asia::Kolkata
                .from_local_datetime(&n)
                .single()
                .map(|t| t.with_timezone(&Utc));
        }
    }
    None
}

/// An order's price type with its limit and trigger prices, where known.
#[derive(Debug, Clone, Copy, Default)]
pub struct Shape<'a> {
    pub pricetype: &'a str,
    pub price: Option<f64>,
    pub trigger_price: Option<f64>,
}

/// `SL-M`, `SL_M`, `slm` -> `SLM`.
fn price_kind(t: &str) -> String {
    t.trim()
        .chars()
        .filter(|c| !matches!(c, '-' | '_' | ' '))
        .collect::<String>()
        .to_ascii_uppercase()
}

/// Whether a book row has the shape the order was sent with: its price type
/// (a MARKET order may show as LIMIT, an SL-M as SL, after market price
/// protection), and its limit and trigger prices where they apply. A side
/// that does not say is not compared.
pub fn same_shape(sent: &Shape<'_>, shown: &Shape<'_>) -> bool {
    let (sent_as, shown_as) = (price_kind(sent.pricetype), price_kind(shown.pricetype));
    if sent_as.is_empty() || shown_as.is_empty() {
        return true;
    }
    let compatible = sent_as == shown_as
        || (sent_as == "MARKET" && shown_as == "LIMIT")
        || (sent_as == "SLM" && shown_as == "SL");
    if !compatible {
        return false;
    }
    let close = |a: f64, b: f64| (a - b).abs() <= 1e-6 * a.abs().max(b.abs()).max(1.0);
    let agree = |a: Option<f64>, b: Option<f64>| match (a, b) {
        (Some(a), Some(b)) if a > 0.0 && b > 0.0 => close(a, b),
        _ => true,
    };
    let priced = sent_as == shown_as && (sent_as == "LIMIT" || sent_as == "SL");
    let triggered = sent_as == "SL" || sent_as == "SLM";
    (!priced || agree(sent.price, shown.price))
        && (!triggered || agree(sent.trigger_price, shown.trigger_price))
}
