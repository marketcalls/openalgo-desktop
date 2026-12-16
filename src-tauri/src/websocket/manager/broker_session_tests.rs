//! A holder that names its broker session (`broker_session`): what it
//! takes for an ended session is not counted, and what it gives back for
//! one takes no other holder's reference.

use super::tests::sub;
use super::*;
use crate::brokers::common::streaming::FeedMode;

fn ltp(symbol: &str) -> FeedSubscription {
    sub(symbol, FeedMode::Ltp)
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
    feed.end_session(2).await.unwrap();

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
        feed.release_for(Some(1), vec![ltp("SBIN")]).await,
        vec![Ok(())]
    );
    assert_eq!(
        carried(&feed),
        ["SBIN", "TCS"],
        "an ended session gives nothing back"
    );
    feed.unsubscribe_in(3, vec![ltp("TCS")]).await.unwrap();
    assert_eq!(
        feed.release_for(Some(3), vec![ltp("SBIN")]).await,
        vec![Ok(())]
    );
    assert!(carried(&feed).is_empty(), "{:?}", carried(&feed));
}

/// The end and the forget are one step (`end_session`), so the teardown
/// has no order to get wrong (review of the session fix: a teardown that
/// forgot first and ended later let a take land in between, counted for
/// nobody). The session has ended by the moment its references are
/// forgotten, which is when such a take would land. A take for the session
/// being ended that is counted before the step goes with the forget; one
/// that comes after it is not counted; and the holder's take in the next
/// session is its only reference.
#[tokio::test]
async fn ending_a_session_forgets_its_references_in_the_same_step() {
    let feed = WebSocketManager::new();
    let at_forget = Arc::new(Mutex::new(None));
    let seen = at_forget.clone();
    *feed.after_forget.lock() = Some(Arc::new(move |m: &WebSocketManager| {
        *seen.lock() = Some(m.session_ended(Some(2)));
    }));
    feed.admit_in(2, vec![ltp("SBIN")]).await;
    assert_eq!(carried(&feed), ["SBIN"]);
    feed.end_session(2).await.unwrap();
    assert_eq!(
        *at_forget.lock(),
        Some(true),
        "the session had not ended when its references were forgotten"
    );
    assert!(carried(&feed).is_empty(), "forgotten with its session");
    assert!(feed.session_ended(Some(2)) && feed.session_ended(Some(1)));
    assert!(!feed.session_ended(Some(3)) && !feed.session_ended(None));

    feed.admit_in(2, vec![ltp("SBIN")]).await;
    assert!(carried(&feed).is_empty(), "{:?}", carried(&feed));
    feed.admit_in(3, vec![ltp("SBIN")]).await;
    feed.unsubscribe_in(3, vec![ltp("SBIN")]).await.unwrap();
    assert!(carried(&feed).is_empty(), "{:?}", carried(&feed));
}

/// A holder that names no session takes and gives back as before.
#[tokio::test]
async fn a_holder_that_names_no_session_is_counted_after_a_session_ended() {
    let feed = WebSocketManager::new();
    feed.end_session(2).await.unwrap();
    assert_eq!(feed.admit(vec![ltp("SBIN")]).await, vec![Ok(())]);
    assert_eq!(carried(&feed), ["SBIN"]);
    feed.unsubscribe(vec![ltp("SBIN")]).await.unwrap();
    assert!(carried(&feed).is_empty());
}
