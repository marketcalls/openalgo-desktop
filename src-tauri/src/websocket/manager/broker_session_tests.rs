//! A holder that names its broker session (`broker_session`): what it
//! takes for an ended session is not counted, and what it gives back for
//! one takes no other holder's reference.

use super::*;
use crate::brokers::common::streaming::FeedMode;

fn ltp(symbol: &str) -> FeedSubscription {
    FeedSubscription {
        symbol: symbol.into(),
        exchange: "NSE".into(),
        token: symbol.into(),
        brsymbol: symbol.into(),
        brexchange: "NSE".into(),
        mode: FeedMode::Ltp,
        depth: 5,
    }
}

fn carried(feed: &WebSocketManager) -> Vec<String> {
    let mut held: Vec<String> = feed.subscriptions().into_iter().map(|s| s.symbol).collect();
    held.sort();
    held
}

/// The runtime ends generations 1 and 2 as session 1 is torn down
/// (`BrokerRuntime::activate` begins 2 there and 3 once torn down). What a
/// holder takes for either is answered as taken and is not counted, so
/// the holder's next take, for 3, leaves exactly its own reference, which
/// it then gives back; a release for an ended session gives nothing back.
#[tokio::test]
async fn a_take_for_an_ended_session_is_answered_and_not_counted() {
    let feed = WebSocketManager::new();
    feed.admit_in(1, vec![ltp("SBIN")]).await;
    feed.end_session(2);
    feed.disconnect().await.unwrap();

    assert_eq!(feed.admit_in(1, vec![ltp("SBIN")]).await, vec![Ok(())]);
    assert_eq!(feed.admit_in(2, vec![ltp("SBIN")]).await, vec![Ok(())]);
    feed.subscribe_in(2, vec![ltp("TCS")]).await.unwrap();
    assert!(carried(&feed).is_empty(), "{:?}", carried(&feed));

    assert_eq!(feed.admit_in(3, vec![ltp("SBIN")]).await, vec![Ok(())]);
    feed.subscribe_in(3, vec![ltp("TCS")]).await.unwrap();
    assert_eq!(carried(&feed), ["SBIN", "TCS"]);
    feed.unsubscribe_in(2, vec![ltp("SBIN"), ltp("TCS")])
        .await
        .unwrap();
    assert_eq!(
        carried(&feed),
        ["SBIN", "TCS"],
        "an ended session gives nothing back"
    );
    feed.unsubscribe_in(3, vec![ltp("SBIN"), ltp("TCS")])
        .await
        .unwrap();
    assert!(carried(&feed).is_empty(), "{:?}", carried(&feed));
}

/// A holder that names no session (the 8765 bridge, which follows its own
/// generation) takes and gives back as before.
#[tokio::test]
async fn a_holder_that_names_no_session_is_counted_after_a_session_ended() {
    let feed = WebSocketManager::new();
    feed.end_session(2);
    assert_eq!(feed.admit(vec![ltp("SBIN")]).await, vec![Ok(())]);
    assert_eq!(carried(&feed), ["SBIN"]);
    feed.unsubscribe(vec![ltp("SBIN")]).await.unwrap();
    assert!(carried(&feed).is_empty());
}
