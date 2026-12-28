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

impl<T> From<Vec<T>> for Proof<T> {
    /// A book that was read whole.
    fn from(rows: Vec<T>) -> Self {
        Self { rows, unread: &[] }
    }
}
