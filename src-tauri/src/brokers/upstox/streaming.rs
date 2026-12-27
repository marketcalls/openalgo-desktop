//! Upstox Market Data Feed V3 and the portfolio order-update stream (web
//! `streaming/upstox_client.py`, `upstox_adapter.py`,
//! `upstox_order_adapter.py`).
//!
//! * Connect: `GET /v3/feed/market-data-feed/authorize` returns a single-use,
//!   signed `wss://` URL, fetched fresh on every (re)connect in
//!   `BrokerFeed::prepare`; the shared manager then connects to it. The
//!   signed query is never logged.
//! * Subscribe: a BINARY frame holding JSON
//!   `{"guid","method":"sub"|"unsub","data":{"instrumentKeys":[..],"mode"}}`;
//!   OpenAlgo mode 1 is `ltpc`, modes 2 and 3 are `full` (5-level depth),
//!   and a book of 30 levels is `full_d30` (Plus accounts, NSE and NFO, 50
//!   keys a connection: `super::thirty_levels`). Per-mode key caps are
//!   enforced client side.
//! * A `full_d30` key is sent in `full` first (web openalgo#2898): Upstox
//!   ignores a `full_d30` it will not serve and leaves the key in the mode
//!   it was in, so it then streams 5 levels rather than nothing.
//! * Frames: protobuf `FeedResponse` (`super::proto`); prices are rupees.
//!   The feeds map is keyed by instrument key, matched to subscriptions
//!   exactly or by the part after `|`. Ticks are incremental, so each is
//!   merged into the instrument's quote and published from it
//!   (`super::feed_snapshot`, web openalgo#2377).
//! * Upstox holds one mode per key: a mode change is one `sub` in the new
//!   mode, which moves the key, with no unsubscribe between.
//! * Liveness: Upstox sends no application heartbeat; the manager pings
//!   every 30 s and the pongs reach its watchdog as heartbeats.

use super::feed_snapshot::Snapshot;
use super::mapping::{oa_symbol, order_update_status};
use super::proto::{FeedResponse, RequestMode};
use super::thirty_levels::ThirtyLevels;
use crate::brokers::common::streaming::{
    now_ms, ping, BrokerFeed, Ended, FeedEvent, FeedMode, FeedSubscription, Message, OrderUpdate,
    PrepareError, Reconnect, WsRequest, WEB_ORDER_PING_INTERVAL, WEB_PING_TIMEOUT,
};
use crate::brokers::common::symbols::SymbolResolver;
use crate::error::{AppError, Result};
use crate::security::Secret;
use async_trait::async_trait;
use prost::Message as _;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;

/// Authorize call budget (web `HTTP_TIMEOUT`).
const AUTHORIZE_TIMEOUT: Duration = Duration::from_secs(10);
/// Client ping period (web `ping_interval=30`).
const PING_PERIOD: Duration = Duration::from_secs(30);

/// Keys one connection may carry per wire mode (web `MODE_KEY_LIMITS`).
pub fn mode_key_limit(mode: &str) -> usize {
    match mode {
        "ltpc" => 5000,
        "option_greeks" => 3000,
        "full" => 2000,
        "full_d30" => 50,
        _ => 2000,
    }
}

/// Budget once more than one mode is live (web `MODE_COMBINED_LIMITS`).
pub fn mode_combined_limit(mode: &str) -> usize {
    match mode {
        "ltpc" | "option_greeks" => 2000,
        _ => 1500,
    }
}

/// `brexchange|token-after-the-bar` (web `_create_instrument_key`).
pub fn instrument_key(brexchange: &str, token: &str) -> String {
    let t = token.rsplit('|').next().unwrap_or(token);
    format!("{}|{}", brexchange, t)
}

fn guid() -> String {
    uuid::Uuid::new_v4().simple().to_string()[..20].to_string()
}

/// One subscribe / unsubscribe frame.
pub fn sub_frame(method: &str, keys: &[String], mode: Option<&str>) -> Message {
    let mut data = json!({ "instrumentKeys": keys });
    if let (Some(m), "sub") = (mode, method) {
        data["mode"] = json!(m);
    }
    let v = json!({"guid": guid(), "method": method, "data": data});
    Message::Binary(v.to_string().into_bytes())
}

