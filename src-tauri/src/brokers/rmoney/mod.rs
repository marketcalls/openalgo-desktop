//! RMoney (web `broker/rmoney`). Since web #2849 it signs in with the
//! Interactive key and secret (`POST /interactive/user/session`, no
//! third-party redirect) on hosts without a port (the `:3000` and `:4000`
//! ports no longer answer), and refuses Market Data keys of another
//! account. RMoney allows one market-data session per key, so quotes,
//! history and the live feed share one (`XtsHooks::one_market_session`).
//! Socket client on `/apimarketdata` (`ws:42-43`), LTP mode on 1501
//! (`ws:65-70`), funds from `ALL|ALL|ALL` (`funds.py:29-38`), margin via
//! `/orders/margindetails` (`margin_api.py`, paced about one call a
//! second), OI merged into multiquotes, order updates on the Interactive
//! socket (`rmoney_order_adapter.py`).

use crate::brokers::common::mapping::Exchange;
use crate::brokers::common::symbols::SymbolResolver;
use crate::brokers::families::xts::{
    BinaryDecoder, EventCode, XtsBroker, XtsConfig, XtsHooks, XtsLogin,
};

pub static CONFIG: XtsConfig = XtsConfig {
    id: "rmoney",
    name: "RMoney",
    base_url: "https://xts.rmoneyindia.co.in",
    interactive_path: "/interactive",
    md_rest_path: "/apibinarymarketdata",
    socket_path: "/apimarketdata/socket.io",
    // The feed's own login is the one quotes and history make (web
    // `shared_feed_token` -> `get_feed_token`, `MARKET_DATA_URL/auth/login`
    // with `source`), shared with them.
    socket_login_path: "/apibinarymarketdata/auth/login",
    socket_login_source: true,
    subscription_path: "/apimarketdata",
    broadcast_mode: "Full",
    login: XtsLogin::Direct,
    supported_exchanges: &[
        Exchange::Nse,
        Exchange::Bse,
        Exchange::Nfo,
        Exchange::Bfo,
        Exchange::NseIndex,
        Exchange::BseIndex,
    ],
    master_segments: &["NSECM", "NSEFO", "BSECM", "BSEFO"],
    stream_mode_codes: [1501, 1501, 1502],
    binary_decoder: Some(BinaryDecoder::Rmoney),
    hooks: XtsHooks {
        funds_balance_header: Some("ALL|ALL|ALL"),
        margin_details: true,
        multiquote_oi: true,
        split_refused_batch: crate::brokers::families::xts::SplitRefused::AlreadySubscribed,
        data_stall_watchdog: false,
        event_code: EventCode::Event,
        text_1105_as_ltp: true,
        text_1105_doubles: true,
        touchline_by_holding: true,
        payload_variants: true,
        oi_events: false,
        price_protection: false,
        answers_as_documented: false,
        // Intraday in 90-day windows; a daily series in one request
        // (`checked_history`, web #2849).
        returns_order_tags: false,
        history_window_days: 90,
        feed_on_stored_session: true,
        one_market_session: true,
        market_account_must_match: true,
        checked_master: true,
        checked_history: true,
        order_socket: true,
    },
};

pub fn broker(symbols: SymbolResolver) -> XtsBroker {
    XtsBroker::new(&CONFIG, symbols)
}
