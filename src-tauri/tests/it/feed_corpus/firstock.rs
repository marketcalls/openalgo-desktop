//! Firstock: one JSON feed for every mode (`brokers::firstock::streaming::
//! FirstockFeed`), on the path the live socket has (`/V2/ws`), and the order
//! updates on a second connection to the same address, as the web opens it.
//!
//! Both are the ones a session gets (`FirstockBroker::create_feed`,
//! `create_order_feed`, the user id and jKey from the session), and the broker
//! wires the bridge as a session does (`Feeds::with_broker`). It reads the
//! fill of a completed order without a price from the order book on the fake
//! broker API (`Broker::complete_order_update`).

use super::harness::{corpus_cases, Env, Feeds};
use openalgo_desktop_lib::brokers::firstock::FirstockBroker;
use openalgo_desktop_lib::brokers::types::AuthToken;
use openalgo_desktop_lib::brokers::Broker;
use serde_json::json;
use std::sync::Arc;

/// The order book of case `order_fill_priced_from_the_book`, as the web's
/// replay is served it (scripts/feed_corpus/web_adapters/firstock.py).
fn order_book() -> serde_json::Value {
    json!({"status": "success", "data": [{
        "orderNumber": "26123100010262", "quantity": "10", "fillShares": "10",
        "averagePrice": "76.95",
    }]})
}

/// The broker with its sockets at the fake `socket`.
fn broker(env: &Env, socket: &str) -> Arc<FirstockBroker> {
    Arc::new(FirstockBroker::with_urls(
        env.symbols(),
        env.http_url(),
        format!("{}/V2/ws", env.url(socket)),
    ))
}

fn feeds(env: &Env) -> Feeds {
    let market = broker(env, "main");
    let auth = AuthToken::new("AB1234:::jk");
    let feed = market.create_feed(&auth).expect("Firstock's market feed");
    let feeds = Feeds::boxed(feed).with_broker(market, &auth);
    if !env.orders() {
        return feeds;
    }
    env.serve_json("/orderBook", order_book());
    let orders = broker(env, "orders").create_order_feed(&auth);
    feeds.with_order_feed(orders.expect("Firstock's order-update feed"))
}

corpus_cases!(
    "firstock",
    feeds,
    [
        quote_before_the_login_answer,
        ltp_then_quote,
        price_without_its_time,
        two_clients_share_a_quote,
        depth_future_book_clear,
        index_quote,
        reconnect_subscribes_again,
        reconnect_starts_afresh,
        order_lifecycle,
        order_fill_priced_from_the_book,
        order_stream_reconnects,
    ]
);