/// URL without its query, for logs (the authorized URL is signed).
fn redact(url: &str) -> &str {
    url.split('?').next().unwrap_or(url)
}

async fn authorize(
    http: &reqwest::Client,
    url: &str,
    token: &Secret,
) -> std::result::Result<String, u16> {
    let resp = http
        .get(url)
        .header("Accept", "application/json")
        .header("Authorization", format!("Bearer {}", token.expose()))
        .timeout(AUTHORIZE_TIMEOUT)
        .send()
        .await
        .map_err(|e| {
            tracing::debug!(
                "Upstox feed authorize failed: {}",
                crate::brokers::common::redact::url_safe_error(&e)
            );
            0u16
        })?;
    let status = resp.status();
    let body: Value = resp.json().await.unwrap_or(Value::Null);
    if !status.is_success() {
        let code = super::mapping::error_code(&body).unwrap_or_default();
        if status.as_u16() == 429 || code.contains("limit") {
            tracing::error!(
                "Upstox refused the feed authorization; Upstox allows 2 market data connections on Standard and 5 on Plus"
            );
        } else if status.as_u16() != 401 {
            tracing::warn!(status = status.as_u16(), code = %code, "Upstox feed authorize refused");
        }
        return Err(status.as_u16());
    }
    body.pointer("/data/authorized_redirect_uri")
        .and_then(Value::as_str)
        .filter(|u| !u.is_empty())
        .map(str::to_string)
        .ok_or_else(|| {
            tracing::error!("Upstox feed authorize returned no socket address");
            0
        })
}

fn refused_login() -> String {
    "Upstox did not accept the stored login for live data. Log in to Upstox again.".into()
}

fn invalid_address() -> AppError {
    AppError::Broker("Upstox sent a live data address OpenAlgo could not use. Try again.".into())
}

/// An authorize endpoint and the token it is called with. Each call hands
/// out a single-use signed socket URL, so it runs before every connect.
#[derive(Clone)]
pub struct Authorizer {
    http: reqwest::Client,
    url: String,
    token: Secret,
}

impl Authorizer {
    /// Market data (`/v3/feed/market-data-feed/authorize`).
    pub fn market(http: reqwest::Client, api_base: &str, token: &str) -> Self {
        Self {
            http,
            url: format!("{}/v3/feed/market-data-feed/authorize", api_base),
            token: Secret::new(token),
        }
    }

    /// Order updates (`/v2/feed/portfolio-stream-feed/authorize`).
    pub fn orders(http: reqwest::Client, api_base: &str, token: &str) -> Self {
        Self {
            http,
            url: format!(
                "{}/v2/feed/portfolio-stream-feed/authorize?update_types=order",
                api_base
            ),
            token: Secret::new(token),
        }
    }

    async fn signed_url(&self) -> std::result::Result<String, u16> {
        authorize(&self.http, &self.url, &self.token).await
    }
}

// ---------------------------------------------------------------------------
// Market data feed
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
struct SubInfo {
    symbol: String,
    exchange: String,
    token: String,
    mode: FeedMode,
}

/// The Upstox market-data `BrokerFeed`.
pub struct UpstoxFeed {
    authorizer: Authorizer,
    /// Signed socket URL from the last `prepare` (single use).
    socket_url: Option<Secret>,
    /// Instrument key -> subscription (bounded by live subscriptions).
    subs: HashMap<String, SubInfo>,
    /// Keys live on the current connection, per wire mode.
    live: HashMap<&'static str, HashSet<String>>,
    /// The merged quote per instrument key (removed with the subscription,
    /// cleared on a new connection).
    snapshots: HashMap<String, Snapshot>,
    /// Whether the account is served 30-level books, for the session.
    thirty_levels: Arc<ThirtyLevels>,
    /// `full_d30` was asked for on this connection, so its close can be
    /// read as a refusal.
    asked_thirty: bool,
}

