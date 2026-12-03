//! Modes served from INDmoney's two streams (web
//! test/test_indmoney_stream_modes.py, openalgo#2529): INDmoney streams
//! `ltp` and `quote` only, and OpenAlgo's Depth (mode 3) is served from
//! the quote stream, so Quote and Depth on one instrument share one broker
//! subscription. Here at the decoder: the frames sent to the broker, the
//! mode a packet is published at, and its last price and close. The
//! bridge holds an instrument at its highest mode and fans a frame out to
//! the lower-mode holders; that half is in the corpus
//! (`feed_corpus/indmoney/quote_and_depth_share_feed`, `depth_from_quote`).

use super::sub;
use crate::brokers::common::streaming::{BrokerFeed, FeedEvent, FeedMode, Message, NormalizedTick};
use crate::brokers::indmoney::streaming::IndmoneyFeed;
use crate::feed::refusals::refusal;
use crate::feed::{InstrumentKey, Mode};
use serde_json::{json, Value};

const OPTION: (&str, &str, &str) = ("NIFTY01DEC2625900CE", "NFO", "47855");

fn option(mode: FeedMode) -> crate::brokers::common::streaming::FeedSubscription {
    sub(OPTION.0, OPTION.1, OPTION.2, mode)
}

fn sent(frames: &[Message]) -> Vec<Value> {
    frames
        .iter()
        .map(|m| serde_json::from_str(m.to_text().unwrap()).unwrap())
        .collect()
}

/// The web test's `_frame`: the bare token, the frame's own mode, time 1.
fn frame(mode: &str, token: &str, data: Value) -> Message {
    Message::Text(
        json!({"mode": mode, "instrument": token, "timestamp": 1, "data": data}).to_string(),
    )
}

/// The web test's `QUOTE`: the live quote packet, whose `close` is the
/// last price and `prev_close` the previous close.
fn quote() -> Value {
    json!({"open": 100, "high": 110, "low": 95, "close": 108.4, "prev_close": 99.5, "volume": 1000})
}

fn ticks(f: &mut IndmoneyFeed, m: Message) -> Vec<NormalizedTick> {
    f.parse(&m)
        .into_iter()
        .map(|e| match e {
            FeedEvent::Tick(t) => t,
            other => panic!("not a tick: {:?}", other),
        })
        .collect()
}

/// Web test_depth_is_accepted_and_served_from_the_quote_feed.
#[test]
fn depth_is_accepted_and_served_from_the_quote_feed() {
    let key = InstrumentKey::new(OPTION.0, OPTION.1);
    assert_eq!(refusal("indmoney", &key, Mode::Depth, 5), None);
    let mut f = IndmoneyFeed::new("wss://x", "tok");
    assert_eq!(
        sent(&f.subscribe_frames(&[option(FeedMode::Depth)])),
        [json!({"action":"subscribe","mode":"quote","instruments":["NFO:47855"]})]
    );
}

/// Web test_quote_and_depth_share_one_broker_subscription: Quote then
/// Depth on one instrument asks the broker once; the move to Depth sends
/// nothing.
#[test]
fn quote_and_depth_share_one_broker_subscription() {
    let mut f = IndmoneyFeed::new("wss://x", "tok");
    assert_eq!(
        sent(&f.subscribe_frames(&[option(FeedMode::Quote)])),
        [json!({"action":"subscribe","mode":"quote","instruments":["NFO:47855"]})]
    );
    assert!(f
        .mode_change_frames(&option(FeedMode::Quote), &option(FeedMode::Depth))
        .is_empty());
    assert_eq!(f.subscription_count(), 1);
}

/// Web test_quote_frame_is_published_once_at_the_highest_mode: one Depth
/// frame, its last price the quote packet's `close`, its close the
/// previous close, and no book.
#[test]
fn quote_frame_is_published_once_at_the_highest_mode() {
    let mut f = IndmoneyFeed::new("wss://x", "tok");
    f.subscribe_frames(&[option(FeedMode::Quote)]);
    f.mode_change_frames(&option(FeedMode::Quote), &option(FeedMode::Depth));
    let t = ticks(&mut f, frame("quote", "47855", quote()));
    assert_eq!(t.len(), 1);
    assert_eq!((t[0].symbol.as_str(), t[0].mode), (OPTION.0, 3));
    assert_eq!((t[0].ltp, t[0].close), (108.4, 99.5));
    assert!(t[0].book_absent);
    // The packet has no OI, so the Depth frame claims none (not 0).
    assert!(!t[0].knows(crate::brokers::common::streaming::QuoteField::OpenInterest));
}

