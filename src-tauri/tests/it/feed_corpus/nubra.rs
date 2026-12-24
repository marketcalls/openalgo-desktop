//! Nubra: the price feed (`NubraFeed`) and the order socket
//! (`NubraOrderFeed`), built by `NubraBroker` on the fake broker API: `GET
//! /userinfo` names both fake sockets, as Nubra names its own.

use super::harness::{corpus_cases, Env, Feeds};
use openalgo_desktop_lib::brokers::nubra::NubraBroker;
use openalgo_desktop_lib::brokers::types::AuthToken;
use openalgo_desktop_lib::brokers::Broker;
use serde_json::json;
use std::sync::Arc;

fn feeds(env: &Env) -> Feeds {
    env.serve_json(
        "/userinfo",
        json!({"env_info": {
            "market_v2_ws_url": env.url("main"),
            "order_service_ws_url": env.url("orders"),
        }}),
    );
    let broker = Arc::new(NubraBroker::with_base_url(env.symbols(), env.http_url()));
    let auth = AuthToken::new("nubra-corpus-session");
    Feeds::boxed(broker.create_feed(&auth).expect("the Nubra price feed"))
        .with_order_feed(
            broker
                .create_order_feed(&auth)
                .expect("the Nubra order feed"),
        )
        .with_broker(broker.clone(), &auth)
}

corpus_cases!(
    "nubra",
    feeds,
    [
        index_quote_ltp_bucket,
        equity_depth_orderbook,
        order_lifecycle,
        quote_and_depth_book_clear,
        one_sided_book_clear,
        book_before_price,
        book_first_after_reconnect,
        equity_quote_and_ltp,
        derivative_oi_quote,
        mcx_future_quote,
        quote_new_day,
        mode_change_and_release
    ]
);