impl UpstoxFeed {
    pub fn new(authorizer: Authorizer, thirty_levels: Arc<ThirtyLevels>) -> Self {
        Self {
            authorizer,
            socket_url: None,
            subs: HashMap::new(),
            live: HashMap::new(),
            snapshots: HashMap::new(),
            thirty_levels,
            asked_thirty: false,
        }
    }

    /// The Upstox mode `s` streams in.
    fn wire_mode(&self, s: &FeedSubscription) -> &'static str {
        match s.mode {
            FeedMode::Ltp => "ltpc",
            FeedMode::Depth if self.thirty_levels.carries(s) => "full_d30",
            FeedMode::Quote | FeedMode::Depth => "full",
        }
    }

    /// Instruments registered and merged quotes held.
    #[cfg(test)]
    pub(crate) fn held(&self) -> (usize, usize) {
        (self.subs.len(), self.snapshots.len())
    }

    /// Keys of `mode` that fit the per-mode and combined caps (web
    /// `_enforce_key_limits`); the rest are dropped with an error log.
    fn admit(&mut self, mode: &'static str, keys: Vec<String>) -> Vec<String> {
        let already = self.live.get(mode).cloned().unwrap_or_default();
        let mut seen = HashSet::new();
        let mut new_keys: Vec<String> = keys
            .into_iter()
            .filter(|k| !already.contains(k) && seen.insert(k.clone()))
            .collect();
        let limit = mode_key_limit(mode);
        let room = limit.saturating_sub(already.len());
        if new_keys.len() > room {
            tracing::error!(
                "Upstox {} subscription cap reached ({} per connection); dropping {} instrument(s)",
                mode,
                limit,
                new_keys.len() - room
            );
            new_keys.truncate(room);
        }
        let mut modes: HashSet<&str> = self
            .live
            .keys()
            .copied()
            .filter(|m| self.live.get(m).is_some_and(|s| !s.is_empty()))
            .collect();
        modes.insert(mode);
        if modes.len() > 1 {
            let budget = modes
                .iter()
                .map(|m| mode_combined_limit(m))
                .min()
                .unwrap_or(1500);
            let total: usize = self.live.values().map(HashSet::len).sum();
            let room = budget.saturating_sub(total);
            if new_keys.len() > room {
                tracing::error!(
                    "Upstox combined subscription cap reached ({} across modes); dropping {} instrument(s)",
                    budget,
                    new_keys.len() - room
                );
                new_keys.truncate(room);
            }
        }
        // A key holds one mode: a `sub` in this one moves it out of any
        // other (web `upstox_client.subscribe`), so an emptied mode no
        // longer counts towards the combined cap.
        for (m, held) in self.live.iter_mut() {
            if *m != mode {
                for k in &new_keys {
                    held.remove(k);
                }
            }
        }
        self.live
            .entry(mode)
            .or_default()
            .extend(new_keys.iter().cloned());
        new_keys
    }

    fn sub_frames_for(&mut self, mode: &'static str, keys: Vec<String>) -> Vec<Message> {
        let keys = self.admit(mode, keys);
        let sent: &[&str] = match mode {
            "full_d30" if !keys.is_empty() => {
                self.asked_thirty = true;
                &["full", "full_d30"]
            }
            _ => &[mode],
        };
        keys.chunks(mode_key_limit(mode))
            .flat_map(|c| sent.iter().map(|m| sub_frame("sub", c, Some(m))))
            .collect()
    }

    fn find_sub(&self, feed_key: &str) -> Option<(&String, &SubInfo)> {
        if let Some(kv) = self.subs.get_key_value(feed_key) {
            return Some(kv);
        }
        let token = feed_key.rsplit('|').next().unwrap_or(feed_key);
        self.subs
            .iter()
            .find(|(_, s)| s.token == token || s.token == feed_key)
    }

    /// Decode one protobuf frame into events.
    pub fn parse_frame(&mut self, bytes: &[u8]) -> Vec<FeedEvent> {
        let resp = match FeedResponse::decode(bytes) {
            Ok(r) => r,
            Err(e) => {
                tracing::warn!("Upstox feed frame could not be decoded: {}", e);
                return Vec::new();
            }
        };
        if resp.r#type == super::proto::Type::MarketInfo as i32 {
            if let Some(info) = &resp.market_info {
                tracing::debug!(
                    "Upstox market status update for {} segment(s)",
                    info.segment_status.len()
                );
            }
            return Vec::new();
        }
        // web `_build_payload`: a tick is stamped with the broker's
        // `currentTs`, receipt time only when the frame has none (audit P-02).
        let stamped = if resp.current_ts > 0 {
            resp.current_ts
        } else {
            now_ms()
        };
        let mut out = Vec::new();
        for (key, feed) in resp.feeds {
            if feed.request_mode == RequestMode::FullD30 as i32 {
                self.thirty_levels.confirm();
            }
            let Some((ik, sub)) = self.find_sub(&key).map(|(k, s)| (k.clone(), s.clone())) else {
                tracing::debug!("No Upstox subscription for feed key {}", key);
                continue;
            };
            let snapshot = self.snapshots.entry(ik).or_default();
            snapshot.merge(feed.feed_union.as_ref());
            out.extend(snapshot.events(&sub.symbol, &sub.exchange, sub.mode, stamped));
        }
        out
    }
}

