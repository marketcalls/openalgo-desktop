//! Web `test/test_zerodha_tick_time_2143.py` (openalgo#2534, 33ef372bf):
//! Zerodha ticks carry the exchange's trade time, never the clock. Kite's
//! 44-byte quote packet has no time and no OI; only the 184-byte full
//! packet carries the last traded time (bytes 44-48), OI (48-52) and the
//! exchange time (60-64), all in epoch seconds. So Quote streams Kite's
//! full mode, `ltt` is the last traded time in epoch ms (an index's is the
//! exchange time of its value), `exchange_timestamp` is in ms, and a
//! packet without a time leaves both out. The packets go through the real
//! parser and come out as the 8765 frames the bridge makes of them
//! (`feed::testkit`); which holders the bridge serves is in the corpus
//! (`feed_corpus/zerodha/quote_mode`, `ltp_copy_of_full_carries_ltt`).
//!
//! The web test's future token is not in the recorded master; the
//! master's NIFTY future carries the same values here.

use super::*;
use crate::brokers::common::streaming::QuoteField;
use crate::feed::testkit::Frames;
use crate::feed::Mode;

const FUT: (&str, &str) = ("NIFTY27OCT26FUT", "NFO");
const FUT_TOKEN: i32 = 10_011_906;
const INDEX_TOKEN: i32 = 256_265;
const LAST_TRADE_TIME: u32 = 1_795_425_800;
const EXCHANGE_TS: u32 = 1_795_425_819;
const INDEX_TS: u32 = 1_795_425_821;
const OI: u32 = 4_932_265;

/// The web test's `QUOTE_PART`: token, ltp, ltq, atp, volume, buy qty,
/// sell qty, open, high, low, close.
fn quote_part() -> Vec<u8> {
    ints(&[
        FUT_TOKEN, 2_539_500, 65, 2_559_263, 4_688_645, 83_395, 107_575, 2_596_900, 2_600_000,
        2_537_750, 2_577_530,
    ])
}

/// The web test's `FULL`: the quote part, the OI block with both times,
/// ten book levels.
fn full() -> Vec<u8> {
    let mut p = quote_part();
    for v in [LAST_TRADE_TIME, OI, 5_100_000, 4_800_000, EXCHANGE_TS] {
        p.extend(v.to_be_bytes());
    }
    for i in 0..10u32 {
        p.extend((100 + i).to_be_bytes());
        p.extend((2_539_000 + i).to_be_bytes());
        p.extend(1u16.to_be_bytes());
        p.extend(0u16.to_be_bytes());
    }
    p
}

fn ltp_packet() -> Vec<u8> {
    ints(&[FUT_TOKEN, 2_539_500])
}

/// The web test's `INDEX_FULL`: token, ltp, high, low, open, close, change,
/// exchange time.
fn index_full() -> Vec<u8> {
    let mut p = index_quote();
    p.extend(INDEX_TS.to_be_bytes());
    p
}

fn index_quote() -> Vec<u8> {
    ints(&[
        INDEX_TOKEN,
        2_540_000,
        2_550_000,
        2_530_000,
        2_535_000,
        2_545_000,
        -5_000,
    ])
}

fn feed(symbol: (&str, &str), mode: FeedMode) -> KiteFeed {
    let mut f = KiteFeed::new("k", "t", master());
    f.subscribe_frames(&[sub(symbol.0, symbol.1, mode)]);
    f
}

fn texts(frames: &[Message]) -> Vec<Value> {
    frames
        .iter()
        .map(|m| serde_json::from_str(m.to_text().unwrap()).unwrap())
        .collect()
}

fn parse(f: &mut KiteFeed, packet: Vec<u8>) -> Vec<FeedEvent> {
    f.parse(&Message::Binary(frame(&[packet])))
}

/// The one frame a holder at `mode` gets.
fn one(events: &[FeedEvent], mode: Mode) -> Value {
    match Frames::new("zerodha").at(events, mode).as_slice() {
        [d] => d.clone(),
        other => panic!("one frame at {:?}: {:?}", mode, other),
    }
}

fn ms(seconds: u32) -> i64 {
    i64::from(seconds) * 1000
}

/// Web test_quote_subscription_streams_kite_full_mode.
#[test]
fn quote_subscription_streams_kite_full_mode() {
    let mut f = KiteFeed::new("k", "t", master());
    assert_eq!(
        texts(&f.subscribe_frames(&[sub(FUT.0, FUT.1, FeedMode::Quote)])),
        [
            serde_json::json!({"a": "subscribe", "v": [FUT_TOKEN]}),
            serde_json::json!({"a": "mode", "v": ["full", [FUT_TOKEN]]}),
        ]
    );
    // Quote and Depth are one Kite mode: a move between them sends nothing.
    assert!(f
        .mode_change_frames(
            &sub(FUT.0, FUT.1, FeedMode::Quote),
            &sub(FUT.0, FUT.1, FeedMode::Depth)
        )
        .is_empty());
}

