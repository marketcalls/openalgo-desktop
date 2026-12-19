//! CoinDCX: the public Socket.IO stream, through the loopback relay
//! (`brokers::coindcx::stream_relay`) built by `CoinDcxBroker::create_feed`
//! as the app builds it. The fake socket `main` is CoinDCX's main stream:
//! the case speaks Engine.IO to the relay (`0{..}` open, `40` connect) and
//! reads the relay's `join` and `leave` events. A new subscription is
//! seeded from the REST price snapshot, which the fake broker API serves.
//! The options stream is a second socket the harness does not have: the
//! relay opens it only for an options channel, which no case joins, so it
//! points at a closed loopback port. The option cases are unit and
//! integration tests (`brokers::coindcx`, `tests/it/broker_coindcx.rs`).

use super::harness::{corpus_cases, Env, Feeds};
use openalgo_desktop_lib::brokers::coindcx::client::Rest;
use openalgo_desktop_lib::brokers::coindcx::stream_relay::Endpoints;
use openalgo_desktop_lib::brokers::coindcx::CoinDcxBroker;
use openalgo_desktop_lib::brokers::types::AuthToken;
use openalgo_desktop_lib::brokers::Broker;
use serde_json::json;
use std::sync::Arc;

fn feeds(env: &Env) -> Feeds {
    env.serve_json(
        "/market_data/v3/current_prices/futures/rt",
        json!({"ts": 1, "vs": 1, "prices": {
            "B-BTC_USDT": {"ls": 100.0, "h": 110.0, "l": 90.0, "pc": 25.0}
        }}),
    );
    env.serve_json(
        "/exchange/ticker",
        json!([{"market": "BTCINR", "last_price": "200", "high": "210", "low": "190",
                "change_24_hour": "0", "bid": "199", "ask": "201"}]),
    );
    let rest = Rest::new(reqwest::Client::new(), env.http_url(), env.http_url());
    let broker = Arc::new(CoinDcxBroker::from_rest(
        rest,
        env.symbols(),
        Endpoints {
            main: env.url("main"),
            options: "ws://127.0.0.1:9/socket.io/?EIO=3&transport=websocket".into(),
            origin: "https://coindcx.com".into(),
        },
    ));
    let auth = AuthToken::new("coindcx-corpus-key:coindcx-corpus-secret");
    let market = broker.create_feed(&auth).expect("CoinDCX's market feed");
    Feeds::boxed(market).with_broker(broker, &auth)
}

corpus_cases!(
    "coindcx",
    feeds,
    [
        futures_quote_ltp_depth,
        spot_ltp_quote,
        depth_reconnect_book_clear
    ]
);
