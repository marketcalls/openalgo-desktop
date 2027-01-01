//! Zebu (MYNT), a Noren member (web `broker/zebu/`). Shoonya's dialect on
//! `go.mynt.in`; MPP on MARKET only, raw tick sizes, exact-name index
//! table, no margin endpoint, single history request.
//!
//! Zebu's BSE file lists no index, as Shoonya's does not, so SENSEX and
//! BANKEX come from the fixed rows Shoonya and TradeSmart use: tokens 1 and
//! 12 are BSE's own index codes, which Flattrade, on the same back end,
//! publishes in its file. The web leaves `BSE_INDEX` out of Zebu's
//! `plugin.json` and master although its quote, history and feed code maps
//! it to `BSE`: a recorded difference (marketcalls/openalgo-desktop#271).

use crate::brokers::common::symbols::SymbolResolver;
use crate::brokers::families::noren::*;

pub static HOOKS: NorenHooks = NorenHooks {
    parse_login: hooks::login_access_token,
    holding_qty: hooks::holding_qty_npoadt1,
    collateral: hooks::collateral_brkcollamt,
    margin_total: hooks::margin_used,
    cancel_error: hooks::cancel_message,
};

pub static CONFIG: NorenConfig = NorenConfig {
    id: "zebu",
    name: "Zebu",
    logo: "/logos/zebu.svg",
    rest_url: "https://go.mynt.in/NorenWClientAPI",
    ws_url: "wss://go.mynt.in/NorenWSAPI/",
    dialect: Dialect::BearerJData,
    chart_dialect: None,
    login: Login::GenAcsTok {
        authorize_url: "https://go.mynt.in/OAuthlogin/authorize/oauth",
    },
    exchanges: NOREN_EXCHANGES,
    master_files: &[
        MasterFile {
            exchange: "NSE",
            url: "https://go.mynt.in/NSE_symbols.txt.zip",
            zipped: true,
        },
        MasterFile {
            exchange: "BSE",
            url: "https://go.mynt.in/BSE_symbols.txt.zip",
            zipped: true,
        },
        MasterFile {
            exchange: "NFO",
            url: "https://go.mynt.in/NFO_symbols.txt.zip",
            zipped: true,
        },
        MasterFile {
            exchange: "CDS",
            url: "https://go.mynt.in/CDS_symbols.txt.zip",
            zipped: true,
        },
        MasterFile {
            exchange: "MCX",
            url: "https://go.mynt.in/MCX_symbols.txt.zip",
            zipped: true,
        },
        MasterFile {
            exchange: "BFO",
            url: "https://go.mynt.in/BFO_symbols.txt.zip",
            zipped: true,
        },
    ],
    tick_rule: TickRule::Raw,
    tick_source: None,
    index_naming: IndexNaming::ExactName,
    bse_indices: BseIndices::Manual,
    nse_index_brexchange: "NSE",
    index_instrument_type: "INDEX",
    nse_all_eq: false,
    bse_drop_without_exchange: false,
    bse_drop_zero_tick: false,
    bfo_naming: BfoNaming::TradingSymbolStem,
    timeframes: TIMEFRAMES_WITH_4H,
    history_window_secs: None,
    eod_index_names: &[],
    eod_index_lookup: false,
    history_repair: false,
    day_end_repair: false,
    currency_bars_scaled: false,
    drop_flat_open_bar: false,
    eod_widen: false,
    strict_candles: false,
    pre_open_from_calendar: None,
    fold_after_close: false,
    drop_holiday_bars: false,
    today_bar_utc: false,
    quote_identity_retries: 0,
    multiquote_batch: 10,
    multiquote_delay_ms: 1000,
    mpp: MppScope::MarketOnly,
    send_mkt_protection: true,
    place_remarks: None,
    modify_market_price_zero: true,
    funds_m2m: FundsM2m::Limits,
    margin: MarginApi::Unsupported,
    margin_mpp: MarginMpp::LtpOrSupplied,
    position_pnl: PositionPnl::NetAverage,
    tradebook_time_only: false,
    tradebook_by_fill: false,
    orderbook_price_fallback: false,
    depth_oi: true,
    feed_oi: FeedOi::TotalInDepth,
    rate: RateLimits {
        order: None,
        data: None,
        quote: None,
        order_shares_data: false,
    },
    persistent_socket: false,
    order_feed_subscribe: true,
    hooks: &HOOKS,
};

pub fn config() -> &'static NorenConfig {
    &CONFIG
}

pub fn broker(symbols: SymbolResolver) -> NorenBroker {
    NorenBroker::new(&CONFIG, symbols)
}
