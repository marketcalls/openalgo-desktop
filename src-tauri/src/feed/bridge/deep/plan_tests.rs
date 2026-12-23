//! Web openalgo#2735 (`_tbt_cap_reached`, test_tbt_cap_falls_back_to_five_levels):
//! a deep book the broker's plan has no room for on its socket (Fyers: 1
//! symbol of 50 levels on Standard) is served the main feed's 5 levels for
//! as long as it is held, and is known to be before it is subscribed, so
//! its acknowledgment can say so. The same holds for a broker whose main
//! feed carries its deeper books and only so many (Upstox, openalgo#2898).

use super::super::BrokerBridge;
use crate::brokers::common::streaming::{
    DeepRoom, FeedMode, FeedRoom, FeedSubscription, Occupancy,
};
use crate::brokers::common::symbols::{SymToken, SymbolResolver};
use crate::feed::source::{InstrumentKey, MarketDataSource, Mode};
use crate::websocket::WebSocketManager;
use std::sync::Arc;

fn row(symbol: &str, token: &str) -> SymToken {
    SymToken {
        symbol: symbol.into(),
        brsymbol: symbol.into(),
        name: symbol.into(),
        exchange: "NSE".into(),
        brexchange: "NSE".into(),
        token: token.into(),
        expiry: String::new(),
        strike: 0.0,
        lot_size: 1,
        instrument_type: "EQ".into(),
        tick_size: 0.05,
    }
}

/// One book on the socket, as Fyers Standard allows.
fn one_book() -> FeedRoom {
    Arc::new(|s: &FeedSubscription, count: Occupancy| {
        (count.held >= 1).then(|| format!("one book in use, so {} gets 5 levels", s.symbol))
    })
}

async fn settle() {
    for _ in 0..50 {
        tokio::task::yield_now().await;
    }
}

#[tokio::test(start_paused = true)]
async fn a_book_past_the_plan_is_served_the_main_feeds_levels() {
    let depth = Arc::new(WebSocketManager::new());
    depth.set_room(Some(one_book()));
    let symbols = SymbolResolver::new();
    symbols.load(vec![row("SBIN", "3045"), row("INFY", "1594")]);
    let bridge =
        BrokerBridge::with_depth_manager(Arc::new(WebSocketManager::new()), depth.clone(), symbols);
    bridge.set_deep_levels(Some(50));
    bridge.start();
    let sbin = InstrumentKey::new("SBIN", "NSE");
    let infy = InstrumentKey::new("INFY", "NSE");

    assert!(!bridge.serves_main_levels(&sbin, 50));
    assert_eq!(bridge.subscribe(&sbin, Mode::Depth, 50).await, Ok(()));
    settle().await;
    assert!(bridge.applied_deep().iter().any(|s| s.symbol == "SBIN"));

    // The plan's one book is SBIN's: INFY's is served 5 levels, and SBIN's
    // own, held already, still goes on the socket.
    assert!(bridge.serves_main_levels(&infy, 50));
    assert!(!bridge.serves_main_levels(&sbin, 50));
    assert!(!bridge.serves_main_levels(&infy, 5));
    assert_eq!(bridge.subscribe(&infy, Mode::Depth, 50).await, Ok(()));
    settle().await;
    assert!(!bridge.applied_deep().iter().any(|s| s.symbol == "INFY"));
    let infy_main = bridge
        .applied()
        .into_iter()
        .find(|s| s.symbol == "INFY" && s.mode == FeedMode::Depth)
        .map(|s| s.depth);
    assert_eq!(infy_main, Some(5));
    assert_eq!(depth.instrument_count(), 1);
    bridge.stop().await;
}

#[tokio::test(start_paused = true)]
async fn a_book_served_five_levels_stays_acked_so_after_the_plans_book_is_freed() {
    let depth = Arc::new(WebSocketManager::new());
    depth.set_room(Some(one_book()));
    let symbols = SymbolResolver::new();
    symbols.load(vec![row("SBIN", "3045"), row("INFY", "1594")]);
    let bridge =
        BrokerBridge::with_depth_manager(Arc::new(WebSocketManager::new()), depth.clone(), symbols);
    bridge.set_deep_levels(Some(50));
    bridge.start();
    let sbin = InstrumentKey::new("SBIN", "NSE");
    let infy = InstrumentKey::new("INFY", "NSE");

    assert_eq!(bridge.subscribe(&sbin, Mode::Depth, 50).await, Ok(()));
    settle().await;
    assert_eq!(bridge.subscribe(&infy, Mode::Depth, 50).await, Ok(()));
    settle().await;
    assert!(bridge.serves_main_levels(&infy, 50));

    // SBIN lets go of the plan's one book. INFY's book is held at 5 levels
    // on the main feed and nothing moves it to the socket, so a second
    // client asking for it at 50 levels is still told 5.
    assert_eq!(bridge.unsubscribe(&sbin, Mode::Depth, 50).await, Ok(()));
    settle().await;
    assert_eq!(depth.instrument_count(), 0);
    assert!(bridge.serves_main_levels(&infy, 50));
    assert!(!bridge.applied_deep().iter().any(|s| s.symbol == "INFY"));
    bridge.stop().await;
}

/// Web test_symbol_past_the_50th_gets_5_levels_until_one_is_freed
/// (openalgo#2898): two books of 30 levels asked for at once on a connection
/// with room for one. The second is taken at 5 levels, keeps them once the
/// first is let go of, and the next book asked for gets the freed place.
#[tokio::test(start_paused = true)]
async fn a_book_the_main_feed_has_no_room_for_is_served_five_levels() {
    let main = Arc::new(WebSocketManager::new());
    main.set_deep_room(Some(DeepRoom {
        above: 5,
        per_connection: 1,
        full: Arc::new(|s| format!("{} gets 5 levels", s.symbol)),
    }));
    let symbols = SymbolResolver::new();
    symbols.load(vec![
        row("SBIN", "3045"),
        row("INFY", "1594"),
        row("TCS", "11536"),
    ]);
    let bridge = BrokerBridge::new(main, symbols);
    bridge.start();
    let key = |symbol: &str| InstrumentKey::new(symbol, "NSE");
    let levels = |symbol: &str| {
        let held = bridge.applied();
        held.iter().find(|s| s.symbol == symbol).map(|s| s.depth)
    };

    let both = [
        bridge.subscribe(&key("SBIN"), Mode::Depth, 30),
        bridge.subscribe(&key("INFY"), Mode::Depth, 30),
    ];
    assert_eq!(futures_util::future::join_all(both).await, [Ok(()), Ok(())]);
    assert_eq!((levels("SBIN"), levels("INFY")), (Some(30), Some(5)));
    assert!(!bridge.serves_main_levels(&key("SBIN"), 30));
    assert!(bridge.serves_main_levels(&key("INFY"), 30));
    assert!(bridge.serves_main_levels(&key("TCS"), 30), "no room now");

    let released = bridge.unsubscribe(&key("SBIN"), Mode::Depth, 30).await;
    assert_eq!(released, Ok(()));
    settle().await;
    assert!(!bridge.serves_main_levels(&key("TCS"), 30));
    let taken = bridge.subscribe(&key("TCS"), Mode::Depth, 30).await;
    assert_eq!(taken, Ok(()));
    assert_eq!((levels("INFY"), levels("TCS")), (Some(5), Some(30)));
    bridge.stop().await;
}
