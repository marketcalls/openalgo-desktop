//! What a leg holds and what a fill does to it: arithmetic without a
//! database (web `database/strategy_book_db.py`).

use super::super::dispatch::RunMode;
use crate::brokers::common::mapping::{position_product, Exchange};
use chrono::{DateTime, Days, Duration, NaiveDate, Utc};
use chrono_tz::Asia::Kolkata;

/// The days a figure is read or booked on: the trading session, which ends
/// at `SESSION_EXPIRY_TIME`, and the exchange day, which ends at 03:00 IST
/// when every Indian exchange is closed.
#[derive(Debug, Clone)]
pub(super) struct Today {
    pub session: String,
    pub exchange: String,
    /// Whether a session goes on into the exchange day after its own date.
    session_ends_late: bool,
}

impl Today {
    pub fn at(now: DateTime<Utc>, expiry: (u32, u32)) -> Self {
        Self {
            session: super::super::session::session_day(now, expiry.0, expiry.1).to_string(),
            exchange: exchange_day(now).to_string(),
            session_ends_late: expiry > (3, 0),
        }
    }

    /// The last exchange day a session has any part in (web
    /// `utils.session.last_exchange_date`).
    fn last_exchange_day_of(&self, session: &str) -> Option<String> {
        let day: NaiveDate = session.parse().ok()?;
        let last = if self.session_ends_late {
            day.checked_add_days(Days::new(1))?
        } else {
            day
        };
        Some(last.to_string())
    }
}

/// The exchange day a moment belongs to.
pub(super) fn exchange_day(moment: DateTime<Utc>) -> NaiveDate {
    (moment.with_timezone(&Kolkata) - Duration::hours(3)).date_naive()
}

/// The contract of a strategy's leg or order.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) struct Contract {
    pub user_id: String,
    pub strategy: String,
    pub symbol: String,
    pub exchange: String,
    pub product: String,
}

impl Contract {
    fn on_crypto_venue(&self) -> bool {
        self.exchange == Exchange::Crypto.as_str()
    }

    /// Whether a position in it is intraday. The broker and the sandbox both
    /// square one off on its own day, without an order from the strategy. A
    /// crypto venue carries it over.
    pub fn ends_with_its_day(&self) -> bool {
        self.product == "MIS" && !self.on_crypto_venue()
    }

    /// [`is_carried`] of its exchange and product.
    pub fn is_carried(&self) -> bool {
        is_carried(&self.exchange, &self.product)
    }

    /// Whether what was held overnight is a holding, and not in the position
    /// book: delivery shares, except on a crypto venue, which has no holdings.
    fn becomes_a_holding(&self) -> bool {
        self.product == "CNC" && !self.on_crypto_venue()
    }
}

/// Whether the position book keeps a position from one day to the next.
pub fn is_carried(exchange: &str, product: &str) -> bool {
    product == "NRML" || exchange == Exchange::Crypto.as_str()
}

/// What tells one position from another in the position book of a mode.
///
/// A crypto venue has no products. Its brokers take any with an order and
/// list the contract under one, so there the product is left empty. A carried
/// derivative is one position under either word for it (`position_product`).
/// The sandbox keeps a position for each product on every exchange.
pub fn position_contract(
    symbol: &str,
    exchange: &str,
    product: &str,
    mode: RunMode,
) -> (String, String, String) {
    let product = match mode {
        RunMode::Sandbox => product,
        RunMode::Live if exchange == Exchange::Crypto.as_str() => "",
        RunMode::Live => position_product(exchange, product),
    };
    (symbol.into(), exchange.into(), product.into())
}

/// The figures of one leg. The average price and the realized P&L depend on
/// the order of the fills, so they are kept and not worked out when read.
#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct Figures {
    /// Signed: positive long, negative short.
    pub quantity: f64,
    pub average_price: f64,
    pub realized_pnl: f64,
    /// Of the session in `trade_date`.
    pub today_realized_pnl: f64,
    /// The session of the last fill.
    pub trade_date: Option<String>,
    /// The exchange day of the last fill. `None` when an older version
    /// booked it.
    pub traded_on: Option<String>,
    /// Held before the first fill of that day. `None` when that is not known.
    pub session_start_quantity: Option<f64>,
}

impl Figures {
    /// Whether the last fill was on the current exchange day.
    ///
    /// Of a fill an older version booked, only the session is known. It
    /// counts until the day that session ends in is over, so an open position
    /// is never taken as ended.
    fn traded_today(&self, today: &Today) -> bool {
        match (self.traded_on.as_deref(), self.trade_date.as_deref()) {
            (Some(day), _) if !day.is_empty() => day == today.exchange,
            (_, Some(session)) if !session.is_empty() => today
                .last_exchange_day_of(session)
                .is_some_and(|last| today.exchange <= last),
            _ => false,
        }
    }

    /// What a leg holds now: signed quantity and average price.
    pub fn held(&self, contract: &Contract, today: &Today) -> (f64, f64) {
        if contract.ends_with_its_day() && !self.traded_today(today) {
            return (0.0, 0.0);
        }
        (self.quantity, self.average_price)
    }

