//! The references feed clients want, and the names they hold one
//! instrument under. A broker whose web adapter reads the book depth from
//! the symbol (Dhan "TCS:200", Fyers "TCS:50") gives such a name a
//! subscription of its own beside the plain symbol's: both stream the one
//! instrument, and each hears it under its own name (web
//! `dhan_adapter.py::_split_depth_suffix`, `_names_of`).

use super::DesiredKey;
use crate::feed::source::InstrumentKey;
use std::collections::HashMap;

/// A symbol without the depth it may end with, and that depth ("TCS:200").
/// No OpenAlgo symbol has a colon of its own.
pub(super) fn split_depth(symbol: &str) -> (&str, Option<u8>) {
    let split = symbol.rsplit_once(':');
    match split.and_then(|(plain, levels)| Some((plain, levels.parse::<u8>().ok()?))) {
        Some((plain, levels)) => (plain, Some(levels)),
        None => (symbol, None),
    }
}

/// The instrument `name` is one of the names of.
pub(super) fn instrument_of(name: &InstrumentKey) -> InstrumentKey {
    InstrumentKey::new(split_depth(&name.symbol).0, name.exchange.clone())
}

/// The references feed clients want, in the order they were first wanted,
/// and the names that hold each instrument, with how many references each:
/// every tick asks which names its instrument is held under, with the state
/// locked, and a scan of every reference made that cost grow with the
/// number held (3,000 instruments in several modes at a busy open).
#[derive(Default)]
pub(super) struct Desired {
    /// Each key with when it was wanted: a request past the feed's room is
    /// taken in its own order, first come first served, as the web's
    /// proxy subscribes its items one by one (audit C02).
    keys: HashMap<DesiredKey, u64>,
    next: u64,
    names: HashMap<InstrumentKey, Vec<(InstrumentKey, usize)>>,
}

impl Desired {
    pub(super) fn insert(&mut self, key: DesiredKey) -> bool {
        if self.keys.contains_key(&key) {
            return false;
        }
        let names = self.names.entry(instrument_of(&key.0)).or_default();
        match names.iter_mut().find(|(name, _)| *name == key.0) {
            Some((_, n)) => *n += 1,
            None => names.push((key.0.clone(), 1)),
        }
        self.keys.insert(key, self.next);
        self.next += 1;
        true
    }

    /// `keys` in the order they were wanted.
    pub(super) fn in_order(&self, keys: &mut [DesiredKey]) {
        keys.sort_by_key(|k| self.keys.get(k).copied().unwrap_or(u64::MAX));
    }

    pub(super) fn remove(&mut self, key: &DesiredKey) -> bool {
        if self.keys.remove(key).is_none() {
            return false;
        }
        let instrument = instrument_of(&key.0);
        if let Some(names) = self.names.get_mut(&instrument) {
            if let Some((_, n)) = names.iter_mut().find(|(name, _)| *name == key.0) {
                *n -= 1;
            }
            names.retain(|(_, n)| *n > 0);
            if names.is_empty() {
                self.names.remove(&instrument);
            }
        }
        true
    }

    pub(super) fn clear(&mut self) {
        self.keys.clear();
        self.names.clear();
    }

    pub(super) fn contains(&self, key: &DesiredKey) -> bool {
        self.keys.contains_key(key)
    }

    pub(super) fn iter(&self) -> impl Iterator<Item = &DesiredKey> {
        self.keys.keys()
    }

    /// The names references hold `instrument` under (none: it is not held).
    pub(super) fn names(&self, instrument: &InstrumentKey) -> impl Iterator<Item = &InstrumentKey> {
        let held = self.names.get(instrument).into_iter().flatten();
        held.map(|(name, _)| name)
    }

    /// Whether any reference names this instrument.
    pub(super) fn holds(&self, instrument: &InstrumentKey) -> bool {
        self.names.contains_key(instrument)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::feed::source::Mode;

    #[test]
    fn a_depth_in_the_symbol_is_read_off_it() {
        assert_eq!(split_depth("TCS:200"), ("TCS", Some(200)));
        assert_eq!(
            split_depth("NIFTY27OCT26FUT:20"),
            ("NIFTY27OCT26FUT", Some(20))
        );
        for plain in ["TCS", "TCS:", "TCS:x", "TCS:500", "M&M"] {
            assert_eq!(split_depth(plain), (plain, None));
        }
    }

    #[test]
    fn an_instrument_is_held_while_one_of_its_names_is() {
        let mut d = Desired::default();
        let (tcs, tcs200) = (
            InstrumentKey::new("TCS", "NSE"),
            InstrumentKey::new("TCS:200", "NSE"),
        );
        assert!(d.insert((tcs.clone(), Mode::Ltp, 5)));
        assert!(d.insert((tcs200.clone(), Mode::Depth, 200)));
        assert!(d.insert((tcs200.clone(), Mode::Ltp, 5)));
        assert!(!d.insert((tcs200.clone(), Mode::Ltp, 5)));
        assert_eq!(d.names(&tcs).collect::<Vec<_>>(), [&tcs, &tcs200]);
        assert!(d.remove(&(tcs.clone(), Mode::Ltp, 5)));
        assert!(d.remove(&(tcs200.clone(), Mode::Depth, 200)));
        assert_eq!(d.names(&tcs).collect::<Vec<_>>(), [&tcs200]);
        assert!(d.remove(&(tcs200, Mode::Ltp, 5)));
        assert!(!d.holds(&tcs));
    }
}