#[async_trait]
impl BrokerFeed for UpstoxFeed {
    fn broker(&self) -> &'static str {
        "upstox"
    }

    async fn prepare(&mut self) -> std::result::Result<(), PrepareError> {
        self.socket_url = None;
        match self.authorizer.signed_url().await {
            Ok(url) => {
                tracing::debug!("Upstox feed socket: {}", redact(&url));
                self.socket_url = Some(Secret::new(url));
                Ok(())
            }
            Err(401) => Err(PrepareError::AuthFailed(refused_login())),
            Err(_) => Err(PrepareError::Unavailable),
        }
    }

    fn ws_request(&self) -> Result<WsRequest> {
        let url = self.socket_url.as_ref().ok_or_else(invalid_address)?;
        url.expose().into_client_request().map_err(|_| {
            tracing::error!(
                "Upstox feed socket address is invalid: {}",
                redact(url.expose())
            );
            invalid_address()
        })
    }

    fn on_connected(&mut self) -> Vec<Message> {
        // A new socket carries no subscriptions; the manager re-sends them.
        // A quote merged on the last one is not this session's: the first
        // ticks after a reconnect show only what they carry.
        self.live.clear();
        self.snapshots.clear();
        self.asked_thirty = false;
        Vec::new()
    }

    /// A close with `full_d30` asked for and no 30-level tick yet: the next
    /// connection asks for `full` (`thirty_levels`). A connection the app
    /// ends itself never comes here.
    fn on_ended(&mut self, ended: Ended<'_>) -> Reconnect {
        if matches!(ended, Ended::Closed { .. }) && self.asked_thirty {
            self.thirty_levels.closed_unanswered();
        }
        Reconnect::Backoff
    }

    fn heartbeat(&self) -> Option<(Duration, Message)> {
        Some((PING_PERIOD, Message::Ping(Vec::new())))
    }

    fn subscribe_frames(&mut self, subs: &[FeedSubscription]) -> Vec<Message> {
        let mut by_mode: Vec<(&'static str, Vec<String>)> = Vec::new();
        for s in subs {
            let ik = instrument_key(&s.brexchange, &s.token);
            self.subs.insert(
                ik.clone(),
                SubInfo {
                    symbol: s.symbol.clone(),
                    exchange: s.exchange.clone(),
                    token: s.token.rsplit('|').next().unwrap_or(&s.token).to_string(),
                    mode: s.mode,
                },
            );
            let m = self.wire_mode(s);
            match by_mode.iter_mut().find(|(x, _)| *x == m) {
                Some((_, v)) => v.push(ik),
                None => by_mode.push((m, vec![ik])),
            }
        }
        let mut out = Vec::new();
        for (mode, keys) in by_mode {
            out.extend(self.sub_frames_for(mode, keys));
        }
        out
    }

    fn unsubscribe_frames(&mut self, subs: &[FeedSubscription]) -> Vec<Message> {
        let mut keys = Vec::new();
        for s in subs {
            let ik = instrument_key(&s.brexchange, &s.token);
            self.subs.remove(&ik);
            self.snapshots.remove(&ik);
            for set in self.live.values_mut() {
                set.remove(&ik);
            }
            keys.push(ik);
        }
        if keys.is_empty() {
            return Vec::new();
        }
        vec![sub_frame("unsub", &keys, None)]
    }

    fn mode_change_frames(
        &mut self,
        _old: &FeedSubscription,
        new: &FeedSubscription,
    ) -> Vec<Message> {
        let ik = instrument_key(&new.brexchange, &new.token);
        if let Some(s) = self.subs.get_mut(&ik) {
            s.mode = new.mode;
        }
        // One `sub` in the new mode moves the key (web openalgo#2377): no
        // unsubscribe, so its merged quote stays. A key live in that mode
        // already (Quote and 5-level depth share `full`) sends nothing.
        self.sub_frames_for(self.wire_mode(new), vec![ik])
    }

    fn parse(&mut self, msg: &Message) -> Vec<FeedEvent> {
        match msg {
            Message::Binary(b) => self.parse_frame(b),
            Message::Text(t) => parse_text(t),
            Message::Ping(_) | Message::Pong(_) => vec![FeedEvent::Heartbeat],
            _ => Vec::new(),
        }
    }
}