/// Web test_ltp_and_depth_on_one_symbol_each_get_their_frames: an `ltp`
/// packet is published as LTP and a `quote` packet as Depth.
#[test]
fn ltp_and_depth_on_one_symbol_each_get_their_frames() {
    let mut f = IndmoneyFeed::new("wss://x", "tok");
    f.subscribe_frames(&[option(FeedMode::Depth)]);
    let ltp = ticks(&mut f, frame("ltp", "47855", json!({"ltp": 108.5})));
    let depth = ticks(&mut f, frame("quote", "47855", quote()));
    assert_eq!(
        (ltp.len(), ltp[0].mode, depth.len(), depth[0].mode),
        (1, 1, 1, 3)
    );
}

/// Web test_unsubscribing_depth_keeps_the_quote_feed_quote_still_uses:
/// back from Depth to Quote nothing is sent, and the next packet is a
/// Quote frame.
#[test]
fn unsubscribing_depth_keeps_the_quote_feed_quote_still_uses() {
    let mut f = IndmoneyFeed::new("wss://x", "tok");
    f.subscribe_frames(&[option(FeedMode::Depth)]);
    assert!(f
        .mode_change_frames(&option(FeedMode::Depth), &option(FeedMode::Quote))
        .is_empty());
    let t = ticks(&mut f, frame("quote", "47855", quote()));
    assert_eq!((t[0].mode, t[0].book_absent), (2, false));
}

/// Web test_unsubscribing_the_last_mode_drops_the_feed.
#[test]
fn unsubscribing_the_last_mode_drops_the_feed() {
    let mut f = IndmoneyFeed::new("wss://x", "tok");
    f.subscribe_frames(&[
        sub("RELIANCE", "NSE", "2885", FeedMode::Ltp),
        option(FeedMode::Depth),
    ]);
    assert_eq!(
        sent(&f.unsubscribe_frames(&[option(FeedMode::Depth)])),
        [json!({"action":"unsubscribe","mode":"quote","instruments":["NFO:47855"]})]
    );
    assert_eq!(f.subscription_count(), 1);
}

/// Web test_reconnect_resubscribes_a_shared_feed_once: after a reconnect
/// the quote stream an instrument's Quote and Depth share is asked for
/// once.
#[test]
fn reconnect_resubscribes_a_shared_feed_once() {
    let mut f = IndmoneyFeed::new("wss://x", "tok");
    f.subscribe_frames(&[option(FeedMode::Quote)]);
    assert!(f.on_connected().is_empty());
    assert_eq!(
        sent(&f.subscribe_frames(&[option(FeedMode::Quote), option(FeedMode::Depth)])),
        [json!({"action":"subscribe","mode":"quote","instruments":["NFO:47855"]})]
    );
}

/// Web test_same_token_on_two_exchanges_is_still_dropped: a bare token
/// two segments share names no instrument.
#[test]
fn same_token_on_two_exchanges_is_still_dropped() {
    let mut f = IndmoneyFeed::new("wss://x", "tok");
    f.subscribe_frames(&[
        sub("RELIANCE", "NSE", "2885", FeedMode::Quote),
        sub("RELBSE", "BSE", "2885", FeedMode::Quote),
    ]);
    assert!(f.parse(&frame("quote", "2885", quote())).is_empty());
}

/// An MCX instrument streams as `MCX:<token>` (verified live by the web,
/// openalgo#2529), and its quote packet's `close` is its last price too.
#[test]
fn mcx_streams_on_its_own_prefix() {
    let mut f = IndmoneyFeed::new("wss://x", "tok");
    let crude = sub("CRUDEOIL18DEC26FUT", "MCX", "447552", FeedMode::Quote);
    assert_eq!(
        sent(&f.subscribe_frames(&[crude])),
        [json!({"action":"subscribe","mode":"quote","instruments":["MCX:447552"]})]
    );
    let t = ticks(
        &mut f,
        frame(
            "quote",
            "MCX:447552",
            json!({"open":7790,"high":7820,"low":7781,"close":7806,"prev_close":7795,"volume":4210}),
        ),
    );
    assert_eq!(
        (t[0].exchange.as_str(), t[0].mode, t[0].ltp, t[0].close),
        ("MCX", 2, 7806.0, 7795.0)
    );
}