/// Web test_ltp_subscription_stays_on_kite_ltp_mode.
#[test]
fn ltp_subscription_stays_on_kite_ltp_mode() {
    let mut f = KiteFeed::new("k", "t", master());
    assert_eq!(
        texts(&f.subscribe_frames(&[sub(FUT.0, FUT.1, FeedMode::Ltp)]))[1],
        serde_json::json!({"a": "mode", "v": ["ltp", [FUT_TOKEN]]})
    );
    assert_eq!(
        texts(&f.mode_change_frames(
            &sub(FUT.0, FUT.1, FeedMode::Ltp),
            &sub(FUT.0, FUT.1, FeedMode::Quote)
        )),
        [serde_json::json!({"a": "mode", "v": ["full", [FUT_TOKEN]]})]
    );
}

/// Web test_quote_tick_carries_trade_time_and_oi: a Quote holder's frame
/// of a full packet has the trade time, the exchange time in ms and the
/// OI, and no book.
#[test]
fn quote_tick_carries_trade_time_and_oi() {
    let mut f = feed(FUT, FeedMode::Quote);
    let quote = one(&parse(&mut f, full()), Mode::Quote);
    assert_eq!(quote["ltt"], ms(LAST_TRADE_TIME));
    assert_eq!(quote["exchange_timestamp"], ms(EXCHANGE_TS));
    assert_eq!(quote["oi"], OI);
    assert!(quote.get("depth").is_none(), "{}", quote);
}

/// Web test_depth_and_ltp_fan_out_carry_trade_time: the Depth frame and
/// the LTP frame cut from the same full packet both carry the trade time.
#[test]
fn depth_and_ltp_fan_out_carry_trade_time() {
    let mut f = feed(FUT, FeedMode::Depth);
    let events = parse(&mut f, full());
    let depth = one(&events, Mode::Depth);
    let ltp = one(&events, Mode::Ltp);
    assert_eq!(depth["ltt"], ms(LAST_TRADE_TIME));
    assert_eq!(depth["depth"]["buy"].as_array().map(Vec::len), Some(5));
    assert_eq!(ltp["ltt"], ms(LAST_TRADE_TIME));
    assert!(ltp.get("exchange_timestamp").is_none(), "{}", ltp);
}

/// Web test_packet_without_time_has_no_ltt (its quote_packet and
/// ltp_packet cases): neither time is made up from the clock; the receipt
/// time stays as `timestamp`.
#[test]
fn packet_without_time_has_no_ltt() {
    for (packet, held) in [
        (quote_part(), FeedMode::Quote),
        (ltp_packet(), FeedMode::Ltp),
    ] {
        let mut f = feed(FUT, held);
        let events = parse(&mut f, packet);
        let FeedEvent::Tick(t) = &events[0] else {
            panic!("{:?}", events)
        };
        assert!(!t.knows(QuoteField::LastTradeTime), "{:?}", held);
        assert_eq!(t.extras.exchange_time_ms, None);
        for mode in [Mode::Ltp, Mode::Quote] {
            for d in Frames::new("zerodha").at(&events, mode) {
                assert!(d.get("ltt").is_none(), "{:?} {:?}: {}", held, mode, d);
                assert!(d.get("exchange_timestamp").is_none(), "{}", d);
                assert!(d["timestamp"].as_i64() > Some(0), "{}", d);
            }
        }
    }
}

/// Web test_index_full_tick_ltt_is_its_exchange_time.
#[test]
fn index_full_tick_ltt_is_its_exchange_time() {
    let mut f = feed(("NIFTY", "NSE_INDEX"), FeedMode::Quote);
    let quote = one(&parse(&mut f, index_full()), Mode::Quote);
    assert_eq!(quote["ltt"], ms(INDEX_TS));
    assert_eq!(quote["exchange_timestamp"], ms(INDEX_TS));
}

/// Web test_index_quote_packet_has_no_ltt.
#[test]
fn index_quote_packet_has_no_ltt() {
    let mut f = feed(("NIFTY", "NSE_INDEX"), FeedMode::Quote);
    let quote = one(&parse(&mut f, index_quote()), Mode::Quote);
    assert!(quote.get("ltt").is_none(), "{}", quote);
    assert!(quote.get("exchange_timestamp").is_none(), "{}", quote);
}
