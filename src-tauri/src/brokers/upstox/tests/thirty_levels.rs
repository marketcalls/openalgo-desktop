//! Web `test/test_upstox_quote_feed.py`, "30-level depth" (openalgo#2898):
//! books of 30 levels go out as `full_d30` on NSE and NFO, 50 a connection
//! (the manager's part: `websocket::manager::room`), and a connection Upstox
//! closes before any 30-level tick turns the session back to 5 levels.

use super::*;
use crate::brokers::common::streaming::{BrokerFeed, Ended, Reconnect};

const KEY: &str = "NSE_FO|40551";
const SYMBOL: &str = "NIFTY06OCT2624500CE";
const CLOSED: Ended<'static> = Ended::Closed {
    code: None,
    reason: "",
};

fn book(depth: u8) -> FeedSubscription {
    FeedSubscription {
        depth,
        ..sub(SYMBOL, "NFO", FeedMode::Depth)
    }
}

fn broker() -> UpstoxBroker {
    UpstoxBroker::with_urls(master(), Urls::local("http://127.0.0.1:9"))
}

fn feed_of(b: &UpstoxBroker) -> Box<dyn BrokerFeed> {
    b.create_feed(&AuthToken::new("token-not-used-here"))
        .unwrap()
}

/// The mode and keys of each `sub` frame, in order.
fn sent(frames: &[Message]) -> Vec<(String, Value)> {
    frames
        .iter()
        .map(frame_json)
        .map(|v| {
            assert_eq!(v["method"], "sub");
            let mode = v["data"]["mode"].as_str().unwrap_or_default().to_string();
            (mode, v["data"]["instrumentKeys"].clone())
        })
        .collect()
}

fn full_then_thirty() -> Vec<(String, Value)> {
    vec![
        ("full".to_string(), json!([KEY])),
        ("full_d30".to_string(), json!([KEY])),
    ]
}

/// A 30-level tick, bids from 100 down and asks from 101 up.
fn thirty_level_tick() -> Message {
    let bid_ask_quote = (0..30)
        .map(|i| proto::Quote {
            bid_q: 10,
            bid_p: 100.0 - f64::from(i),
            ask_q: 20,
            ask_p: 101.0 + f64::from(i),
        })
        .collect();
    let feed = proto::Feed {
        feed_union: Some(FeedUnion::FullFeed(proto::FullFeed {
            full_feed_union: Some(FullFeedUnion::MarketFf(proto::MarketFullFeed {
                ltpc: Some(proto::Ltpc {
                    ltp: 100.5,
                    ..Default::default()
                }),
                market_level: Some(proto::MarketLevel { bid_ask_quote }),
                ..Default::default()
            })),
        })),
        request_mode: proto::RequestMode::FullD30 as i32,
    };
    Message::Binary(response(vec![(KEY, feed)]))
}

/// Web test_depth_30_uses_full_d30_and_publishes_30_levels and
/// test_client_sends_full_before_full_d30.
#[test]
fn a_30_level_book_goes_out_as_full_d30_after_full() {
    let mut f = feed();
    assert_eq!(sent(&f.subscribe_frames(&[book(30)])), full_then_thirty());
    let events = f.parse(&thirty_level_tick());
    let Some(FeedEvent::Depth(d)) = events.last() else {
        panic!("a book expected: {:?}", events);
    };
    assert_eq!((d.buy.len(), d.sell.len()), (30, 30));
    assert_eq!((d.buy[29].price, d.sell[29].price), (71.0, 130.0));
}

/// Web test_other_depth_requests_stay_on_full: what each exchange is
/// offered, and 5 levels stay on `full`.
#[test]
fn only_nse_and_nfo_are_offered_30_levels() {
    let b = broker();
    for exchange in ["NSE", "NFO"] {
        assert_eq!(b.feed_depth_levels(exchange), [5, 30], "{exchange}");
    }
    for exchange in ["BSE", "BFO", "MCX", "CDS", "NSE_INDEX"] {
        assert_eq!(b.feed_depth_levels(exchange), [5], "{exchange}");
    }
    let mut f = feed();
    assert_eq!(
        sent(&f.subscribe_frames(&[book(5)])),
        [("full".to_string(), json!([KEY]))]
    );
}

/// Web test_leaving_depth_30_returns_the_key_to_full_for_quote: one `sub` in
/// `full` and no unsubscribe.
#[test]
fn leaving_30_levels_returns_the_key_to_full() {
    let mut f = feed();
    let quote = sub(SYMBOL, "NFO", FeedMode::Quote);
    f.subscribe_frames(std::slice::from_ref(&quote));
    assert_eq!(
        sent(&f.mode_change_frames(&quote, &book(30))),
        full_then_thirty()
    );
    assert_eq!(
        sent(&f.mode_change_frames(&book(30), &quote)),
        [("full".to_string(), json!([KEY]))]
    );
}

/// Web test_a_close_before_any_30_level_tick_falls_back_to_full: the next
/// connection asks for `full`, on every connection of the session, and
/// nobody is offered 30 levels any more, until the next login.
#[tokio::test]
async fn a_close_before_any_30_level_tick_turns_the_session_to_5_levels() {
    let b = broker();
    let (mut f, mut other) = (feed_of(&b), feed_of(&b));
    f.on_connected();
    f.subscribe_frames(&[book(30)]);
    assert_eq!(f.on_ended(CLOSED), Reconnect::Backoff);

    f.on_connected();
    let full_only = [("full".to_string(), json!([KEY]))];
    assert_eq!(sent(&f.subscribe_frames(&[book(30)])), full_only);
    assert_eq!(sent(&other.subscribe_frames(&[book(30)])), full_only);
    assert_eq!(b.feed_depth_levels("NSE"), [5]);

    b.on_logout().await;
    assert_eq!(b.feed_depth_levels("NSE"), [5, 30]);
}

/// Web test_a_close_after_30_level_ticks_keeps_depth_30: and a close of a
/// connection that asked for no 30-level book says nothing of the plan (nor
/// does one the app makes itself, web
/// test_our_own_disconnect_is_not_read_as_a_refusal: the manager never tells
/// the feed of those, `BrokerFeed::on_ended`).
#[test]
fn a_close_after_a_30_level_tick_or_with_none_asked_keeps_30_levels() {
    let b = broker();
    let mut f = feed_of(&b);
    f.on_connected();
    f.subscribe_frames(&[book(5)]);
    f.on_ended(CLOSED);
    assert_eq!(b.feed_depth_levels("NSE"), [5, 30], "none was asked for");

    f.on_connected();
    f.subscribe_frames(&[book(30)]);
    f.parse(&thirty_level_tick());
    f.on_ended(CLOSED);
    f.on_connected();
    assert_eq!(sent(&f.subscribe_frames(&[book(30)])), full_then_thirty());
    assert_eq!(b.feed_depth_levels("NSE"), [5, 30]);
}
