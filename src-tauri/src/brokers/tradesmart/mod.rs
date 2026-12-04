//! TradeSmart (Noren v2), a Noren member (web `broker/tradesmart/`).
//! Bearer dialect on `/NorenWClientAPIv2`, `remarks:"openalgo"` and no
//! `mkt_protection` on PlaceOrder, always-convert MPP, per-leg
//! `GetOrderMargin`, funds M2M from the position book, no 4h history,
//! a two-bucket rate limiter, order updates pushed without `{"t":"o"}`.
//! Its master (web #2475) types every NSE row and both index exchanges EQ,
//! skips the BSE placeholder rows that carry no tick size, reads the BFO
//! underlying from the trading symbol's stem, and stores every tick size
//! as the files give it, in rupees. Intraday history leaves out the flat
//! pre-open bar opening each session, and daily index history asks
//! `/GetSecurityInfo` for the name `/EODChartData` takes.

use crate::brokers::common::symbols::SymbolResolver;
use crate::brokers::families::noren::*;

pub static HOOKS: NorenHooks = NorenHooks {
    parse_login: hooks::login_any,
    holding_qty: hooks::holding_qty_npoad,
    collateral: hooks::collateral_brkcollamt,
    margin_total: hooks::order_margin,
    cancel_error: hooks::cancel_emsg,
};

pub static CONFIG: NorenConfig = NorenConfig {
    id: "tradesmart",
    name: "TradeSmart",
    logo: "/logos/tradesmart.svg",
    rest_url: "https://v2api.tradesmartonline.in/NorenWClientAPIv2",
    ws_url: "wss://v2api.tradesmartonline.in/NorenWSAPI/",
    dialect: Dialect::BearerJData,
    chart_dialect: None,
    login: Login::GenAcsTok {
        authorize_url: "https://v2api.tradesmartonline.in/OAuthlogin/authorize/oauth",
    },
    exchanges: NOREN_EXCHANGES,
    master_files: &[
        MasterFile {
            exchange: "NSE",
            url: "https://v2api.tradesmartonline.in/NSE_symbols.txt.zip",
            zipped: true,
        },
        MasterFile {
            exchange: "BSE",
            url: "https://v2api.tradesmartonline.in/BSE_symbols.txt.zip",
            zipped: true,
        },
        MasterFile {
            exchange: "NFO",
            url: "https://v2api.tradesmartonline.in/NFO_symbols.txt.zip",
            zipped: true,
        },
        MasterFile {
            exchange: "CDS",
            url: "https://v2api.tradesmartonline.in/CDS_symbols.txt.zip",
            zipped: true,
        },
        MasterFile {
            exchange: "MCX",
            url: "https://v2api.tradesmartonline.in/MCX_symbols.txt.zip",
            zipped: true,
        },
        MasterFile {
            exchange: "BFO",
            url: "https://v2api.tradesmartonline.in/BFO_symbols.txt.zip",
            zipped: true,
        },
    ],
    tick_rule: TickRule::Raw,
    tick_source: None,
    index_naming: IndexNaming::StripAndOverride,
    bse_indices: BseIndices::Manual,
    nse_index_brexchange: "NSE_INDEX",
    index_instrument_type: "EQ",
    nse_all_eq: true,
    bse_drop_without_exchange: false,
    bse_drop_zero_tick: true,
    bfo_naming: BfoNaming::TradingSymbolStem,
    timeframes: TIMEFRAMES_NO_4H,
    history_window_secs: None,
    eod_index_names: &[],
    eod_index_lookup: true,
    // TPSeries sends the NSE 15:20 closing-session bar with negative volume
    // (BHEL 1m 30-11-2026 intv=-6,740,114), which /trading refuses as an
    // invalid candle; the web repairs it as for Shoonya.
    history_repair: true,
    day_end_repair: false,
    drop_flat_open_bar: true,
    eod_widen: false,
    // A bar sent without a price is dropped, not charted at 0 (web
    // tradesmart `_candle_price`).
    strict_candles: true,
    // TPSeries sends bars the market calendar puts outside the session (the
    // Muhurat pre-open minutes, a BSE 15m and 1h bar at 14:15 on a 14:20
    // open, a CDS bar at the 15:30 close, BFO 1m at 09:09 and 15:41), and
    // /trading refuses a whole history it derives 2m, 45m, 3h or 4h from
    // over one such bar (web tradesmart `_fit_to_session`).
    pre_open_from_calendar: true,
    fold_after_close: true,
    today_bar_utc: true,
    quote_identity_retries: 0,
    multiquote_batch: 10,
    multiquote_delay_ms: 0,
    mpp: MppScope::AlwaysConvert,
    send_mkt_protection: false,
    place_remarks: Some("openalgo"),
    modify_market_price_zero: false,
    funds_m2m: FundsM2m::PositionBook,
    margin: MarginApi::PerLeg,
    margin_mpp: MarginMpp::LtpOrSupplied,
    position_pnl: PositionPnl::RealisedPlusUnrealised,
    tradebook_time_only: false,
    tradebook_by_fill: false,
    orderbook_price_fallback: true,
    depth_oi: true,
    feed_oi: FeedOi::NativeFromQuote,
    // Web `broker/tradesmart/api/rate_limiter.py`: orders, history, books
    // and funds share one non-quote budget; quotes have their own (BRL-07).
    rate: RateLimits {
        order: None,
        data: Some(Window {
            per_second: 8,
            per_minute: 110,
        }),
        quote: Some(Window {
            per_second: 90,
            per_minute: 5400,
        }),
        order_shares_data: true,
    },
    persistent_socket: false,
    order_feed_subscribe: false,
    hooks: &HOOKS,
};

pub fn config() -> &'static NorenConfig {
    &CONFIG
}

pub fn broker(symbols: SymbolResolver) -> NorenBroker {
    NorenBroker::new(&CONFIG, symbols)
}

#[cfg(test)]
mod tests;
