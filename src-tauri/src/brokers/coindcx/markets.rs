//! The spot markets this adapter sent orders to.
//!
//! CoinDCX lists open spot orders one market at a time (`active_orders`
//! and its count both need a `market`), and a resting buy locks only INR or
//! USDT, which does not say where. So a market is remembered before an
//! order is sent to it, also when the answer never comes, and kept across a
//! restart (`common::order_markets`). It is forgotten only when a look at
//! it, an hour or more after its last order, found nothing open: an order
//! can rest for weeks. (The web remembers a market after a confirmed order,
//! for a week, in memory only.)

use crate::brokers::common::order_markets::{OrderMarket, OrderMarketStore};
use parking_lot::Mutex;
use std::collections::HashMap;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

/// Markets remembered at once. Each is one read of every order book, so a
/// longer list could not be read in time anyway.
const MAX_MARKETS: usize = 256;
/// A market is not forgotten this soon after an order was sent to it: an
/// unconfirmed order may show late.
const KEEP_MS: i64 = 60 * 60 * 1000;
/// A market already saved this recently is not saved again.
const SAVE_EVERY_MS: i64 = 10 * 60 * 1000;
/// The longest an order waits for its market to be saved.
const STORE_WAIT: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, Copy)]
struct Used {
    at_ms: i64,
    /// The use the store holds.
    saved_ms: Option<i64>,
}

#[derive(Default)]
pub struct OrderMarkets {
    used: Mutex<HashMap<String, Used>>,
    store: OnceLock<Arc<dyn OrderMarketStore>>,
}

impl OrderMarkets {
    /// Keep the markets in `store` from now on, with those it holds.
    pub fn keep_in(&self, store: Arc<dyn OrderMarketStore>) {
        match store.load() {
            Ok(rows) => {
                let mut used = self.used.lock();
                for r in rows {
                    let kept = Used {
                        at_ms: r.used_at_ms,
                        saved_ms: Some(r.used_at_ms),
                    };
                    used.entry(r.market).or_insert(kept);
                }
            }
            Err(e) => tracing::error!(
                "The CoinDCX markets with earlier orders could not be read ({}); open spot orders from before this start may be missing from the order book",
                e.code()
            ),
        }
        let _ = self.store.set(store);
    }

    pub fn markets(&self) -> Vec<String> {
        self.used.lock().keys().cloned().collect()
    }

    /// Remember `market` before an order goes to it. An order is never held
    /// back for the save: one that fails is logged.
    pub async fn before_order(&self, market: &str, now_ms: i64) {
        if self.remember(market, now_ms) {
            self.save(market, now_ms).await;
        }
    }

    /// Note the use; whether it should be saved.
    fn remember(&self, market: &str, now_ms: i64) -> bool {
        let mut used = self.used.lock();
        if !used.contains_key(market) && used.len() >= MAX_MARKETS {
            let oldest = used.iter().min_by_key(|(_, u)| u.at_ms);
            if let Some(oldest) = oldest.map(|(m, _)| m.clone()) {
                tracing::warn!("Too many CoinDCX markets in use; {} is forgotten", oldest);
                used.remove(&oldest);
            }
        }
        let u = used.entry(market.to_string()).or_insert(Used {
            at_ms: now_ms,
            saved_ms: None,
        });
        u.at_ms = u.at_ms.max(now_ms);
        u.saved_ms.is_none_or(|at| now_ms - at >= SAVE_EVERY_MS)
    }

    async fn save(&self, market: &str, now_ms: i64) {
        let row = OrderMarket {
            market: market.to_string(),
            used_at_ms: now_ms,
        };
        if self.on_store(move |s| s.save(&row)).await {
            if let Some(u) = self.used.lock().get_mut(market) {
                u.saved_ms = Some(now_ms);
            }
        }
    }

    /// `looked` markets had nothing open when read at `looked_at_ms`:
    /// forget those with no order in the hour before.
    pub async fn nothing_open(&self, looked: Vec<String>, looked_at_ms: i64) {
        let cutoff = looked_at_ms - KEEP_MS;
        let gone: Vec<String> = {
            let mut used = self.used.lock();
            let mut looked = looked;
            looked.retain(|m| used.get(m).is_some_and(|u| u.at_ms <= cutoff));
            used.retain(|m, _| !looked.contains(m));
            looked
        };
        if gone.is_empty() {
            return;
        }
        self.on_store(move |s| gone.iter().try_for_each(|m| s.forget(m, cutoff)))
            .await;
    }

