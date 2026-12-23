//! RMoney: the XTS market data feed with its own configuration
//! (`brokers::rmoney::CONFIG`; the family's feed in [`super::xts`]), and,
//! alone in the family, order updates on the interactive socket.

use super::harness::{corpus_cases, Env, Feeds};
use openalgo_desktop_lib::brokers::rmoney::CONFIG;

fn feeds(env: &Env) -> Feeds {
    super::xts::feeds(&CONFIG, env).with_order_feed(super::xts::order_feed(&CONFIG, env))
}

corpus_cases!(
    "rmoney",
    feeds,
    [
        depth_five_and_clear,
        depth_five_beside_twenty,
        depth_thirty_and_fifty_refused,
        depth_twenty,
        depth_zero_slots_kept,
        event_name_supplies_the_code,
        future_depth_oi,
        index_quote_root,
        index_quote_touchline,
        ltp_equity_and_index,
        order_lifecycle,
        payload_bids_cleared_asks_kept,
        payload_book_info_clear,
        payload_keys,
        payload_nested_book,
        payload_no_side_keeps_the_book,
        payload_one_side_keeps_the_other,
        payload_one_sided_book,
        payload_touchline_info_clear,
        payload_touchline_lists_clear,
        quote_partial_keeps_the_quote,
        quote_root,
        quote_touchline,
        reconnect_replays,
        server_disconnect_reconnects,
        subscribe_refused_by_the_broker,
        text_1105,
        unsubscribe_keeps_the_others,
    ]
);