    /// What the position book lists of a leg, signed, or `None` when that is
    /// not known. Of delivery shares it lists what the day traded: the rest
    /// are holdings.
    pub fn in_position(&self, contract: &Contract, today: &Today) -> Option<f64> {
        let (quantity, _) = self.held(contract, today);
        if !contract.becomes_a_holding() {
            return Some(quantity);
        }
        if !self.traded_today(today) {
            return Some(0.0);
        }
        self.session_start_quantity
            .map(|before| without_speck(quantity - before))
    }

    /// Whether nothing was held before the orders of this exchange day.
    /// `false` when that is not known.
    pub fn flat_overnight(&self, contract: &Contract, today: &Today) -> bool {
        if self.traded_today(today) {
            self.session_start_quantity == Some(0.0)
        } else {
            self.held(contract, today).0 == 0.0
        }
    }

    /// Whether the last fill was in the session that is running.
    pub fn traded_in_session(&self, today: &Today) -> bool {
        self.trade_date.as_deref() == Some(today.session.as_str())
    }

    /// What was realized in the session that is running. The stored value is
    /// reset by the next fill only, so an earlier session's reads 0.
    pub fn realized_today(&self, today: &Today) -> f64 {
        if self.traded_in_session(today) {
            self.today_realized_pnl
        } else {
            0.0
        }
    }

    /// Net `signed` more at `price` in.
    ///
    /// `known` is the share of it that traded at that price. The P&L of the
    /// rest is not known, so none is booked.
    pub fn book(
        &mut self,
        contract: &Contract,
        today: &Today,
        signed: f64,
        price: f64,
        known: f64,
    ) {
        let (quantity, average) = self.held(contract, today);
        if !self.traded_today(today) {
            self.session_start_quantity = Some(quantity);
        }
        self.traded_on = Some(today.exchange.clone());
        if !self.traded_in_session(today) {
            self.today_realized_pnl = 0.0;
            self.trade_date = Some(today.session.clone());
        }
        let realized;
        (self.quantity, self.average_price, realized) = net_fill(quantity, average, signed, price);
        self.realized_pnl += realized * known;
        self.today_realized_pnl += realized * known;
    }
}

/// A position after `signed` more at `price`: quantity, average price and
/// realized P&L. Adding averages in, reducing realizes against the average,
/// and a reversal starts the new side at the fill price.
pub fn net_fill(quantity: f64, average: f64, signed: f64, price: f64) -> (f64, f64, f64) {
    if quantity == 0.0 || (quantity > 0.0) == (signed > 0.0) {
        let total = quantity.abs() + signed.abs();
        let average = (average * quantity.abs() + price * signed.abs()) / total;
        return (quantity + signed, average, 0.0);
    }
    let closing = signed.abs().min(quantity.abs());
    let side = if quantity > 0.0 { 1.0 } else { -1.0 };
    let realized = closing * (price - average) * side;
    let left = without_speck(quantity + signed);
    if left == 0.0 {
        return (0.0, 0.0, realized);
    }
    let average = if signed.abs() > closing {
        price
    } else {
        average
    };
    (left, average, realized)
}

/// A difference of quantities, or 0 for what binary fractions leave of
/// 0.1 + 0.2 - 0.3.
pub fn without_speck(quantity: f64) -> f64 {
    if quantity.abs() < 1e-9 {
        0.0
    } else {
        quantity
    }
}

/// How much of an order's cumulative fill is not booked yet, and at what
/// price.
///
/// A price of 0 is one that is not known. A part booked without its price
/// counts at the average of the whole.
pub fn new_part(
    booked_quantity: f64,
    booked_notional: f64,
    filled_quantity: f64,
    average_price: f64,
) -> (f64, f64) {
    let new = without_speck(filled_quantity - booked_quantity).max(0.0);
    if average_price == 0.0 || new == 0.0 {
        return (new, average_price);
    }
    let before = if booked_notional == 0.0 {
        booked_quantity * average_price
    } else {
        booked_notional
    };
    (new, (filled_quantity * average_price - before) / new)
}

/// The one of two quantities nearer to 0, the first where they are equally
/// far.
pub fn nearer_to_zero(one: f64, other: f64) -> f64 {
    if other.abs() < one.abs() {
        other
    } else {
        one
    }
}

/// Quantities added up, without what binary fractions lose on the way
/// (Python's `sum`, which the web's figures come from).
pub fn total(quantities: impl IntoIterator<Item = f64>) -> f64 {
    let (mut sum, mut lost) = (0.0_f64, 0.0_f64);
    for x in quantities {
        let next = sum + x;
        lost += if sum.abs() >= x.abs() {
            (sum - next) + x
        } else {
            (x - next) + sum
        };
        sum = next;
    }
    // Of an endless sum nothing is lost that has a number.
    if lost.is_finite() {
        sum + lost
    } else {
        sum
    }
}
