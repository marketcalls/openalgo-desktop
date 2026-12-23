//! Web test/test_dhan_depth200.py: the wire format and the disconnect
//! codes; the connection limit and the fallbacks are the bridge's and the
//! manager's (`feed::bridge::deep`, `websocket::manager::on_demand_tests`)
//! and run end to end in the feed corpus.

use super::*;
use crate::brokers::common::streaming::FeedMode;

const SEC_ID: u32 = 1333;

/// One bid (41) or ask (51) packet; rows past `rows` are zero padding.
fn side(code: u8, rows: u32, id: u32, start: f64) -> Vec<u8> {
    let step = if code == 41 { -0.05 } else { 0.05 };
    let mut body = Vec::new();
    for i in 0..rows {
        body.extend((start + step * f64::from(i)).to_le_bytes());
        body.extend((10 + i).to_le_bytes());
        body.extend((1 + i).to_le_bytes());
    }
    body.resize(LEVELS * ROW, 0);
    packet(code, id, rows, &body)
}

fn packet(code: u8, id: u32, rows: u32, body: &[u8]) -> Vec<u8> {
    let mut v = u16::try_from(HEADER + body.len())
        .unwrap()
        .to_le_bytes()
        .to_vec();
    v.extend([code, 1]);
    v.extend(id.to_le_bytes());
    v.extend(rows.to_le_bytes());
    v.extend(body);
    v
}

fn bids(rows: u32) -> Vec<u8> {
    side(41, rows, SEC_ID, 1000.0)
}

fn asks(rows: u32) -> Vec<u8> {
    side(51, rows, SEC_ID, 1000.05)
}

fn sub(symbol: &str, exchange: &str, token: &str) -> FeedSubscription {
    FeedSubscription {
        symbol: symbol.into(),
        exchange: exchange.into(),
        token: token.into(),
        brsymbol: symbol.into(),
        brexchange: "NSE_EQ".into(),
        mode: FeedMode::Depth,
        depth: 200,
    }
}

fn subscribed() -> (Dhan200DepthFeed, Vec<Message>) {
    let mut f = Dhan200DepthFeed::new("token", "client");
    f.on_connected();
    let frames = f.subscribe_frames(&[sub("HDFCBANK", "NSE", "1333")]);
    (f, frames)
}

fn book(events: &[FeedEvent]) -> Option<&NormalizedDepth> {
    match events {
        [FeedEvent::Depth(d)] => Some(d),
        [] => None,
        other => panic!("{other:?}"),
    }
}

#[test]
fn the_subscribe_is_flat_and_closing_is_the_unsubscribe() {
    let (mut f, frames) = subscribed();
    let texts: Vec<serde_json::Value> = frames
        .iter()
        .map(|m| serde_json::from_str(m.to_text().unwrap()).unwrap())
        .collect();
    let wanted = json!({"RequestCode": 23, "ExchangeSegment": "NSE_EQ", "SecurityId": "1333"});
    assert_eq!(texts, [wanted]);
    let url = f.ws_request().unwrap().uri().to_string();
    assert_eq!(
        url,
        "wss://full-depth-api.dhan.co/twohundreddepth?token=token&clientId=client&authType=2"
    );
    let held = sub("HDFCBANK", "NSE", "1333");
    assert!(f.unsubscribe_frames(&[held]).is_empty());
    assert!(f.releases_linger() && f.idle_close() == Some(Duration::ZERO));
    // The connection is that instrument's until it closes.
    assert!(f.subscribe_frames(&[sub("TCS", "NSE", "11536")]).is_empty());
    let mut f = Dhan200DepthFeed::new("t", "c");
    assert!(f.subscribe_frames(&[sub("X", "BSE", "500325")]).is_empty());
}

#[test]
fn stacked_sides_give_one_200_level_book() {
    let (mut f, _) = subscribed();
    let events = f.parse_binary(&[bids(200), asks(200)].concat());
    let d = book(&events).expect("a book");
    assert_eq!(
        (d.symbol.as_str(), d.exchange.as_str()),
        ("HDFCBANK", "NSE")
    );
    assert_eq!((d.buy.len(), d.sell.len()), (200, 200));
    let top = &d.buy[0];
    assert_eq!((top.price, top.quantity, top.orders), (1000.0, 10, 1));
    assert_eq!(d.sell[199].quantity, 209);
    assert!(d.absent.contains(QuoteField::Ltp));
}

/// A side carries only the rows its header counts (zero padding is no
/// level), and an empty side is a side: the upper circuit has no sellers.
#[test]
fn both_sides_are_waited_for_and_padding_is_no_level() {
    let (mut f, _) = subscribed();
    assert!(book(&f.parse_binary(&bids(3))).is_none());
    let events = f.parse_binary(&asks(0));
    let d = book(&events).expect("a book");
    assert_eq!((d.buy.len(), d.sell.len()), (3, 0));
    // One side alone brings the book again, with the other as it stood.
    let events = f.parse_binary(&asks(2));
    let d = book(&events).expect("a book");
    assert_eq!((d.buy.len(), d.sell.len()), (3, 2));
}

#[test]
fn truncated_and_foreign_packets_are_ignored() {
    let (mut f, _) = subscribed();
    let foreign = [side(41, 200, 99, 1.0), side(51, 200, 99, 1.0)].concat();
    assert!(f.parse_binary(&foreign).is_empty());
    assert!(f.parse_binary(&bids(200)[..500]).is_empty());
    assert!(
        f.parse_binary(&[0u8; 40]).is_empty(),
        "a length of 0 ends it"
    );
    assert!(f.buy.is_none() && f.sell.is_none());
}

#[test]
fn a_reconnect_forgets_the_old_book() {
    let (mut f, _) = subscribed();
    f.parse_binary(&bids(200));
    f.on_connected();
    assert_eq!(
        f.subscribe_frames(&[sub("HDFCBANK", "NSE", "1333")]).len(),
        1
    );
    assert!(book(&f.parse_binary(&asks(200))).is_none());
}

#[test]
fn a_disconnect_reconnecting_cannot_cure_ends_the_feed() {
    let (mut f, _) = subscribed();
    let mut ended = |reason: u16| f.parse_binary(&packet(50, SEC_ID, 0, &reason.to_le_bytes()));
    for reason in [805, 806, 810] {
        let events = ended(reason);
        assert!(matches!(&events[..], [FeedEvent::Stop(..)]), "{reason}");
    }
    assert_eq!(
        format!("{:?}", ended(806)),
        r#"[Stop(Other, "200-level depth needs the Dhan Data APIs Pro plan")]"#
    );
    assert!(matches!(
        &ended(805)[..],
        [FeedEvent::Stop(StopKind::ConnectionLimit, _)]
    ));
    // An expired token, a server fault and a contract Dhan does not know
    // are retried: the last steps down for its silence.
    for reason in [800, 807, 813, 814] {
        assert!(ended(reason).is_empty(), "{reason}");
    }
    assert!(matches!(
        f.on_ended(Ended::Refused(429)),
        Reconnect::Stop { .. }
    ));
    assert!(matches!(
        f.on_ended(Ended::Refused(500)),
        Reconnect::Backoff
    ));
}
