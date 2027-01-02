//! What a trader has to know before they trust a result: what was assumed, what
//! could not have been traded like that, and what is missing. They stand on the
//! card as well as in what the model is told.

use super::costs::Costs;
use super::figures::{day, Figures};
use super::job::Read;
use super::order::Order;
use super::result::Done;

/// The most that are said, and the most characters of one (the web's
/// `WARNINGS_SHOWN`).
pub const MOST: usize = 8;
pub const MOST_CHARS: usize = 400;

/// Everything there is to say of a run, what matters most first.
pub fn of(
    order: &Order,
    done: &Done,
    read: &Read,
    costs: &Costs,
    found: &Figures,
    benchmark: Option<String>,
) -> Vec<String> {
    let mut notes: Vec<String> = [
        began_cold(done),
        sold_short_overnight(order, done),
        held_overnight(order, done),
        beyond_its_capital(found, done),
        not_in_lots(order, done),
        stood_in(done),
        filled_at_the_close(done),
        open_at_the_end(done),
        uncharged(order, done, costs),
    ]
    .into_iter()
    .flatten()
    .collect();
    notes.extend(missing(read));
    notes.extend(benchmark);
    notes.truncate(MOST);
    for note in &mut notes {
        if let Some((cut, _)) = note.char_indices().nth(MOST_CHARS) {
            note.truncate(cut);
        }
    }
    notes
}

fn trades(n: usize) -> String {
    match n {
        1 => "1 trade was".into(),
        n => format!("{} trades were", n),
    }
}

fn began_cold(done: &Done) -> Option<String> {
    (!done.warm).then(|| {
        "It began with no earlier bars, because the strategy has no \"Trade from\" input: its indicators were not ready at the start, and its first trades may differ from what a chart with more bars shows.".into()
    })
}

/// How many closed trades `is` holds for that were carried past a day.
fn carried(done: &Done, is: impl Fn(bool) -> bool) -> usize {
    done.trades
        .iter()
        .filter(|trade| is(trade.is_long()))
        .filter(|trade| match trade.closed() {
            Some(closed) => day(closed) != day(trade.opened()),
            None => true,
        })
        .count()
}

fn sold_short_overnight(order: &Order, done: &Done) -> Option<String> {
    if !matches!(order.exchange.as_str(), "NSE" | "BSE") {
        return None;
    }
    let n = carried(done, |long| !long);
    (n > 0).then(|| {
        format!(
            "{} short and carried past the day. Shares cannot be sold short overnight in the cash market, so this could not have been traded.",
            trades(n)
        )
    })
}

fn held_overnight(order: &Order, done: &Done) -> Option<String> {
    if !order.is_intraday() || done.declared.product != "intraday" {
        return None;
    }
    let n = carried(done, |_| true);
    (n > 0).then(|| {
        format!(
            "{} held past the day, although the strategy is declared intraday. A broker closes an intraday position the same day; they are charged as delivery here.",
            trades(n)
        )
    })
}

fn beyond_its_capital(found: &Figures, done: &Done) -> Option<String> {
    let first = found.curve.first()?.at;
    let most = done
        .equity
        .iter()
        .filter(|point| point.0 >= first && point.1 > 0.0)
        .map(|point| point.2.abs() / point.1)
        .fold(0.0, f64::max);
    (most > 1.005).then(|| {
        format!(
            "It held up to {:.1} times what the account was worth. That needs margin, which is not checked here.",
            most
        )
    })
}

fn not_in_lots(order: &Order, done: &Done) -> Option<String> {
    if done.lot <= 1.0 || matches!(order.exchange.as_str(), "NSE" | "BSE") {
        return None;
    }
    let parts = |units: f64| {
        (units / done.lot)
            .fract()
            .min(1.0 - (units / done.lot).fract())
    };
    let n = done
        .trades
        .iter()
        .filter(|trade| parts(trade.units()) > 1e-9)
        .count();
    (n > 0).then(|| {
        format!(
            "{} not in whole lots of {}, so an exchange would have refused the orders.",
            trades(n),
            done.lot
        )
    })
}

fn stood_in(done: &Done) -> Option<String> {
    done.assumed.then(|| {
        "The tick size or the lot size of this instrument is not known to OpenAlgo, so a usual one stood in. Download the master contract and run it again.".into()
    })
}

fn filled_at_the_close(done: &Done) -> Option<String> {
    (done.declared.fill_on == "close").then(|| {
        "Its orders fill at the close of the bar that decided them, which is hard to get in the market. The default, the next bar's open, is the fairer test.".into()
    })
}

fn open_at_the_end(done: &Done) -> Option<String> {
    let n = done
        .trades
        .iter()
        .filter(|one| one.closed().is_none())
        .count();
    (n > 0).then(|| {
        format!(
            "{} still open at the end. What it is worth at the last close is in the end equity and the return, and not in the net profit or the win rate.",
            trades(n)
        )
    })
}

fn uncharged(order: &Order, done: &Done, costs: &Costs) -> Option<String> {
    if done.trades.is_empty() {
        return Some("It made no trade in this period.".into());
    }
    if done.own_charges {
        return Some(
            "The charges are the commission the strategy declares, not OpenAlgo's rate card."
                .into(),
        );
    }
    if costs.card.is_some() {
        return None;
    }
    Some(match order.charges {
        true => "No charges are taken: this instrument is not traded itself, so there is no rate for it. Its future or option would cost brokerage and taxes.".into(),
        false => "No charges are taken, as asked. Brokerage and taxes would make the result worse.".into(),
    })
}

fn missing(read: &Read) -> Option<String> {
    if read.gaps.is_empty() {
        return None;
    }
    let named: Vec<String> = read
        .gaps
        .iter()
        .map(|(from, to)| format!("{} to {}", from, to))
        .collect();
    Some(format!(
        "There are no bars in a part of the period ({}). Nothing was filled in, so no trade was made there.",
        named.join(", ")
    ))
}
