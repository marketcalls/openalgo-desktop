//! How much of its order a trade-book row says has traded.

use rust_decimal::prelude::ToPrimitive;
use rust_decimal::Decimal;

/// What one trade-book row proves of its order. The `quantity` beside it is
/// what the web shows, and at some brokers that is the whole order's on every
/// row (web #2480, #2504), so it proves nothing. Never on the wire.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Traded {
    /// What this row alone traded: the rows of an order add up.
    Fill(i64),
    /// What this row alone traded, or all that its order has by then. The
    /// broker does not say which, so the rows are not added up.
    SoFar(i64),
    /// The row does not say, or not in words that are known.
    #[default]
    NotTold,
}

impl Traded {
    pub fn fill(quantity: i64) -> Self {
        Self::told(quantity, Self::Fill)
    }

    /// A fill of a crypto venue, which may be a part of one: that proves
    /// nothing of an order counted in whole numbers.
    pub fn fill_of(size: Decimal) -> Self {
        let whole = Some(size).filter(|size| size.fract().is_zero());
        Self::fill(whole.and_then(|size| size.to_i64()).unwrap_or(0))
    }

    pub fn so_far(quantity: i64) -> Self {
        Self::told(quantity, Self::SoFar)
    }

    /// Nothing traded is no trade: a missing or unreadable number reads as 0.
    fn told(quantity: i64, how: fn(i64) -> Self) -> Self {
        if quantity > 0 {
            how(quantity)
        } else {
            Self::NotTold
        }
    }
}
