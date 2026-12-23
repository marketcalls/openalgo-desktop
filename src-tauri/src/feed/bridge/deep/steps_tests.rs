//! Web openalgo#2899 (test/test_dhan_depth200.py): books of 200 levels on
//! three connections of their own, one instrument each, over the 20-level
//! socket and the main feed. A book steps down one place at a time, for the
//! reasons `deep` lists, and a depth asked for in the symbol ("SBIN:200") is
//! a subscription of its own to the same instrument.

use super::super::packet_tests::{book, drain, packet, sid, tick};
use super::super::{BrokerBridge, DeepFeed, InstrumentKey, MarketDataSource, Mode, Silence};
use super::tests::{book_of, bridge_on, row, settle, TWENTY};
use crate::brokers::common::symbols::SymbolResolver;
use crate::websocket::{PoolLimits, WebSocketManager};
use std::sync::Arc;
use std::time::Duration;

/// Dhan's 200 levels: silent for 30 s before the first book, and the book
/// steps down.
const TWO_HUNDRED: DeepFeed = DeepFeed {
    levels: 200,
    started: true,
    silence: Some(Silence {
        after: Duration::from_secs(30),
        until_first: true,
    }),
};

struct Dhan {
    bridge: Arc<BrokerBridge>,
    twenty: Arc<WebSocketManager>,
    two_hundred: Arc<WebSocketManager>,
}

/// Dhan's sockets with their room, none connected: 50 books of 20 levels and
/// three of 200.
fn dhan() -> Dhan {
    let twenty = Arc::new(WebSocketManager::with_room(PoolLimits::single(50)));
    let two_hundred = Arc::new(WebSocketManager::with_room(PoolLimits {
        per_connection: 1,
        connections: 3,
    }));
    let symbols = SymbolResolver::new();
    symbols.load(
        ["SBIN", "INFY", "TCS", "ITC"]
            .iter()
            .zip(["3045", "1594", "11536", "1660"])
            .map(|(symbol, token)| row(symbol, token))
            .collect(),
    );
    let bridge = bridge_on([twenty.clone(), two_hundred.clone()], symbols);
    bridge.set_deep_feed(0, TWENTY);
    bridge.set_deep_feed(1, TWO_HUNDRED);
    bridge.set_symbol_depths(&[20, 200]);
    bridge.start();
    Dhan {
        bridge,
        twenty,
        two_hundred,
    }
}

fn key(symbol: &str) -> InstrumentKey {
    InstrumentKey::new(symbol, "NSE")
}

/// The symbols a manager holds, sorted.
fn held(manager: &WebSocketManager) -> Vec<String> {
    let mut symbols: Vec<String> = manager
        .subscriptions()
        .into_iter()
        .map(|s| s.symbol)
        .collect();
    symbols.sort();
    symbols
}

impl Dhan {
    async fn subscribe(&self, symbol: &str, depth: u8) {
        let taken = self
            .bridge
            .subscribe(&key(symbol), Mode::Depth, depth)
            .await;
        assert_eq!(taken, Ok(()), "{symbol}");
        settle().await;
    }

    async fn unsubscribe(&self, symbol: &str, depth: u8) {
        let released = self
            .bridge
            .unsubscribe(&key(symbol), Mode::Depth, depth)
            .await;
        assert_eq!(released, Ok(()), "{symbol}");
        settle().await;
    }

    fn served(&self, symbol: &str) -> u8 {
        self.bridge.served_levels(&key(symbol), 200)
    }
}

/// Web test_connection_limit_is_shared_across_adapters: the fourth book of
/// 200 levels is served 20, known before it is taken and for as long as it is
/// held, and the place one gives up goes to the next asked for.
#[tokio::test(start_paused = true)]
async fn a_fourth_200_level_book_is_served_20_until_a_place_is_free() {
    let d = dhan();
    let three = ["SBIN", "INFY", "TCS"].map(key);
    let all = three
        .iter()
        .map(|k| d.bridge.subscribe(k, Mode::Depth, 200));
    assert_eq!(
        futures_util::future::join_all(all).await,
        [Ok(()), Ok(()), Ok(())]
    );
    assert_eq!(held(&d.two_hundred), ["INFY", "SBIN", "TCS"]);
    assert_eq!((d.served("SBIN"), d.served("ITC")), (200, 20));

    d.subscribe("ITC", 200).await;
    assert_eq!(held(&d.twenty), ["ITC"]);
    d.unsubscribe("SBIN", 200).await;
    assert_eq!((d.served("ITC"), d.served("SBIN")), (20, 200));
    d.subscribe("SBIN", 200).await;
    assert_eq!(held(&d.two_hundred), ["INFY", "SBIN", "TCS"]);
    d.bridge.stop().await;
    assert!(held(&d.two_hundred).is_empty() && held(&d.twenty).is_empty());
}

