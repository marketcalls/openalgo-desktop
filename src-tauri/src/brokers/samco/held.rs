//! What the account holds at Samco, by its two position books.
//!
//! The DAY book, which the Positions page shows, leaves out what was carried
//! over from an earlier day; the NET book lists that (web
//! `_collect_open_positions`, which goes by the DAY book where both have the
//! position). Samco does not say whether DAY counts the carried part once the
//! contract is traded today, nor whether NET is that part as it was, what is
//! left of it, or all that is held. A size is therefore taken from the two
//! only where it is right whichever of these is true ([`size`]).

use super::orders::{get_order_book, position_book};
use super::SamcoBroker;
use crate::brokers::common::mapping::Product;
use crate::brokers::common::position_read::{unread_unless, Held};
use crate::brokers::types::{AuthToken, Order, Position};
use crate::error::Result;

/// What the two books settle of one position.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Size {
    /// This is held (0: nothing). When both books have the same size, DAY can
    /// be today's part and NET the carried one, and twice as much is held:
    /// only a look at an account with such a position can tell.
    Held(i32),
    /// This much is held for certain, and there may be more.
    AtLeast(i32),
    /// Only the NET book has it: this is held if it was not traded today.
    IfUntraded(i32),
    /// The books do not say.
    Unknown,
}

/// The size of a position that the books state as `day` and `net`, signed
/// (none: no row). `carried`: one of the rows states a part carried over.
fn size(day: Option<i32>, net: Option<i32>, carried: bool) -> Size {
    let (d, n) = (day.unwrap_or(0), net.unwrap_or(0));
    if d == n {
        Size::Held(d)
    } else if d != 0 && d.signum() == n.signum() {
        let day_is_smaller = d.unsigned_abs() < n.unsigned_abs();
        Size::AtLeast(if day_is_smaller { d } else { n })
    } else if n == 0 && !carried {
        // All of it is of today, and NET lists what was carried over.
        Size::Held(d)
    } else if day.is_none() {
        Size::IfUntraded(n)
    } else {
        // Carried over and sold today, it can be a short position in the DAY
        // book and gone from the NET book: an exit would buy it back.
        Size::Unknown
    }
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
    let mut if_untraded = Vec::new();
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
            Size::IfUntraded(_) => if_untraded.extend(n),
            Size::Unknown => held.unknown.extend(d),
        }
    }
    if if_untraded.is_empty() {
        return Ok(held);
    }
    let orders = get_order_book(b, auth).await;
    if let Err(e) = &orders {
        tracing::warn!("Samco order book failed: {}", e.code());
    }
    for p in if_untraded {
        let of_it =
            |o: &Order| o.symbol == p.symbol && o.exchange == p.exchange && o.product == p.product;
        let traded = |o: &Order| o.filled_quantity > 0 && of_it(o);
        if orders.as_ref().is_ok_and(|o| !o.iter().any(traded)) {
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

    /// What is left of `carried` once `today` was traded against it.
    fn left(carried: i32, today: i32) -> i32 {
        if carried.signum() == -today.signum() {
            carried.signum() * (carried.abs() - today.abs()).max(0)
        } else {
            carried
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

    /// For every pair of a carried part and today's trades, and every meaning
    /// Samco's books can have: an exit of the size taken from them is never
    /// larger than what is held nor on the wrong side, nothing that is held
    /// counts as closed, and a position of today alone is known whole.
    #[test]
    fn a_size_is_right_whatever_the_two_books_mean() {
        let mut states = 0;
        for (carried, today) in (-4..=4).flat_map(|c| (-6..=6).map(move |t| (c, t))) {
            let held = carried + today;
            let meanings = [today, held]
                .into_iter()
                .flat_map(|day| [carried, left(carried, today), held].map(|net| (day, net)));
            for (day, net) in meanings {
                states += 1;
                let pairs = rows(day).into_iter();
                for (d, n) in pairs.flat_map(|d| rows(net).into_iter().map(move |n| (d, n))) {
                    let said = size(d, n, carried != 0);
                    let what = format!("carried {carried}, today {today}: {d:?} {n:?} {said:?}");
                    if carried == 0 {
                        assert_eq!(said, Size::Held(held), "{what}");
                    }
                    let taken = match said {
                        Size::Held(q) | Size::AtLeast(q) => q,
                        Size::IfUntraded(q) if today == 0 => q,
                        Size::IfUntraded(_) | Size::Unknown => continue,
                    };
                    if taken == 0 {
                        assert_eq!(held, 0, "{what}");
                    } else {
                        assert_eq!(taken.signum(), held.signum(), "{what}");
                        assert!(taken.abs() <= held.abs(), "{what}");
                    }
                }
            }
        }
        assert_eq!(states, 702);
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
            (None, Some(75), true, Size::IfUntraded(75)),
            (Some(-75), None, true, Size::Unknown),
            (Some(-75), Some(75), false, Size::Unknown),
            (Some(0), Some(75), false, Size::Unknown),
        ] {
            assert_eq!(size(day, net, carried), says, "{day:?} {net:?} {carried}");
        }
    }
}
