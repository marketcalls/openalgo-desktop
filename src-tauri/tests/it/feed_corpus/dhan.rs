//! Dhan: the market feed (`DhanFeed`), the depth sockets for 20 levels
//! (`Dhan20DepthFeed`) and 200 (`Dhan200DepthFeed`) and the order-update
//! socket (`DhanOrderFeed`), with the session's `DhanBroker` for its depth
//! levels and exchange refusals.

use super::harness::{corpus_cases, Env, Feeds};
use openalgo_desktop_lib::brokers::dhan::depth200::Dhan200DepthFeed;
use openalgo_desktop_lib::brokers::dhan::streaming::{Dhan20DepthFeed, DhanFeed, DhanOrderFeed};
use openalgo_desktop_lib::brokers::dhan::DhanBroker;
use openalgo_desktop_lib::brokers::types::AuthToken;
use std::sync::Arc;

fn feeds(env: &Env) -> Feeds {
    let broker = Arc::new(DhanBroker::new(env.symbols()));
    let (twenty, two_hundred) = (env.url("depth"), env.url("depth200"));
    Feeds::market(DhanFeed::with_url(&env.url("main"), "t", "c"))
        .with_depth(20, move || Dhan20DepthFeed::with_url(&twenty, "t", "c"))
        .with_depth(200, move || {
            Dhan200DepthFeed::with_url(&two_hundred, "t", "c")
        })
        .with_orders(DhanOrderFeed::with_url(
            &env.url("orders"),
            "t",
            "c",
            env.symbols(),
        ))
        .with_broker(broker, &AuthToken::new("c:::t"))
}

corpus_cases!(
    "dhan",
    feeds,
    [
        quote_previous_close,
        quote_before_previous_close,
        quote_padding_after_the_packet,
        full_depth,
        depth_20_before_and_after_the_quote,
        reconnect_forgets_previous_close,
        order_lifecycle,
        ltp_ticker,
        index_quote,
        future_depth_oi,
        quote_to_depth_mode_change,
        deliberate_disconnect,
        exchange_not_supported,
        decimal_prices,
        oi_high_low_persist,
        depth_20_first_book_beside_5,
        depth_20_held_again_starts_afresh,
        depth_20_socket_down_forgets_its_book,
        depth_20_feed_not_made,
        depth_20_socket_refused,
        depth_20_silent_falls_back,
        depth_200_book,
        depth_200_without_the_plan_serves_20,
        depth_200_fourth_symbol_gets_20,
        depth_in_the_symbol,
    ]
);