    /// Run `work` on the store off the async workers, for a moment at most;
    /// whether it was done.
    async fn on_store<F>(&self, work: F) -> bool
    where
        F: FnOnce(&dyn OrderMarketStore) -> crate::error::Result<()> + Send + 'static,
    {
        let Some(store) = self.store.get().cloned() else {
            return false;
        };
        let done = tokio::task::spawn_blocking(move || work(store.as_ref()));
        match tokio::time::timeout(STORE_WAIT, done).await {
            Ok(Ok(Ok(()))) => return true,
            Ok(Ok(Err(e))) => tracing::warn!("CoinDCX order markets not saved: {}", e.code()),
            Ok(Err(_)) | Err(_) => tracing::warn!("CoinDCX order markets not saved in time"),
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::brokers::coindcx::CoinDcxBroker;
    use crate::brokers::common::symbols::SymbolResolver;
    use crate::brokers::{Broker, BrokerRegistry};
    use crate::error::Result;
    use crate::security::keystore::{KeyStore, MemoryKeyStore};
    use crate::state::{AppState, OpenOptions};

    #[derive(Default)]
    struct Memory(Mutex<Vec<OrderMarket>>);

    impl OrderMarketStore for Memory {
        fn load(&self) -> Result<Vec<OrderMarket>> {
            Ok(self.0.lock().clone())
        }
        fn save(&self, market: &OrderMarket) -> Result<()> {
            self.0.lock().push(market.clone());
            Ok(())
        }
        fn forget(&self, market: &str, used_at_ms: i64) -> Result<()> {
            self.0
                .lock()
                .retain(|m| m.market != market || m.used_at_ms > used_at_ms);
            Ok(())
        }
    }

    const NOW: i64 = 1_797_566_400_000;

    #[tokio::test]
    async fn a_market_is_kept_until_a_later_look_finds_nothing_open() {
        let store = Arc::new(Memory::default());
        let m = OrderMarkets::default();
        m.keep_in(store.clone());
        m.before_order("BTCINR", NOW).await;
        // A burst of orders saves it once.
        m.before_order("BTCINR", NOW + 1_000).await;
        assert_eq!(store.0.lock().len(), 1);

        // Another start finds it.
        let again = OrderMarkets::default();
        again.keep_in(store.clone());
        assert_eq!(again.markets(), ["BTCINR"]);

        // A look right after the order does not forget it; one weeks later
        // that still finds the order never asks to.
        again
            .nothing_open(vec!["BTCINR".into()], NOW + 60_000)
            .await;
        assert_eq!(again.markets(), ["BTCINR"]);
        again
            .nothing_open(vec!["BTCINR".into()], NOW + 2 * KEEP_MS)
            .await;
        assert!(again.markets().is_empty());
        assert!(store.0.lock().is_empty());
    }

    #[tokio::test]
    async fn the_markets_are_bounded() {
        let m = OrderMarkets::default();
        for i in 0..(MAX_MARKETS as i64 + 10) {
            m.before_order(&format!("M{}", i), NOW + i).await;
        }
        assert_eq!(m.markets().len(), MAX_MARKETS);
        assert!(!m.markets().contains(&"M0".to_string()));
    }

    fn open(
        dir: &std::path::Path,
        keys: &Arc<MemoryKeyStore>,
        broker: &Arc<CoinDcxBroker>,
    ) -> Arc<AppState> {
        AppState::open(
            dir,
            OpenOptions {
                keystore: keys.clone() as Arc<dyn KeyStore>,
                clock: Arc::new(crate::clock::SystemClock),
                brokers: Arc::new(BrokerRegistry::with(
                    vec![broker.clone() as Arc<dyn Broker>],
                )),
            },
        )
        .unwrap()
    }

    /// The app gives the adapter its table at start: a market an order
    /// went to is known again after a restart.
    #[tokio::test]
    async fn an_order_market_outlives_a_restart_of_the_app() {
        let dir = tempfile::tempdir().unwrap();
        let keys = Arc::new(MemoryKeyStore::new());
        let first = Arc::new(CoinDcxBroker::new(SymbolResolver::new()));
        let ctx = open(dir.path(), &keys, &first);
        first.order_markets.before_order("BTCINR", NOW).await;
        ctx.shutdown().await;
        // DuckDB holds its file until the state is gone.
        for _ in 0..1000 {
            if Arc::strong_count(&ctx) == 1 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        drop(ctx);

        let second = Arc::new(CoinDcxBroker::new(SymbolResolver::new()));
        let ctx = open(dir.path(), &keys, &second);
        assert_eq!(second.order_markets.markets(), ["BTCINR"]);
        ctx.shutdown().await;
    }
}
