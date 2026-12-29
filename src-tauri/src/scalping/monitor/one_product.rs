//! A broker with one product for every F&O order: Motilal Oswal takes MIS and
//! NRML alike, carries both to the next day and shows the position as NRML
//! (`Broker::book_product`). There MIS names no position. The page's own order
//! is refused before it is sent, and a Close or a stop on MIS is the one of the
//! NRML position. A stop that an earlier version saved under MIS never found
//! what it was set for, which may be closed since: it is removed and the trader
//! is told, because it could else sell what they hold now.

use super::guard::{subject_of, NO_STOP_ABOVE};
use super::telling::notice;
use super::{run_mode, slkey, OrderGateway, RiskMonitor, LEG_EXCHANGES};
use crate::brokers::common::mapping::Product;
use crate::brokers::setup_guide::display_name;
use crate::events::StopNotice;
use crate::scalping::expiry::expired;
use crate::scalping::store::{SlState, Store, MODE_LIVE};
use crate::services::live_owner::LiveOwner;
use chrono::{DateTime, Utc};

const NRML: &str = Product::Nrml.as_str();

/// The session signed in now, when some of its exchanges have NRML only.
pub(super) struct NrmlOnly {
    session: LiveOwner,
    exchanges: Vec<&'static str>,
}

/// The exchanges of the page on which `mode` has no MIS.
fn without_mis(gateway: &dyn OrderGateway, mode: &str) -> Vec<&'static str> {
    let mis = Product::Mis.as_str();
    let carried = |e: &&str| gateway.book_product(run_mode(mode), e, mis) == NRML;
    LEG_EXCHANGES.iter().copied().filter(carried).collect()
}

impl NrmlOnly {
    /// The session signed in now, when a stop on MIS is on no position there.
    /// `None` too while its account is not known: whose a stop is cannot be
    /// told then, and another account's is not to be removed. The account is
    /// read from the database until it is known, so this is asked on the
    /// blocking pool, never by the loop that judges the prices.
    pub(super) fn now(gateway: &dyn OrderGateway) -> Option<Self> {
        let exchanges = without_mis(gateway, MODE_LIVE);
        if exchanges.is_empty() {
            return None;
        }
        let session = LiveOwner::active(gateway).filter(|s| !s.account.is_empty())?;
        Some(Self { session, exchanges })
    }

    /// The stop `s` is on a product that its broker does not have. Another
    /// session's stay as they are, and so does one that does not say whose it
    /// is: it may protect a position at another broker.
    fn misplaces(&self, s: &SlState) -> bool {
        self.exchanges.contains(&s.exchange.as_str())
            && s.product != NRML
            && s.owner.knows_broker()
            && s.owner.refusal(Some(&self.session)).is_none()
    }

    /// Removes the saved stops that are on no position there. Answers what
    /// the trader is to be told of each. One that cannot be removed now is
    /// tried again at the next read of the stops. One on a contract that has
    /// expired by `now` is left to `Store::legs_less_expired`, which removes
    /// it without a word: there is no position to set it on again.
    pub(super) fn end_dead_stops(&self, store: &Store, now: DateTime<Utc>) -> Vec<StopNotice> {
        let stops = store.active_sl(Some(MODE_LIVE)).unwrap_or_else(|e| {
            tracing::warn!("The scalping stops could not be read to look for those on MIS: {e}");
            Vec::new()
        });
        let ended = |s: &&SlState| {
            let gone = store.delete_sl(&s.symbol, &s.exchange, &s.product, Some(MODE_LIVE));
            gone.unwrap_or_else(|e| {
                tracing::warn!("The scalping stop for {} on MIS stays: {e}", s.symbol);
                false
            })
        };
        let trades = |s: &&SlState| !expired(&s.symbol, &s.exchange, now);
        let dead = stops.iter().filter(trades).filter(|s| self.misplaces(s));
        dead.filter(ended).map(|s| self.says(s)).collect()
    }

    /// What the trader is told of a stop that was removed.
    fn says(&self, s: &SlState) -> StopNotice {
        let price = |name: &str, at: Option<f64>| {
            let at = at.filter(|at| *at > 0.0 && *at < NO_STOP_ABOVE);
            at.map(|at| format!("{name} {at}"))
        };
        let levels = [
            price("stop-loss", s.current_sl.or(s.initial_sl)),
            price("target", s.target),
        ];
        let levels: Vec<String> = levels.into_iter().flatten().collect();
        let levels = if levels.is_empty() {
            String::new()
        } else {
            format!(" ({})", levels.join(", "))
        };
        let key = slkey(MODE_LIVE, &s.symbol, &s.exchange, NRML);
        let text = format!(
            "{}: {} has one product for F&O, which OpenAlgo shows as NRML. What you set under {}{} did not work there and was removed. If you still hold the position and its row on the Scalping page has no stop, set one there now.",
            subject_of(&key, s),
            display_name(&self.session.broker),
            s.product,
            levels
        );
        notice(&key, text, true)
    }
}

impl RiskMonitor {
    /// The product of the position that an order of the page with `product`
    /// opens, or closes, in `mode`.
    pub fn leg_product(&self, mode: &str, exchange: &str, product: &str) -> String {
        self.gateway.book_product(run_mode(mode), exchange, product)
    }

    /// The exchanges of the page on which `mode` has no MIS.
    pub fn nrml_only(&self, mode: &str) -> Vec<&'static str> {
        without_mis(self.gateway.as_ref(), mode)
    }

    /// Why an order of the page with `product` is not sent, in the trader's
    /// words: the position would be another product's, and it would be carried
    /// to the next day where MIS is closed.
    pub fn no_such_product(&self, mode: &str, exchange: &str, product: &str) -> Option<String> {
        if self.leg_product(mode, exchange, product) == product {
            return None;
        }
        let broker = LiveOwner::active(self.gateway.as_ref()).unwrap_or_default();
        Some(format!(
            "{} has one product for F&O, which is carried to the next day. OpenAlgo shows it as NRML, so there is no {} on {}. Choose NRML under Product Type. Nothing was sent.",
            display_name(&broker.broker),
            product,
            exchange
        ))
    }
}
