//! Order-book rows with the tag they were placed with, for finding an order
//! whose answer was lost.

use super::Order;

/// An order-book row with the client tag it was placed with, when the
/// broker carries one (never serialised: the books keep the web's keys).
#[derive(Debug, Clone, PartialEq)]
pub struct TaggedOrder {
    pub order: Order,
    pub client_tag: Option<String>,
    pub standing: Standing,
}

impl TaggedOrder {
    /// A row whose order the reader works out from the tag and the row.
    pub fn unjudged(order: Order, client_tag: Option<String>) -> Self {
        Self {
            order,
            client_tag,
            standing: Standing::Unjudged,
        }
    }
}

/// Whose order a book row is, as far as its adapter knows, for finding an
/// order whose answer was lost. Only the XTS family judges its rows
/// (`families::xts::lost_orders`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Standing {
    /// The adapter does not say.
    #[default]
    Unjudged,
    /// The order sent with the row's `client_tag`.
    Tied(TiedBy),
    /// Certainly none of the orders whose answer was lost.
    Another,
    /// It may be one of them, and it may not: never taken for it, and no
    /// proof that the order is not there.
    Unclear,
}

/// How a book row was found to be an order whose answer was lost.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TiedBy {
    Tag,
    Details,
}

impl std::fmt::Display for TiedBy {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            TiedBy::Tag => "the tag it was sent with",
            TiedBy::Details => "its details, as the book shows no tag",
        })
    }
}