/// Web test_falls_back_to_20_levels and
/// test_quiet_symbol_that_has_delivered_keeps_200: 30 s without a first book
/// and it steps down to 20 levels; one that has come keeps the book however
/// quiet it is then. The 20-level book has its own 30 s, and steps down to
/// the main feed.
#[tokio::test(start_paused = true)]
async fn a_200_level_book_that_never_comes_steps_down_to_20_and_then_5() {
    let d = dhan();
    d.subscribe("SBIN", 200).await;
    d.subscribe("INFY", 200).await;
    d.two_hundred.emit(book_of("INFY", 200));
    settle().await;
    tokio::time::advance(Duration::from_secs(29)).await;
    settle().await;
    assert_eq!((d.served("SBIN"), d.served("INFY")), (200, 200));

    tokio::time::advance(Duration::from_secs(2)).await;
    settle().await;
    assert_eq!((d.served("SBIN"), d.served("INFY")), (20, 200));
    assert_eq!(
        (held(&d.two_hundred), held(&d.twenty)),
        (vec!["INFY".into()], vec!["SBIN".into()])
    );

    tokio::time::advance(Duration::from_secs(31)).await;
    settle().await;
    assert_eq!((d.served("SBIN"), d.served("INFY")), (5, 200));
    assert!(held(&d.twenty).is_empty());

    // Asked for again, it starts at 200 again.
    d.unsubscribe("SBIN", 200).await;
    d.subscribe("SBIN", 200).await;
    assert_eq!(held(&d.two_hundred), ["INFY", "SBIN"]);
    d.bridge.stop().await;
}

/// A 200-level socket that did not start, or one the broker refused, serves
/// its books at 20 levels.
#[tokio::test(start_paused = true)]
async fn a_200_level_socket_that_did_not_start_serves_20() {
    let d = dhan();
    let down = DeepFeed {
        started: false,
        ..TWO_HUNDRED
    };
    d.bridge.set_deep_feed(1, down);
    assert_eq!(d.served("SBIN"), 20);
    d.subscribe("SBIN", 200).await;
    assert_eq!(held(&d.twenty), ["SBIN"]);
    d.bridge.stop().await;
}

/// Web test_level_in_the_symbol and
/// test_two_names_of_one_instrument_share_a_connection: a name with a depth
/// is the plain symbol's instrument, only where the broker reads that depth.
#[tokio::test(start_paused = true)]
async fn a_depth_in_the_symbol_names_the_same_instrument() {
    let d = dhan();
    for known in ["SBIN", "SBIN:20", "SBIN:200"] {
        assert!(d.bridge.resolve(&key(known)), "{known}");
    }
    for unknown in ["SBIN:50", "SBIN:", "XYZ:200"] {
        assert!(!d.bridge.resolve(&key(unknown)), "{unknown}");
    }
    assert_eq!(d.bridge.symbol_depth(&key("SBIN:200")), Some(200));
    assert_eq!(d.bridge.symbol_depth(&key("SBIN:50")), None);

    d.subscribe("SBIN", 5).await;
    d.subscribe("SBIN:200", 200).await;
    assert_eq!(
        (held(&d.two_hundred), held(&d.bridge.manager)),
        (vec!["SBIN".into()], vec!["SBIN".into()])
    );
    d.unsubscribe("SBIN", 5).await;
    assert_eq!(held(&d.two_hundred), ["SBIN"], "the other name's");
    d.unsubscribe("SBIN:200", 200).await;
    assert!(held(&d.two_hundred).is_empty() && held(&d.bridge.manager).is_empty());

    d.bridge.reset();
    assert!(
        !d.bridge.resolve(&key("SBIN:200")),
        "the next broker reads none"
    );
    d.bridge.stop().await;
}

/// Web test_20_level_book_reaches_both_names and
/// test_two_names_of_one_instrument_share_a_connection: a price goes to each
/// name under that name; a book of one socket only to the names that stream
/// from it.
#[tokio::test(start_paused = true)]
async fn each_name_hears_its_own_updates() {
    let d = dhan();
    for (name, depth) in [("SBIN", 20), ("SBIN:20", 20), ("SBIN:200", 200)] {
        d.subscribe(name, depth).await;
    }
    let mut rx = d.bridge.updates();
    let mut relay = |packet, socket| {
        d.bridge.relay_packet(&packet, socket);
        let updates = drain(&mut rx);
        let heard = updates.iter().map(|u| {
            let books = u
                .deep
                .iter()
                .filter_map(|h| Some(h.book.as_ref()?.buy.len()));
            (u.key.symbol.clone(), books.collect::<Vec<usize>>())
        });
        heard.collect::<Vec<_>>()
    };
    let named = |books: [&[usize]; 3]| {
        let names = ["SBIN", "SBIN:20", "SBIN:200"];
        let heard = names.iter().zip(books);
        heard
            .map(|(n, b)| (n.to_string(), b.to_vec()))
            .collect::<Vec<_>>()
    };
    let from = sid(0, 1);
    assert_eq!(
        relay(packet(from, vec![tick("SBIN")]), None),
        named([&[], &[], &[]])
    );
    assert_eq!(
        relay(packet(from, vec![book("SBIN", 20)]), Some(0)),
        named([&[20], &[20], &[]])
    );
    assert_eq!(
        relay(packet(from, vec![book("SBIN", 200)]), Some(1)),
        named([&[], &[], &[200]])
    );
    assert_eq!(
        relay(packet(from, vec![tick("SBIN")]), None),
        named([&[20], &[20], &[200]])
    );
    d.bridge.stop().await;
}
