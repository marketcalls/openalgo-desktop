//! The Nubra cases of the web's `test/test_order_update_adapters.py`
//! (openalgo#2928) and the decoding of a frame. What needs a server is in
//! `tests/it/brokers_direct_batch_b/nubra_feed.rs`.

use super::super::order_frames::{self, order_status};
use super::*;
use crate::brokers::nubra::tests::{hexframe, symbols};
use crate::brokers::nubra::NubraBroker;

#[test]
fn the_order_feed_subscribes_and_reads_only_its_updates() {
    let broker = NubraBroker::with_base_url(symbols(), "http://127.0.0.1:1");
    let mut f = NubraOrderFeed::new(broker.api, AuthToken::new("a b"), symbols());
    assert!(f.ws_request().is_err(), "no address before one is read");
    let subscribe = "subscribe a b direct_intent notification";
    assert_eq!(f.on_connected(), [Message::Text(subscribe.into())]);
    for text in ["OK", "subscribed"] {
        assert!(f.parse(&Message::Text(text.into())).is_empty());
    }
    // A price frame is no order update.
    let foreign = Message::Binary(hexframe("market_every_field"));
    assert!(f.parse(&foreign).is_empty());
    assert!(f.parse(&Message::Binary(vec![1, 2, 3])).is_empty());
    let events = f.parse(&Message::Binary(hexframe("order")));
    assert!(matches!(&events[..], [FeedEvent::OrderUpdate(u)] if u.orderid == "1234567890"));
    assert!(matches!(
        f.parse(&Message::Text("Invalid Token".into()))[..],
        [FeedEvent::AuthFailed(_)]
    ));
    assert_eq!(f.heartbeat(), Some((Duration::from_secs(20), ping())));
    assert_eq!(f.heartbeat_reply_timeout(), Some(Duration::from_secs(10)));
    assert!(f.is_auth_failure(Some(440)) && !f.is_auth_failure(Some(503)));
}

#[test]
fn order_updates_decode_and_resolve() {
    let s = symbols();
    let u = decode_order_update(&hexframe("order"), &s).unwrap();
    assert_eq!(u.orderid, "1234567890");
    assert_eq!(
        (u.symbol.as_str(), u.exchange.as_str()),
        ("RELIANCE", "NSE")
    );
    assert_eq!(
        (u.action.as_str(), u.order_status.as_str()),
        ("BUY", "complete")
    );
    assert_eq!((u.pricetype.as_str(), u.product.as_str()), ("LIMIT", "MIS"));
    assert_eq!(
        (u.quantity, u.filled_quantity, u.pending_quantity),
        (10, 10, 0)
    );
    assert_eq!(u.price, 1427.0);
    // tradeFill price wins over the average.
    assert_eq!(u.average_price, 1426.55);
    assert_eq!(u.rejection_reason, "");

    let r = decode_order_update(&hexframe("order_rejected"), &s).unwrap();
    assert_eq!(r.order_status, "rejected");
    assert_eq!(r.rejection_reason, "Insufficient funds");
    // Known ref id: the OpenAlgo symbol from the master contract.
    assert_eq!(
        (r.symbol.as_str(), r.exchange.as_str()),
        ("NIFTY27OCT2625000CE", "NFO")
    );
    // Unknown ref id: the broker symbol, exchange folded for an option.
    let unknown = decode_order_update(&hexframe("order_rejected"), &SymbolResolver::new()).unwrap();
    assert_eq!(
        (unknown.symbol.as_str(), unknown.exchange.as_str()),
        ("NIFTY26OCT25000CE", "NFO")
    );
    assert_eq!(
        (r.action.as_str(), r.product.as_str(), r.pricetype.as_str()),
        ("SELL", "CNC", "MARKET")
    );
    assert_eq!(r.pending_quantity, 5);
    assert_eq!(order_status(4), "trigger pending");
    assert_eq!(order_status(6), "expired");
    assert_eq!(order_status(99), "open");
}

#[test]
fn wire_walker_handles_truncation() {
    assert!(order_frames::decode_fields(&[0x08]).is_none());
    assert!(order_frames::decode_fields(&[0x0a, 0x05, 0x01]).is_none());
    assert!(order_frames::decode_fields(&[0x0b]).is_none());
    let f = order_frames::decode_fields(&[0x08, 0x96, 0x01, 0x15, 1, 0, 0, 0]).unwrap();
    assert_eq!(order_frames::first_int(&f, 1), 150);
    assert_eq!(order_frames::first_int(&f, 2), 1);
    assert_eq!(order_frames::first_str(&f, 9), "");
}
