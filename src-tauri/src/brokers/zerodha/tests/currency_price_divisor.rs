//! Web `test/test_zerodha_currency_price_divisor.py` (openalgo#2829,
//! `486fae864`): Kite divides an int32 price by 100 for most segments, by
//! 10^7 for currencies (cds) and by 10^4 for BCD and NCO, the segment being
//! the instrument token's low byte. Quantities, volume and OI are never
//! scaled. The desktop already scaled CDS and BCD; NCO (segment 12) is new.
//!
//! The tokens are the web test's (`1234 << 8 | segment`): they are not in
//! the recorded master, so the subscriptions are written by hand.

use super::*;
use crate::brokers::common::streaming::NormalizedTick;
use crate::brokers::zerodha::streaming::price_divisor;

const CDS_TOKEN: u32 = (1234 << 8) | 3;
const BCD_TOKEN: u32 = (1234 << 8) | 6;
const NCO_TOKEN: u32 = (1234 << 8) | 12;
const NSE_TOKEN: u32 = (1234 << 8) | 1;

fn sub_token(token: u32, exchange: &str, mode: FeedMode) -> FeedSubscription {
    FeedSubscription {
        symbol: "TEST".into(),
        exchange: exchange.into(),
        token: format!("{}::::1234", token),
        brsymbol: "TEST".into(),
        brexchange: exchange.into(),
        mode,
        depth: 5,
    }
}

fn parsed(token: u32, exchange: &str, mode: FeedMode, packet: Vec<u8>) -> Vec<FeedEvent> {
    let mut f = KiteFeed::new("k", "t", master());
    f.subscribe_frames(&[sub_token(token, exchange, mode)]);
    f.parse(&Message::Binary(frame(&[packet])))
}

fn tick(events: &[FeedEvent]) -> NormalizedTick {
    match events.first() {
        Some(FeedEvent::Tick(t)) => t.clone(),
        other => panic!("a tick expected: {:?}", other),
    }
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-9
}

/// `test_ltp_packet_divisor_by_segment`.
#[test]
fn ltp_packet_divisor_by_segment() {
    for (token, exchange, raw, expected) in [
        (CDS_TOKEN, "CDS", 832_575_000_i32, 83.2575),
        (BCD_TOKEN, "BCD", 832_575, 83.2575),
        (NCO_TOKEN, "NCO", 832_575, 83.2575),
        (NSE_TOKEN, "NSE", 2_450_050, 24_500.5),
    ] {
        let mut p = token.to_be_bytes().to_vec();
        p.extend(raw.to_be_bytes());
        let t = tick(&parsed(token, exchange, FeedMode::Ltp, p));
        assert!(close(t.ltp, expected), "{exchange}: {}", t.ltp);
        assert_eq!(t.mode, 1, "{exchange}");
    }
    assert_eq!(price_divisor(NCO_TOKEN), 10_000.0);
}

/// The quote part of a CDS packet: token, ltp, ltq, atp, volume, buy qty,
/// sell qty, open, high, low, close.
fn cds_quote() -> Vec<u8> {
    let mut p = CDS_TOKEN.to_be_bytes().to_vec();
    p.extend(ints(&[
        832_575_000,
        7,
        832_500_000,
        123_456,
        1000,
        2000,
        832_000_000,
        833_000_000,
        831_000_000,
        831_500_000,
    ]));
    p
}

/// `test_cds_quote_packet_scales_prices_not_quantities`.
#[test]
fn cds_quote_packet_scales_prices_not_quantities() {
    let p = cds_quote();
    assert_eq!(p.len(), 44);
    let t = tick(&parsed(CDS_TOKEN, "CDS", FeedMode::Quote, p));
    assert!(close(t.ltp, 83.2575));
    assert!(close(t.average_price, 83.25));
    assert!(close(t.open, 83.2) && close(t.high, 83.3));
    assert!(close(t.low, 83.1) && close(t.close, 83.15));
    assert_eq!(t.last_quantity, 7);
    assert_eq!(t.volume, 123_456);
    assert_eq!((t.total_buy_quantity, t.total_sell_quantity), (1000, 2000));
}

/// `test_cds_full_packet_scales_depth_prices_not_quantities`.
#[test]
fn cds_full_packet_scales_depth_prices_not_quantities() {
    let mut p = cds_quote();
    // Last trade time, OI, OI day high, OI day low, exchange time.
    p.extend(ints(&[1_795_425_800, 5000, 5100, 4900, 1_795_425_819]));
    for side in 0..2i32 {
        for i in 0..5i32 {
            p.extend((10 * (i + 1) as u32).to_be_bytes());
            p.extend((832_500_000 + side * 100_000 + i * 25_000).to_be_bytes());
            p.extend((i as u16 + 1).to_be_bytes());
            p.extend([0u8, 0]);
        }
    }
    assert_eq!(p.len(), 184);
    let events = parsed(CDS_TOKEN, "CDS", FeedMode::Depth, p);
    let t = tick(&events);
    assert_eq!(t.oi, 5000, "OI is not scaled");
    let depth = events
        .iter()
        .find_map(|e| match e {
            FeedEvent::Depth(d) => Some(d.clone()),
            _ => None,
        })
        .expect("a depth");
    assert!(close(depth.buy[0].price, 83.25));
    assert!(close(depth.buy[4].price, 83.26));
    assert!(close(depth.sell[0].price, 83.26));
    assert_eq!(depth.buy[0].quantity, 10);
    assert_eq!(depth.sell[4].quantity, 50);
    assert_eq!(depth.buy[2].orders, 3);
}
