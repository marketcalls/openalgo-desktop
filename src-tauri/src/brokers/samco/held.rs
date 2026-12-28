//! What the account holds at Samco, by its two position books.
//!
//! The DAY book, which the Positions page shows, leaves out what was carried
//! over from an earlier day; the NET book lists that (web
//! `_collect_open_positions`, which goes by the DAY book where both have the
//! position). Samco does not say whether DAY counts the carried part once the
//! contract is traded today, nor whether NET is that part as it was, what is
//! left of it, or all that is held. A size is therefore taken from the two
//! only where it is never more than what is held, whichever of these is true
//! ([`size`]).

use super::mapping::{oa_symbol, text};
use super::orders::{orders_today, position_book};
use super::SamcoBroker;
use crate::brokers::common::book_read;
use crate::brokers::common::mapping::Product;
use crate::brokers::common::position_read::{unread_unless, Held};
use crate::brokers::types::{AuthToken, Position};
use crate::error::Result;
use serde_json::Value;

/// What the two books settle of one position.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Size {
    /// This is held (0: nothing). When both books have the same size, DAY can
    /// be today's part and NET the carried one, and twice as much is held:
    /// only a look at an account with such a position can tell.
    Held(i32),
    /// This much is held for certain, and there may be more.
    AtLeast(i32),
    /// The books come to this, and it is so when today's orders agree
    /// ([`Traded::agrees`]).
    IfOrdersAgree(i32),
    /// The books do not say.
    Unknown,
}

/// The size of a position that the books state as `day` and `net`, signed
/// (none: no row). `carried`: one of the rows states a part carried over.
fn size(day: Option<i32>, net: Option<i32>, carried: bool) -> Size {
    let (d, n) = (day.unwrap_or(0), net.unwrap_or(0));
    if d == n && (d != 0 || !carried) {
        Size::Held(d)
    } else if d == n {
        Size::IfOrdersAgree(0)
    } else if d != 0 && d.signum() == n.signum() {
        let day_is_smaller = d.unsigned_abs() < n.unsigned_abs();
        Size::AtLeast(if day_is_smaller { d } else { n })
    } else if n == 0 && !carried {
        // All of it is of today, and NET lists what was carried over.
        Size::Held(d)
    } else if day.is_none() {
        Size::IfOrdersAgree(n)
    } else {
        // Carried over and sold today, it can be a short position in the DAY
        // book and gone from the NET book: an exit would buy it back.
        Size::Unknown
    }
}

/// What today's orders bought and sold of one position.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Traded {
    bought: i64,
    sold: i64,
}

impl Traded {
    /// What `orders`, the rows of today's order book, say of `p`. None when a
    /// row of it does not say how much of the order filled.
    fn of(p: &Position, orders: &[Value], b: &SamcoBroker) -> Option<Self> {
        let of_it = |o: &&Value| {
            let (symbol, exchange) = (field(o, "tradingSymbol"), field(o, "exchange"));
            let (symbol, exchange) = oa_symbol(b.resolver(), &symbol, &exchange);
            symbol == p.symbol && exchange == p.exchange && field(o, "productCode") == p.product
        };
        let mut traded = Self::default();
        for o in orders.iter().filter(of_it) {
            let filled = book_read::quantity(o, "filledQuantity")?;
            match field(o, "transactionType").as_str() {
                "BUY" => traded.bought += filled,
                "SELL" => traded.sold += filled,
                _ if filled == 0 => {}
                _ => return None,
            }
        }
        Some(traded)
    }

    /// Whether the size `quantity` the books come to can be taken. What only
    /// the NET book lists was carried over, and is held while nothing of it
    /// was traded. A position both books have nothing of is closed, unless it
    /// was sold and bought again: the DAY book can hold today's trades only,
    /// and the NET book what every sale left of the carried part, while all of
    /// it is held.
    fn agrees(self, quantity: i32) -> bool {
        let untouched = self == Self::default();
        untouched || (quantity == 0 && self.bought != self.sold)
    }
}

fn field(row: &Value, key: &str) -> String {
    text(row.get(key))
}

fn same_position(a: &Position, b: &Position) -> bool {
    a.symbol == b.symbol && a.exchange == b.exchange && a.product == b.product
}

/// Delivery shares of an earlier day are holdings: the DAY book alone says
/// what is open of them.
fn is_delivery(p: &Position) -> bool {
    p.product == Product::Cnc.as_str()
}

