//! Web openalgo#2735 (`_tbt_cap_reached`, test_tbt_cap_falls_back_to_five_levels):
//! a deep book the broker's plan has no room for on its socket (Fyers: 1
//! symbol of 50 levels on Standard) is served the main feed's 5 levels for
//! as long as it is held, and is known to be before it is subscribed, so
//! its acknowledgment can say so.

use super::super::BrokerBridge;
use crate::brokers::common::streaming::{FeedMode, FeedRoom, FeedSubscription, Occupancy};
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
