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
    /// The broker refused the last cancel or change of this order and shows
    /// that as the order's status, which reads as rejected (as on the web).
    /// The order itself works on.
    pub still_working: bool,
}

impl TaggedOrder {
    /// A row whose order the reader works out from the tag and the row.
    pub fn unjudged(order: Order, client_tag: Option<String>) -> Self {
        Self {
            order,
            client_tag,
            standing: Standing::Unjudged,
            still_working: false,
        }
    }

    /// A row of a broker that shows a refused cancel or change as the
    /// order's status: `shown` is the broker's own word for it.
    pub fn shown_as(order: Order, shown: &str) -> Self {
        Self {
            still_working: is_refused_change(shown),
            ..Self::unjudged(order, None)
        }
    }

    /// The status by which the order is followed: the row's own, except for
    /// an order that works on behind a refused cancel or change.
    pub fn followed_status(&self) -> &str {
        let o = &self.order;
        match self.still_working {
            false => &o.status,
            true => working_status(o.quantity.into(), o.filled_quantity.into()),
        }
    }
}

/// The status of an order that works on behind a refused cancel or change,
/// told by what was filled.
pub(crate) fn working_status(quantity: i64, filled: i64) -> &'static str {
    if quantity > 0 && filled >= quantity {
        "complete"
    } else {
        "open"
    }
}

/// Whether a broker's status says that a cancel or a change was refused
/// ("CANCEL_REJECTED", "Modification Rejected By Exch"), and not the order:
/// "Rejected By 5P" and "BRACKET_ORDER_REJECTED" are the order's own end.
pub(crate) fn is_refused_change(shown: &str) -> bool {
    let shown = shown.to_ascii_lowercase();
    shown.contains("reject")
        && shown.split(|c: char| !c.is_ascii_alphabetic()).any(|word| {
            word.starts_with("modif") || matches!(word, "cancel" | "cancellation" | "cancelation")
        })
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