/// Upstox's JSON status frames (logged; they carry no market data).
fn parse_text(t: &str) -> Vec<FeedEvent> {
    if let Ok(v) = serde_json::from_str::<Value>(t) {
        if v.get("status").and_then(Value::as_str) == Some("failed") {
            let method = v.get("method").and_then(Value::as_str).unwrap_or("request");
            let error = v.get("error").map(|e| e.to_string()).unwrap_or_default();
            tracing::error!(
                "Upstox feed {} failed: {}",
                method,
                crate::brokers::common::redact::url_safe_error(&error)
            );
        }
    }
    Vec::new()
}

// ---------------------------------------------------------------------------
// Order updates (portfolio stream)
// ---------------------------------------------------------------------------

/// Where the order stream connects after `prepare`.
enum OrderTarget {
    /// The single-use signed URL from the authorize call.
    Signed(Secret),
    /// The direct endpoint with the Bearer header (authorize failed).
    Direct,
}

/// The Upstox order-update `BrokerFeed`: no subscriptions, JSON text
/// frames normalised to `OrderUpdate`. `prepare` authorizes (single-use
/// code, so never cached), else falls back to the direct endpoint with the
/// Bearer header, like the web.
pub struct UpstoxOrderFeed {
    authorizer: Authorizer,
    direct_url: String,
    target: Option<OrderTarget>,
    symbols: SymbolResolver,
}

impl UpstoxOrderFeed {
    pub fn new(authorizer: Authorizer, api_base: &str, symbols: SymbolResolver) -> Self {
        let ws_base = api_base
            .replacen("https://", "wss://", 1)
            .replacen("http://", "ws://", 1);
        Self {
            authorizer,
            direct_url: format!(
                "{}/v2/feed/portfolio-stream-feed?update_types=order",
                ws_base
            ),
            target: None,
            symbols,
        }
    }
}

