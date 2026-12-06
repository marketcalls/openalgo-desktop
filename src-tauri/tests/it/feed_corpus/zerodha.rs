//! Zerodha: the Kite ticker (`brokers::zerodha::streaming::KiteFeed`),
//! which carries order postbacks on the market data socket too.

use super::harness::{corpus_cases, Env, Feeds};
use openalgo_desktop_lib::brokers::types::AuthToken;
use openalgo_desktop_lib::brokers::zerodha::streaming::KiteFeed;
use openalgo_desktop_lib::brokers::zerodha::ZerodhaBroker;
use std::sync::Arc;

pub(super) fn feeds(env: &Env) -> Feeds {
    let symbols = env.symbols();
    Feeds::market(KiteFeed::with_url(
        &env.url("main"),
        "k",
        "t",
        env.symbols(),
    ))
    .with_broker(
        Arc::new(ZerodhaBroker::new(env.symbols())),
        &AuthToken::new("k:t"),
    )
    .with_pool(move |url| Box::new(KiteFeed::with_url(url, "k", "t", symbols.clone())))
}

corpus_cases!(
    "zerodha",
    feeds,
    [
        quote_mode,
        quote_packet_without_time,
        ltp_copy_of_full_carries_ltt,
        quote_and_depth_share_full,
        ltp_mode,
        full_depth_future,
        index_quote,
        index_full,
        two_clients_mode_change,
        reconnect_replays,
        refused_reconnect,
        deliberate_disconnect,
        order_postbacks,
        cds_quote_currency_unit,
        pool_second_connection,
    ]
);