/// What the account holds, for the checks before an order or an exit.
pub(super) async fn positions(b: &SamcoBroker, auth: &AuthToken) -> Result<Held> {
    let (day, net) = tokio::join!(position_book(b, auth, "DAY"), position_book(b, auth, "NET"));
    let (mut day, day_read) = day?;
    let (mut net, net_read) = net.unwrap_or_else(|e| {
        tracing::warn!("Samco NET positions failed: {}", e.code());
        (Vec::new(), false)
    });
    if !(day_read && net_read) {
        // Nothing to hold a position against of which a part was carried over.
        day.retain(|d| d.overnight_quantity == 0);
        return Ok(Held {
            positions: day,
            unread: unread_unless(false),
            ..Held::default()
        });
    }
    net.retain(|n| !is_delivery(n));
    let (delivery, day): (Vec<_>, Vec<_>) = day.into_iter().partition(is_delivery);
    let mut held = Held {
        positions: delivery,
        ..Held::default()
    };
    let mut stated: Vec<(Option<Position>, Option<Position>)> = Vec::new();
    for d in day {
        let at = net.iter().position(|n| same_position(&d, n));
        stated.push((Some(d), at.map(|at| net.remove(at))));
    }
    stated.extend(net.into_iter().map(|n| (None, Some(n))));
    let mut if_orders_agree = Vec::new();
    for (d, n) in stated {
        let quantity = |p: &Option<Position>| p.as_ref().map(|p| p.quantity);
        let states_carried = |p: &Position| p.overnight_quantity != 0;
        let carried = [&d, &n].into_iter().flatten().any(states_carried);
        match size(quantity(&d), quantity(&n), carried) {
            Size::Held(_) => held.positions.extend(d),
            Size::AtLeast(least) => {
                let mut rows = [d, n].into_iter().flatten();
                held.at_least.extend(rows.find(|p| p.quantity == least));
            }
            Size::IfOrdersAgree(_) => if_orders_agree.extend(d.or(n)),
            Size::Unknown => held.unknown.extend(d),
        }
    }
    if if_orders_agree.is_empty() {
        return Ok(held);
    }
    let orders = orders_today(b, auth).await;
    for p in if_orders_agree {
        let traded = orders.as_ref().and_then(|o| Traded::of(&p, o, b));
        if traded.is_some_and(|t| t.agrees(p.quantity)) {
            held.positions.push(p);
        } else {
            held.unknown.push(p);
        }
    }
    Ok(held)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What is left of `carried` after `trades`, one after another: a trade
    /// against it takes from it, and none gives it back.
    fn left(carried: i32, trades: &[i32]) -> i32 {
        trades.iter().fold(carried, |left, trade| {
            let then = left + trade;
            if left.signum() != -trade.signum() {
                left
            } else if then.signum() == left.signum() {
                then
            } else {
                0
            }
        })
    }

    /// What the order book says of `trades`.
    fn orders(trades: &[i32]) -> Traded {
        let of = |side: i32| {
            trades
                .iter()
                .map(|t| i64::from((t * side).max(0)))
                .sum::<i64>()
        };
        Traded {
            bought: of(1),
            sold: of(-1),
        }
    }

    /// The rows a book can have for `quantity`: a position with nothing open
    /// is listed at 0 or not at all.
    fn rows(quantity: i32) -> Vec<Option<i32>> {
        match quantity {
            0 => vec![None, Some(0)],
            q => vec![Some(q)],
        }
    }

    /// For every part carried over, every three trades of the day in their
    /// order, and every meaning Samco's books can have: an exit of the size
    /// taken from them is never larger than what is held nor on the wrong
    /// side, nothing that is held counts as closed, and a position of today
    /// alone is known whole. (A position in neither book has no size to look
    /// at: nothing is sent for it, and its stop stays.)
    #[test]
    fn a_size_is_right_whatever_the_two_books_mean() {
        let some = || -3..=3;
        let trades =
            || some().flat_map(move |a| some().flat_map(move |b| some().map(move |c| [a, b, c])));
        let mut looked_at = 0;
        for (carried, trades) in some().flat_map(|c| trades().map(move |t| (c, t))) {
            let today: i32 = trades.iter().sum();
            let held = carried + today;
            let day = [today, held, held - left(carried, &trades)];
            let net = [
                carried,
                left(carried, &trades),
                left(carried, &[today]),
                held,
            ];
            let books = day.into_iter().flat_map(rows);
            let books = books.flat_map(|d| net.into_iter().flat_map(rows).map(move |n| (d, n)));
            for (d, n) in books.filter(|(d, n)| d.is_some() || n.is_some()) {
                looked_at += 1;
                let said = size(d, n, carried != 0);
                let what = format!("carried {carried}, today {trades:?}: {d:?} {n:?} {said:?}");
                if carried == 0 {
                    assert_eq!(said, Size::Held(held), "{what}");
                }
                let taken = match said {
                    Size::Held(q) | Size::AtLeast(q) => q,
                    Size::IfOrdersAgree(q) if orders(&trades).agrees(q) => q,
                    Size::IfOrdersAgree(_) | Size::Unknown => continue,
                };
                if taken == 0 {
                    assert_eq!(held, 0, "{what}");
                } else {
                    assert_eq!(taken.signum(), held.signum(), "{what}");
                    assert!(taken.abs() <= held.abs(), "{what}");
                }
            }
        }
        assert_eq!(looked_at, 41_806);
    }

    /// The rule, case by case.
    #[test]
    fn the_two_books_settle_a_size_or_do_not() {
        for (day, net, carried, says) in [
            (Some(75), Some(75), false, Size::Held(75)),
            (Some(75), Some(150), false, Size::AtLeast(75)),
            (Some(-150), Some(-75), true, Size::AtLeast(-75)),
            (Some(75), None, false, Size::Held(75)),
            (Some(75), Some(0), false, Size::Held(75)),
            (None, Some(75), true, Size::IfOrdersAgree(75)),
            (Some(0), Some(0), false, Size::Held(0)),
            (Some(0), None, true, Size::IfOrdersAgree(0)),
            (Some(-75), None, true, Size::Unknown),
            (Some(-75), Some(75), false, Size::Unknown),
            (Some(0), Some(75), false, Size::Unknown),
        ] {
            assert_eq!(size(day, net, carried), says, "{day:?} {net:?} {carried}");
        }
    }
}
