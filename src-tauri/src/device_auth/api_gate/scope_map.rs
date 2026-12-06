//! The scope each `/api/v1` endpoint needs from a device, and the ones
//! devices never use: the web's map verbatim (`utils/device_auth/
//! api_scope_map.py`, keys in Flask's rule syntax), so a web change carries
//! over by diff (design 7.1). Desktop serves 71 of its 77 pairs: not the
//! six Portfolio and SIP Backtester pairs (out of scope), which a device
//! meets as the router's 404, exactly as the app probes for them.

use crate::device_auth::Scope;

/// What a device needs for one endpoint.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Required {
    /// This permission.
    Scope(Scope),
    /// Any one granted permission (`/api/v1/ping`).
    Any,
    /// Devices may not use it at all (and every endpoint not in the map).
    NotForDevices,
}

const P: &str = "/api/v1/";

/// `write:orders` (POST).
pub const WRITE_ORDERS: [&str; 17] = [
    "placeorder",
    "placesmartorder",
    "modifyorder",
    "cancelorder",
    "closeposition",
    "cancelallorder",
    "basketorder",
    "splitorder",
    "optionsorder",
    "optionsmultiorder",
    "placegttorder",
    "modifygttorder",
    "cancelgttorder",
    "strategy/start",
    "strategy/stop",
    "strategy/close_all",
    "strategy/close_leg",
];

/// `read:account` (POST).
pub const READ_ACCOUNT: [&str; 17] = [
    "funds",
    "orderbook",
    "tradebook",
    "positionbook",
    "holdings",
    "orderstatus",
    "openposition",
    "margin",
    "analyzer",
    "gttorderbook",
    "pnl/symbols",
    "portfolio/holdings",
    "strategy/list",
    "strategy/status",
    "strategy/runs",
    "strategy/orders",
    "strategy/events",
];

/// `read:market` (POST).
pub const READ_MARKET_POST: [&str; 20] = [
    "quotes",
    "multiquotes",
    "depth",
    "history",
    "intervals",
    "symbol",
    "search",
    "expiry",
    "optionsymbol",
    "optionchain",
    "optiongreeks",
    "multioptiongreeks",
    "syntheticfuture",
    "market/holidays",
    "market/timings",
    "charges",
    "portfolio/backtest",
    "portfolio/tearsheet",
    "sip/backtest",
    "sectorrotation",
];

/// `read:market` (GET).
pub const READ_MARKET_GET: [&str; 5] = [
    "ticker/<string:symbol>",
    "instruments",
    "portfolio/benchmarks",
    "sip/frequencies",
    "sectorrotation/options",
];

/// Never for devices (the web's `NOT_FOR_DEVICES`).
pub const NOT_FOR_DEVICES: [(&str, &str); 17] = [
    ("analyzer/toggle", "POST"),
    ("telegram/config", "GET"),
    ("telegram/config", "POST"),
    ("telegram/start", "POST"),
    ("telegram/stop", "POST"),
    ("telegram/webhook", "POST"),
    ("telegram/users", "GET"),
    ("telegram/broadcast", "POST"),
    ("telegram/stats", "GET"),
    ("telegram/preferences", "GET"),
    ("telegram/preferences", "POST"),
    ("telegram/notify", "POST"),
    ("whatsapp/notify", "POST"),
    ("slack/notify", "POST"),
    ("discord/notify", "POST"),
    ("chart", "GET"),
    ("chart", "POST"),
];

/// A route as the map keys it: no trailing slash, and an axum `{symbol}`
/// written in Flask's syntax (`<string:symbol>`).
pub fn normalize_rule(rule: &str) -> String {
    let trimmed = match rule.trim_end_matches('/') {
        "" => "/",
        t => t,
    };
    trimmed.replace("{symbol}", "<string:symbol>")
}

/// What a device needs for `rule` (as routed) and `method`: unmapped
/// endpoints, `HEAD` and every other method are not for devices.
pub fn required_scope(rule: &str, method: &str) -> Required {
    let rule = normalize_rule(rule);
    let Some(name) = rule.strip_prefix(P) else {
        return Required::NotForDevices;
    };
    match method {
        "POST" if name == "ping" => Required::Any,
        "POST" if WRITE_ORDERS.contains(&name) => Required::Scope(Scope::WriteOrders),
        "POST" if READ_ACCOUNT.contains(&name) => Required::Scope(Scope::ReadAccount),
        "POST" if READ_MARKET_POST.contains(&name) => Required::Scope(Scope::ReadMarket),
        "GET" if READ_MARKET_GET.contains(&name) => Required::Scope(Scope::ReadMarket),
        _ => Required::NotForDevices,
    }
}

#[cfg(test)]
mod tests;
