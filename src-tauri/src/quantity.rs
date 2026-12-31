//! A size: whole units on an Indian exchange, and on a crypto one a number
//! that can be a fraction of a coin (web `database/sandbox_types.py`,
//! openalgo#2908).
//!
//! Held as an exact decimal, so that 0.06 less 0.05 less 0.01 is nothing, and
//! written out as a number: an integer when it is whole, else a float. The
//! sandbox trades in these. A live size is whole units everywhere but in the
//! broker's own exact order (`CryptoQuantity`), and converts from its `i64`.

use crate::sandbox::types::{float, CRYPTO};
use rusqlite::types::{FromSql, FromSqlError, FromSqlResult, ToSql, ToSqlOutput, ValueRef};
use rust_decimal::prelude::ToPrimitive;
use rust_decimal::Decimal;
use serde::{Serialize, Serializer};
use serde_json::Value;
use std::cmp::Ordering;
use std::fmt;
use std::iter::Sum;
use std::ops::{Add, AddAssign, Neg, Sub};

/// The digits of a size. SQLite holds a fraction as a double, which is exact
/// to this many.
pub(crate) const DIGITS: usize = 15;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Quantity(Decimal);

impl Quantity {
    pub const ZERO: Self = Self(Decimal::ZERO);

    /// The size `value` gives, as a number or as text; `None` when it is not
    /// a finite number of at most [`DIGITS`] digits.
    pub fn read(value: &Value) -> Option<Self> {
        match value {
            Value::Number(number) => match number.as_i64() {
                Some(whole) => Self::checked(whole.into()),
                None => Self::of_float(number.as_f64()?),
            },
            Value::String(text) => Self::checked(decimal(text.trim())?),
            _ => None,
        }
    }

    /// The size under `key` of a request; one that is not there is 0.
    pub(crate) fn field(request: &Value, key: &str) -> Option<Self> {
        match request.get(key) {
            None | Some(Value::Null) => Some(Self::ZERO),
            Some(value) => Self::read(value),
        }
    }

    /// A float is good to 15 digits: 57 lots of 0.01 arrive as
    /// 0.5700000000000001.
    fn of_float(number: f64) -> Option<Self> {
        Self::checked(decimal(&format!("{:.*e}", DIGITS - 1, number))?)
    }

    fn checked(number: Decimal) -> Option<Self> {
        let number = number.normalize();
        let digits = number.mantissa().unsigned_abs().to_string().len();
        let below = Decimal::from(10_i64.pow(DIGITS as u32));
        (digits <= DIGITS && number.abs() < below).then_some(Self(number))
    }

    pub fn abs(self) -> Self {
        Self(self.0.abs())
    }

    /// -1, 0 or 1.
    pub fn signum(self) -> i64 {
        match self.0.cmp(&Decimal::ZERO) {
            Ordering::Less => -1,
            Ordering::Equal => 0,
            Ordering::Greater => 1,
        }
    }

    /// Its whole part, for what counts whole units only.
    pub fn whole(self) -> i64 {
        self.0.trunc().to_i64().unwrap_or(0)
    }

    pub fn as_f64(self) -> f64 {
        float(self.0)
    }

    /// Whether it is a multiple of the lot. In floats, 3 % 0.01 is not zero.
    pub fn is_whole_lots(self, lot: Decimal) -> bool {
        self.0.checked_rem(lot).is_some_and(|rest| rest.is_zero())
    }

    fn as_whole(self) -> Option<i64> {
        self.0.fract().is_zero().then(|| self.0.to_i64()).flatten()
    }
}

fn decimal(text: &str) -> Option<Decimal> {
    text.parse::<Decimal>()
        .or_else(|_| Decimal::from_scientific(text))
        .ok()
}

/// What a size on `exchange` has to be, for the trader whose order was
/// refused for having none.
pub(crate) fn quantity_rule(exchange: &str) -> String {
    let kind = if exchange == CRYPTO {
        "number"
    } else {
        "whole number"
    };
    format!("Quantity must be a {kind} above zero with at most {DIGITS} digits")
}

/// The size `value` in an answer of the sandbox (its `mode` is "analyze"),
/// which keeps a fraction (web `quantity_read`). `None` for a live answer,
/// whose reader counts whole units.
pub(crate) fn sandbox_size(value: &Value, answer: &Value) -> Option<Quantity> {
    let sandbox = answer.get("mode").and_then(Value::as_str) == Some("analyze");
    sandbox.then(|| Quantity::read(value)).flatten()
}

impl From<i64> for Quantity {
    fn from(units: i64) -> Self {
        Self(units.into())
    }
}

impl From<Quantity> for Decimal {
    fn from(quantity: Quantity) -> Self {
        quantity.0
    }
}

impl PartialEq<i64> for Quantity {
    fn eq(&self, units: &i64) -> bool {
        self.0 == Decimal::from(*units)
    }
}

impl PartialOrd<i64> for Quantity {
    fn partial_cmp(&self, units: &i64) -> Option<Ordering> {
        self.0.partial_cmp(&Decimal::from(*units))
    }
}

impl Add for Quantity {
    type Output = Self;
    fn add(self, other: Self) -> Self {
        Self(self.0 + other.0)
    }
}

impl AddAssign for Quantity {
    fn add_assign(&mut self, other: Self) {
        self.0 += other.0;
    }
}

impl Sub for Quantity {
    type Output = Self;
    fn sub(self, other: Self) -> Self {
        Self(self.0 - other.0)
    }
}

impl Neg for Quantity {
    type Output = Self;
    fn neg(self) -> Self {
        Self(-self.0)
    }
}

impl Sum for Quantity {
    fn sum<I: Iterator<Item = Self>>(sizes: I) -> Self {
        sizes.fold(Self::ZERO, Add::add)
    }
}

