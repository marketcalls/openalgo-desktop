//! The order book and the trade book as proof of which orders are at the
//! broker.

/// The rows of a book, and the exchanges whose part of it the broker did not
/// return this time: a row that is missing there may be at the broker all the
/// same. A detail that a row's broker did not give is empty in it, where the
/// book that is shown names the web's default. Never on the wire.
#[derive(Debug, Clone, PartialEq)]
pub struct Proof<T> {
    pub rows: Vec<T>,
    pub unread: &'static [&'static str],
}

impl<T> Proof<T> {
    /// The rows of a book that has these `exchanges`, read `whole` or not.
    pub fn read(rows: Vec<T>, whole: bool, exchanges: &'static [&'static str]) -> Self {
        let unread: &[_] = if whole { &[] } else { exchanges };
        Self { rows, unread }
    }

    /// The same book, each row as `row` reads it.
    pub fn map<U>(self, row: impl FnMut(T) -> U) -> Proof<U> {
        Proof {
            rows: self.rows.into_iter().map(row).collect(),
            unread: self.unread,
        }
    }
}

impl<T> From<Vec<T>> for Proof<T> {
    /// A book that was read whole.
    fn from(rows: Vec<T>) -> Self {
        Self { rows, unread: &[] }
    }
}
