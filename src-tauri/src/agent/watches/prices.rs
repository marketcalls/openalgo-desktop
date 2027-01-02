//! The prices that are watched for, judged in memory as they come.
//!
//! Every price of a watched instrument is judged, in the order it came, and
//! the first one that meets a watch is the one it tells of. Nothing here
//! waits: what was met is left in a list for
//! [`super::follower`] to store, and stays there until it is. So a slow
//! database delays the answer and never loses the price.

use super::level::Level;
use super::store::{Saw, Target, Watch};
use crate::strategy::tick_feed::Key;
use parking_lot::Mutex;
use std::collections::HashMap;
use std::time::Duration;
use tokio::sync::Notify;
use tokio::time::Instant;

/// An instrument no price came of for so long is asked for, and again after
/// as long.
const QUIET: Duration = Duration::from_secs(15);

struct Waiting {
    watch: i64,
    level: Level,
}

/// One instrument that is watched.
struct Instrument {
    exchange: String,
    watches: Vec<Waiting>,
    last: Option<f64>,
    /// `last` is not stored yet.
    moved: bool,
    /// When the feed last said a price.
    heard: Option<Instant>,
    /// When it was last asked for.
    asked: Option<Instant>,
}

impl Instrument {
    fn new(row: &Watch) -> Self {
        Self {
            exchange: row.exchange.clone(),
            watches: Vec::new(),
            last: row.last_price,
            moved: false,
            heard: None,
            asked: None,
        }
    }
}

/// A watch that is met and not stored as met yet.
#[derive(Debug, Clone, PartialEq)]
pub struct Met {
    pub watch: i64,
    pub saw: Saw,
}

/// What is watched, by symbol, and what was met. Both hold at most the
/// trader's watches ([`super::store::PER_TRADER`]).
#[derive(Default)]
struct Book {
    by_symbol: HashMap<String, Vec<Instrument>>,
    met: Vec<Met>,
}

/// The watched prices, owned by the Agent module.
#[derive(Default)]
pub struct Prices {
    book: Mutex<Book>,
    /// Rung when a watch is met.
    pub bell: Notify,
}

impl Prices {
    /// Watch for these from now on, and for nothing else. What is known of an
    /// instrument that stays is kept.
    pub fn follow(&self, rows: &[Watch]) {
        let mut guard = self.book.lock();
        let Book { by_symbol, met } = &mut *guard;
        let mut before = std::mem::take(by_symbol);
        for row in rows {
            let Target::Price(level) = &row.target else {
                continue;
            };
            if met.iter().any(|met| met.watch == row.id) {
                continue;
            }
            let known = before.entry(row.symbol.clone()).or_default();
            let now = by_symbol.entry(row.symbol.clone()).or_default();
            let at = now.iter().position(|i| i.exchange == row.exchange);
            let at = at.unwrap_or_else(|| {
                let kept = known.iter().position(|i| i.exchange == row.exchange);
                let kept = kept.map(|at| known.swap_remove(at));
                let mut instrument = kept.unwrap_or_else(|| Instrument::new(row));
                instrument.watches.clear();
                now.push(instrument);
                now.len() - 1
            });
            now[at].watches.push(Waiting {
                watch: row.id,
                level: *level,
            });
        }
    }

    /// Watch for nothing: nobody is signed in.
    pub fn clear(&self) {
        *self.book.lock() = Book::default();
    }

    /// The instruments that are watched.
    pub fn keys(&self) -> Vec<Key> {
        let book = self.book.lock();
        let of = |(symbol, all): (&String, &Vec<Instrument>)| -> Vec<Key> {
            let watched = all.iter().filter(|i| !i.watches.is_empty());
            watched
                .map(|i| (symbol.clone(), i.exchange.clone()))
                .collect()
        };
        book.by_symbol.iter().flat_map(of).collect()
    }

    /// The feed said a price.
    pub fn heard(&self, symbol: &str, exchange: &str, price: f64) {
        self.judge(symbol, exchange, price, None);
    }

    /// The broker answered a price that was asked for at `asked`. One the
    /// feed said since then is the newer.
    pub fn answered(&self, (symbol, exchange): &Key, price: f64, asked: Instant) {
        self.judge(symbol, exchange, price, Some(asked));
    }

    fn judge(&self, symbol: &str, exchange: &str, price: f64, asked: Option<Instant>) {
        if !price.is_finite() || price <= 0.0 {
            return;
        }
        let mut guard = self.book.lock();
        let Book { by_symbol, met } = &mut *guard;
        let of_symbol = by_symbol.get_mut(symbol);
        let Some(instrument) =
            of_symbol.and_then(|all| all.iter_mut().find(|i| i.exchange == exchange))
        else {
            return;
        };
        match asked {
            Some(asked) if instrument.heard.is_some_and(|heard| heard >= asked) => return,
            Some(_) => {}
            None => instrument.heard = Some(Instant::now()),
        }
        if instrument.last != Some(price) {
            instrument.last = Some(price);
            instrument.moved = true;
        }
        if !instrument.watches.iter().any(|w| w.level.is_met_by(price)) {
            return;
        }
        instrument.watches.retain(|waiting| {
            let is_met = waiting.level.is_met_by(price);
            if is_met {
                met.push(Met {
                    watch: waiting.watch,
                    saw: Saw {
                        price: Some(price),
                        words: waiting.level.met_words(symbol, exchange, price),
                        outside: false,
                    },
                });
            }
            !is_met
        });
        self.bell.notify_one();
    }

    /// What was met and is not stored yet.
    pub fn met(&self) -> Vec<Met> {
        self.book.lock().met.clone()
    }

    /// These are stored, or there is nothing to store of them any more.
    pub fn settled(&self, watches: &[i64]) {
        let mut book = self.book.lock();
        book.met.retain(|met| !watches.contains(&met.watch));
    }

    /// The instruments nothing was heard of lately, at most `limit`, which
    /// count as asked for from now on.
    pub fn quiet(&self, limit: usize) -> Vec<Key> {
        let now = Instant::now();
        let lately = |at: Option<Instant>| at.is_some_and(|at| now - at < QUIET);
        let mut quiet = Vec::new();
        for (symbol, all) in &mut self.book.lock().by_symbol {
            for instrument in all {
                let watched = !instrument.watches.is_empty();
                let heard_of = lately(instrument.heard) || lately(instrument.asked);
                if !watched || heard_of || quiet.len() == limit {
                    continue;
                }
                instrument.asked = Some(now);
                quiet.push((symbol.clone(), instrument.exchange.clone()));
            }
        }
        quiet
    }

    /// The watches whose instrument trades at another price than is stored,
    /// with that price, which counts as stored from now on.
    pub fn moved(&self) -> Vec<(i64, f64)> {
        let mut moved = Vec::new();
        for instrument in self.book.lock().by_symbol.values_mut().flatten() {
            let Some(price) = instrument.last.filter(|_| instrument.moved) else {
                continue;
            };
            instrument.moved = false;
            moved.extend(instrument.watches.iter().map(|w| (w.watch, price)));
        }
        moved
    }
}