impl fmt::Display for Quantity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.0.normalize(), f)
    }
}

impl Serialize for Quantity {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self.as_whole() {
            Some(units) => serializer.serialize_i64(units),
            None => serializer.serialize_f64(self.as_f64()),
        }
    }
}

impl ToSql for Quantity {
    fn to_sql(&self) -> rusqlite::Result<ToSqlOutput<'_>> {
        Ok(match self.as_whole() {
            Some(units) => units.into(),
            None => self.as_f64().into(),
        })
    }
}

/// The columns are declared INTEGER, where SQLite keeps a fraction as the
/// double it is given.
impl FromSql for Quantity {
    fn column_result(value: ValueRef<'_>) -> FromSqlResult<Self> {
        match value {
            ValueRef::Integer(units) => Ok(units.into()),
            ValueRef::Real(number) => Self::of_float(number).ok_or(FromSqlError::InvalidType),
            _ => Err(FromSqlError::InvalidType),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_decimal_macros::dec;
    use serde_json::json;

    fn size(value: Value) -> Quantity {
        Quantity::read(&value).unwrap()
    }

    /// Web test_what_is_no_quantity_is_refused_in_plain_words_by_every_order,
    /// the readings of it.
    #[test]
    fn what_is_no_size_is_not_read_as_one() {
        for value in [
            json!("nan"),
            json!("inf"),
            json!("-inf"),
            json!("some"),
            json!(""),
            json!("1e30"),
            json!(1e30),
            json!(1_000_000_000_000_000_i64),
            json!("1e999999999"),
            json!("0.1234567890123456"),
            json!(null),
            json!(true),
        ] {
            assert_eq!(Quantity::read(&value), None, "{value}");
        }
        for (value, read) in [
            (json!(0.01), dec!(0.01)),
            (json!("0.57"), dec!(0.57)),
            (json!("5.0"), dec!(5)),
            (json!(-3), dec!(-3)),
            (json!(0), dec!(0)),
            (json!(999_999_999_999_999_i64), dec!(999999999999999)),
            (json!("1e-7"), dec!(0.0000001)),
        ] {
            assert_eq!(Decimal::from(size(value.clone())), read, "{value}");
        }
    }

    /// Web test_lots_multiplied_out_by_a_chart_are_the_lots_it_meant and the
    /// multiples of test_a_multiple_of_the_lot_is_ordered_as_given
    #[test]
    fn lots_are_counted_exactly() {
        for lots in [3, 35, 57, 1131] {
            let multiplied = f64::from(lots) * 0.01;
            let exact = Decimal::from(lots) * dec!(0.01);
            assert_eq!(Decimal::from(size(json!(multiplied))), exact);
            assert!(size(json!(multiplied)).is_whole_lots(dec!(0.01)), "{lots}");
        }
        assert!(size(json!(3)).is_whole_lots(dec!(0.01)));
        assert!(size(json!(0.007)).is_whole_lots(dec!(0.001)));
        assert!(!size(json!(0.015)).is_whole_lots(dec!(0.01)));
        assert!(!size(json!(0.5)).is_whole_lots(dec!(1)));
        assert!(!size(json!(1)).is_whole_lots(dec!(0)));
    }

    #[test]
    fn sums_are_exact_and_a_whole_size_is_an_integer() {
        let left = size(json!(0.06)) - size(json!(0.05)) - size(json!(0.01));
        assert_eq!(left, 0);
        assert_eq!(serde_json::to_string(&left).unwrap(), "0");
        let whole = size(json!(0.5)) + size(json!(0.5));
        assert_eq!(serde_json::to_string(&whole).unwrap(), "1");
        assert_eq!(whole.to_string(), "1");
        let part = -size(json!(0.25));
        assert_eq!(serde_json::to_string(&part).unwrap(), "-0.25");
        assert_eq!((part.signum(), part.abs()), (-1, size(json!(0.25))));
        assert_eq!(size(json!(2.9)).whole(), 2);
        assert_eq!(size(json!(-2.9)).whole(), -2);
    }

    /// Web test_a_quantity_the_database_would_change_is_refused_rather_than_stored
    #[test]
    fn the_database_gives_a_size_back_as_it_was() {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        conn.execute_batch("CREATE TABLE t (quantity INTEGER NOT NULL)")
            .unwrap();
        for (value, kind) in [
            (json!(65), "integer"),
            (json!(-0.01), "real"),
            (json!("123456.123456789"), "real"),
            (json!("0.123456789012345"), "real"),
        ] {
            let kept = size(value);
            conn.execute("DELETE FROM t", []).unwrap();
            conn.execute("INSERT INTO t VALUES (?1)", [kept]).unwrap();
            let read: (Quantity, String, bool) = conn
                .query_row(
                    "SELECT quantity, typeof(quantity), quantity = ?1 FROM t",
                    [kept],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .unwrap();
            assert_eq!(read, (kept, kind.to_string(), true));
        }
    }

    /// Web test_a_live_quantity_is_still_cut_to_a_whole_number: a live answer
    /// is left to its reader.
    #[test]
    fn only_a_sandbox_answer_gives_a_fraction() {
        let sandbox = json!({"mode": "analyze"});
        let read = |value: Value, answer: &Value| sandbox_size(&value, answer);
        assert_eq!(read(json!(0.5), &sandbox), Some(size(json!(0.5))));
        assert_eq!(read(json!("10"), &sandbox), Some(10.into()));
        assert_eq!(read(json!("many"), &sandbox), None);
        for live in [json!({"mode": "live"}), json!({})] {
            assert_eq!(read(json!(0.5), &live), None);
        }
    }
}