/// web `UpstoxOrderUpdateAdapter.normalize`; `None` for non-order updates.
pub fn normalize_order_update(v: &Value, symbols: &SymbolResolver) -> Option<OrderUpdate> {
    match v.get("update_type").and_then(Value::as_str) {
        None | Some("order") => {}
        Some(_) => return None,
    }
    let s = |k: &str| match v.get(k) {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Null) | None => String::new(),
        Some(other) => other.to_string(),
    };
    let f = |k: &str| match v.get(k) {
        Some(Value::Number(n)) => n.as_f64().unwrap_or(0.0),
        Some(Value::String(t)) => t.parse().unwrap_or(0.0),
        _ => 0.0,
    };
    let i = |k: &str| f(k) as i64;
    let status = order_update_status(&s("status"));
    let quantity = i("quantity");
    let filled = i("filled_quantity");
    let exchange = s("exchange");
    let br = {
        let a = s("trading_symbol");
        if a.is_empty() {
            s("tradingsymbol")
        } else {
            a
        }
    };
    let token = {
        let a = s("instrument_token");
        if a.is_empty() {
            s("instrument_key")
        } else {
            a
        }
    };
    let pending = match i("pending_quantity") {
        0 => (quantity - filled).max(0),
        p => p,
    };
    let product = match s("product").as_str() {
        "D" => "CNC".to_string(),
        "I" => "MIS".to_string(),
        other => other.to_string(),
    };
    let rejection_reason = if status == "rejected" {
        let m = s("status_message");
        if m.is_empty() {
            s("status")
        } else {
            m
        }
    } else {
        String::new()
    };
    Some(OrderUpdate {
        orderid: s("order_id"),
        symbol: if exchange.is_empty() {
            br.clone()
        } else {
            oa_symbol(symbols, &token, &exchange, &br)
        },
        exchange,
        action: s("transaction_type"),
        quantity,
        price: f("price"),
        trigger_price: f("trigger_price"),
        pricetype: s("order_type"),
        product,
        order_status: status,
        filled_quantity: filled,
        pending_quantity: pending,
        average_price: f("average_price"),
        rejection_reason,
        ..OrderUpdate::default()
    })
}

#[async_trait]
impl BrokerFeed for UpstoxOrderFeed {
    fn broker(&self) -> &'static str {
        "upstox"
    }

    async fn prepare(&mut self) -> std::result::Result<(), PrepareError> {
        self.target = Some(match self.authorizer.signed_url().await {
            Ok(url) => OrderTarget::Signed(Secret::new(url)),
            Err(401) => return Err(PrepareError::AuthFailed(refused_login())),
            Err(_) => {
                tracing::warn!("Upstox order stream authorize failed; using the direct endpoint");
                OrderTarget::Direct
            }
        });
        Ok(())
    }

    fn ws_request(&self) -> Result<WsRequest> {
        match self.target.as_ref().ok_or_else(invalid_address)? {
            OrderTarget::Signed(url) => url
                .expose()
                .into_client_request()
                .map_err(|_| invalid_address()),
            OrderTarget::Direct => {
                let mut r = self
                    .direct_url
                    .as_str()
                    .into_client_request()
                    .map_err(|_| invalid_address())?;
                let h = format!("Bearer {}", self.authorizer.token.expose())
                    .parse()
                    .map_err(|_| invalid_address())?;
                r.headers_mut().insert("Authorization", h);
                Ok(r)
            }
        }
    }

    /// The web's order sockets ping every 20 s, answered within 10 s
    /// (`websocket_proxy/order_adapter.py`; Upstox keeps the default).
    fn heartbeat(&self) -> Option<(Duration, Message)> {
        Some((WEB_ORDER_PING_INTERVAL, ping()))
    }

    fn heartbeat_reply_timeout(&self) -> Option<Duration> {
        Some(WEB_PING_TIMEOUT)
    }

    fn subscribe_frames(&mut self, _subs: &[FeedSubscription]) -> Vec<Message> {
        Vec::new()
    }

    fn unsubscribe_frames(&mut self, _subs: &[FeedSubscription]) -> Vec<Message> {
        Vec::new()
    }

    fn parse(&mut self, msg: &Message) -> Vec<FeedEvent> {
        let text = match msg {
            Message::Text(t) => t.clone(),
            Message::Binary(b) => String::from_utf8_lossy(b).into_owned(),
            Message::Ping(_) | Message::Pong(_) => return vec![FeedEvent::Heartbeat],
            _ => return Vec::new(),
        };
        let Ok(v) = serde_json::from_str::<Value>(&text) else {
            return Vec::new();
        };
        normalize_order_update(&v, &self.symbols)
            .map(|u| vec![FeedEvent::OrderUpdate(u)])
            .unwrap_or_default()
    }
}
