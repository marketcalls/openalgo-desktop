//! Firstock adapter (web `broker/firstock/**`, audit Part D "Firstock").
//!
//! Firstock speaks the Noren vocabulary (`C/M/I`, `MKT/LMT/SL-LMT/SL-MKT`,
//! `B/S`, Noren statuses) over its own transport: JSON bodies at
//! `https://api.firstock.in/V1/<camelCase>` carrying `jKey` and `userId`,
//! `{"status":"success","data":..}` / `{"status":"failed","error":{..}}`
//! envelopes, and a WebSocket with the token in the URL. It reuses the
//! Noren enum maps and MPP; it shares neither the request layer nor the
//! feed.
//!
//! Credentials as on the web: API key = vendor code (`<USERID>_API`), API
//! secret = the Firstock API key; the trader signs in with user id,
//! password and TOTP. The stored token is `userId:::susertoken`.

pub mod data;
mod gtt;
mod history;
pub mod mapping;
pub mod master_contract;
mod order_stream;
pub mod orders;
#[cfg(test)]
mod slm_tests;
pub mod streaming;
#[cfg(test)]
mod testkit;
#[cfg(test)]
mod tests;

use crate::brokers::common::history::SessionReader;
use crate::brokers::common::http;
use crate::brokers::common::mapping::{Exchange, Product};
use crate::brokers::common::outcome;
use crate::brokers::common::ratelimit::Pacer;
use crate::brokers::common::streaming::{BrokerFeed, OrderFeed, OrderUpdate};
use crate::brokers::common::symbols::SymbolResolver;
use crate::brokers::families::noren::auth::sha256_hex;
use crate::brokers::types::*;
use crate::brokers::{AuthResponse, Broker, BrokerCredentials};
use crate::error::{AppError, Result};
use async_trait::async_trait;
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::Duration;

pub const BASE_URL: &str = "https://api.firstock.in/V1";
pub const WS_URL: &str = "wss://socket.firstock.in/V2/ws";

/// `plugin.json` supported_exchanges.
pub const SUPPORTED_EXCHANGES: &[Exchange] = &[
    Exchange::Nse,
    Exchange::Bse,
    Exchange::Nfo,
    Exchange::Bfo,
    Exchange::NseIndex,
];

/// OpenAlgo interval -> Firstock `interval`, by the names Firstock publishes
/// (web openalgo#3009). Firstock also has 3s, which OpenAlgo has no interval
/// for, and no 4h.
pub const TIMEFRAME_MAP: &[(&str, &str)] = &[
    ("1s", "1s"),
    ("5s", "5s"),
    ("15s", "15s"),
    ("30s", "30s"),
    ("1m", "1mi"),
    ("2m", "2mi"),
    ("3m", "3mi"),
    ("5m", "5mi"),
    ("10m", "10mi"),
    ("15m", "15mi"),
    ("30m", "30mi"),
    ("1h", "1hr"),
    ("2h", "2hr"),
    ("3h", "3hr"),
    ("D", "1d"),
];

/// Between two history requests: Firstock allows 3 a second.
const HISTORY_SPACING: Duration = Duration::from_millis(350);

pub(crate) const NAME: &str = "Firstock";

/// The stored session.
#[derive(Clone)]
pub struct Session {
    pub uid: String,
    pub jkey: String,
}

impl std::fmt::Debug for Session {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Session")
            .field("uid", &self.uid)
            .field("jkey", &"[REDACTED]")
            .finish()
    }
}

pub(crate) fn session_expired() -> AppError {
    AppError::Auth("Your Firstock session has expired. Log in to Firstock again.".into())
}

pub fn session(auth: &AuthToken) -> Result<Session> {
    let raw = auth.raw();
    let (uid, jkey) = match raw.split_once(":::") {
        Some((u, t)) => (u.to_string(), t.to_string()),
        None => (
            auth.user_id().unwrap_or_default().to_string(),
            raw.to_string(),
        ),
    };
    if uid.trim().is_empty() || jkey.trim().is_empty() {
        return Err(session_expired());
    }
    Ok(Session { uid, jkey })
}

/// `<USERID>_API` -> `<USERID>` (web `api_key[:-4]`).
pub fn user_from_vendor(vendor: &str) -> String {
    vendor.strip_suffix("_API").unwrap_or(vendor).to_string()
}

/// The field and the reason a failed envelope names: `error` is an object
/// with both, or the reason alone.
pub(crate) fn error_detail(v: &Value) -> (String, String) {
    let words = |v: Option<&Value>| {
        let text = v.and_then(Value::as_str).unwrap_or_default();
        text.trim().to_string()
    };
    let error = v.get("error");
    let of_error = |k: &str| words(error.and_then(|e| e.get(k)));
    let stated = [of_error("message"), words(error), words(v.get("message"))];
    let reason = stated.into_iter().find(|s| !s.is_empty());
    (of_error("field"), reason.unwrap_or_default())
}

/// A failed envelope's message.
pub fn error_message(v: &Value) -> String {
    error_detail(v).1
}

pub fn is_success(v: &Value) -> bool {
    v.get("status").and_then(Value::as_str) == Some("success")
}

/// Whether Firstock says itself that it failed. `{}` or `null` say nothing.
pub(crate) fn says_failed(v: &Value) -> bool {
    let status = v.get("status").and_then(Value::as_str).unwrap_or_default();
    matches!(
        status.to_ascii_lowercase().as_str(),
        "failed" | "failure" | "error"
    ) || v.get("error").is_some_and(|e| !e.is_null())
}

/// Trader-facing error for a refused call.
pub fn firstock_error(v: &Value) -> AppError {
    let m = error_message(v);
    let lower = m.to_ascii_lowercase();
    if lower.contains("session") || lower.contains("jkey") || lower.contains("unauthenticated") {
        return session_expired();
    }
    if m.is_empty() {
        AppError::Broker("Firstock refused the request.".into())
    } else {
        AppError::Broker(m)
    }
}

/// The requests that can leave an order, or change one, at Firstock.
const ORDER_WRITES: [&str; 3] = ["/placeOrder", "/modifyOrder", "/cancelOrder"];

const UNCONFIRMED_WRITE: &str = "Firstock did not confirm this request, and it may have been taken. Check the order book before sending it again.";

/// Firstock's "rate limit" answer, which is text and not JSON.
fn is_plain_rate_limit(body: &[u8]) -> bool {
    let text = String::from_utf8_lossy(body);
    text.to_ascii_lowercase().contains("rate limit") && !text.trim_start().starts_with('{')
}

pub struct FirstockBroker {
    pub(crate) http: reqwest::Client,
    pub(crate) base_url: String,
    pub(crate) ws_url: String,
    pub(crate) symbols: SymbolResolver,
    pub(crate) quote_pacer: Pacer,
    pub(crate) history_pacer: Pacer,
}

impl FirstockBroker {
    pub fn new(symbols: SymbolResolver) -> Self {
        Self::with_urls(symbols, BASE_URL, WS_URL)
    }

    /// Point the adapter at a local fake (tests).
    pub fn with_urls(
        symbols: SymbolResolver,
        base_url: impl Into<String>,
        ws_url: impl Into<String>,
    ) -> Self {
        Self {
            http: http::client(),
            base_url: base_url.into(),
            ws_url: ws_url.into(),
            symbols,
            // Quote endpoints: 1 request per second (web rate note).
            quote_pacer: Pacer::per_second(1.0),
            history_pacer: Pacer::with_interval(HISTORY_SPACING),
        }
    }

    pub(crate) fn resolver(&self) -> &SymbolResolver {
        &self.symbols
    }

    /// [`Self::answer`], a server error being none whatever its body says
    /// (BR-03).
    pub(crate) async fn call(&self, endpoint: &str, body: Value, s: &Session) -> Result<Value> {
        match self.answer(endpoint, body, s).await? {
            (status, _) if status.is_server_error() => Err(http::server_error("firstock", status)),
            (_, v) => Ok(v),
        }
    }

    /// POST `{base}{endpoint}` once, with `jKey` and `userId` added: the HTTP
    /// status and the body as it came.
    pub(crate) async fn post(
        &self,
        endpoint: &str,
        body: &Value,
        s: &Session,
    ) -> Result<(reqwest::StatusCode, bytes::Bytes)> {
        let mut body = body.clone();
        if let Some(o) = body.as_object_mut() {
            o.insert("jKey".into(), json!(s.jkey));
            o.insert("userId".into(), json!(s.uid));
        }
        let timeout = if endpoint == "/timePriceSeries" {
            Duration::from_secs(120)
        } else {
            http::REQUEST_TIMEOUT
        };
        let resp = self
            .http
            .post(format!("{}{}", self.base_url, endpoint))
            .timeout(timeout)
            .header("Accept", "application/json")
            .json(&body)
            .send()
            .await?;
        let status = resp.status();
        let bytes = resp.bytes().await?;
        outcome::note_answer(status.as_u16(), &bytes);
        Ok((status, bytes))
    }

    /// [`Self::post`] and its decoded body. A plain-text "rate limit" answer
    /// is retried once after a second, except for an order, change or cancel
    /// that Firstock may have taken all the same.
    pub(crate) async fn answer(
        &self,
        endpoint: &str,
        body: Value,
        s: &Session,
    ) -> Result<(reqwest::StatusCode, Value)> {
        for attempt in 0..2 {
            let (status, bytes) = self.post(endpoint, &body, s).await?;
            if is_plain_rate_limit(&bytes) {
                if ORDER_WRITES.contains(&endpoint)
                    && !outcome::answer::turns_away(status.as_u16(), &bytes)
                {
                    return Err(outcome::in_doubt(UNCONFIRMED_WRITE));
                }
                if attempt == 0 {
                    tokio::time::sleep(Duration::from_secs(1)).await;
                    continue;
                }
                // Turned away before processing: not placed (LOG-08).
                return Err(outcome::turned_away(
                    "Firstock is limiting requests right now. Wait a moment and try again.",
                ));
            }
            return match serde_json::from_slice::<Value>(&bytes) {
                Ok(v) => Ok((status, v)),
                Err(_) => {
                    tracing::warn!(
                        broker = "firstock",
                        status = status.as_u16(),
                        "Unreadable answer from {}",
                        endpoint
                    );
                    if status == reqwest::StatusCode::UNAUTHORIZED {
                        return Err(session_expired());
                    }
                    Err(AppError::Broker(
                        "Firstock sent a response OpenAlgo could not read. Try again shortly."
                            .into(),
                    ))
                }
            };
        }
        Err(AppError::Broker("Firstock refused the request.".into()))
    }

    /// `call` and require `status == success`.
    pub(crate) async fn call_ok(&self, endpoint: &str, body: Value, s: &Session) -> Result<Value> {
        let v = self.call(endpoint, body, s).await?;
        if is_success(&v) {
            Ok(v)
        } else {
            tracing::warn!(
                broker = "firstock",
                "Firstock refused {}: {}",
                endpoint,
                error_message(&v)
            );
            // Firstock's explicit failure (a failure status, an error
            // object) is a definite refusal inside a placement (LOG-08),
            // unknown after a server error. Anything else (`{}`, `null`)
            // stays unmarked, so a placement reads it as unknown.
            if says_failed(&v) {
                Err(outcome::definite(firstock_error(&v)))
            } else {
                Err(firstock_error(&v))
            }
        }
    }
}

/// The `/V1/login` body (password hashed as on the web).
pub fn login_body(user_id: &str, password: &str, totp: &str, vendor: &str, api_key: &str) -> Value {
    json!({
        "userId": user_id,
        "password": sha256_hex(&[password]),
        "TOTP": totp,
        "vendorCode": vendor,
        "apiKey": api_key,
    })
}

async fn authenticate(b: &FirstockBroker, creds: BrokerCredentials) -> Result<AuthResponse> {
    let vendor = creds.api_key.trim().to_string();
    if vendor.is_empty() {
        return Err(AppError::Validation(
            "Your Firstock vendor code is missing. Add it on the Broker Configuration page.".into(),
        ));
    }
    let api_key = creds
        .api_secret
        .clone()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            AppError::Validation(
                "Your Firstock API key is missing. Add it on the Broker Configuration page.".into(),
            )
        })?;
    let uid = creds
        .client_id
        .clone()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| user_from_vendor(&vendor));
    let password = creds
        .password
        .clone()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| AppError::Validation("Enter your Firstock password.".into()))?;
    let totp = creds.totp.clone().unwrap_or_default();
    let resp = b
        .http
        .post(format!("{}/login", b.base_url))
        .json(&login_body(&uid, &password, &totp, &vendor, &api_key))
        .send()
        .await?;
    let (_, v): (_, Value) = http::read_json("firstock", resp).await?;
    if !is_success(&v) {
        let field = v
            .get("error")
            .and_then(|e| e.get("field"))
            .and_then(Value::as_str)
            .unwrap_or("");
        let msg = error_message(&v);
        tracing::warn!(
            broker = "firstock",
            "Firstock login refused ({}): {}",
            field,
            msg
        );
        return Err(AppError::Auth(if msg.is_empty() {
            "Firstock did not accept the login. Check your user id, password and TOTP.".into()
        } else {
            format!("Firstock did not accept the login: {}", msg)
        }));
    }
    let data = v.get("data").cloned().unwrap_or_default();
    let token = ["susertoken", "jKey"]
        .iter()
        .find_map(|k| {
            data.get(*k)
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
        })
        .ok_or_else(|| {
            AppError::Auth(
                "Firstock accepted the login but returned no session. Log in again.".into(),
            )
        })?;
    Ok(AuthResponse {
        auth_token: format!("{}:::{}", uid, token),
        feed_token: None,
        user_id: uid,
        user_name: None,
    })
}

#[async_trait]
impl Broker for FirstockBroker {
    fn id(&self) -> &'static str {
        "firstock"
    }

    fn name(&self) -> &'static str {
        NAME
    }

    fn logo(&self) -> &'static str {
        "/logos/firstock.svg"
    }

    fn login_kind(&self) -> LoginKind {
        LoginKind::DirectTotp {
            fields: &["userid", "password", "totp"],
        }
    }

    fn supported_exchanges(&self) -> &'static [Exchange] {
        SUPPORTED_EXCHANGES
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities {
            history: true,
            multiquotes_batch: true,
            margin: true,
            gtt: true,
            streaming: true,
            order_feed: true,
            depth_levels: &[5],
        }
    }

    fn timeframe_map(&self) -> &'static [(&'static str, &'static str)] {
        TIMEFRAME_MAP
    }

    fn symbols(&self) -> Option<&SymbolResolver> {
        Some(&self.symbols)
    }

    async fn authenticate(&self, credentials: BrokerCredentials) -> Result<AuthResponse> {
        authenticate(self, credentials).await
    }

    async fn place_order(&self, auth: &AuthToken, order: &ResolvedOrder) -> Result<OrderResponse> {
        orders::place_order(self, auth, order).await
    }

    async fn modify_order(
        &self,
        auth: &AuthToken,
        order: &ResolvedModify,
    ) -> Result<OrderResponse> {
        orders::modify_order(self, auth, order).await
    }

    async fn cancel_order(&self, auth: &AuthToken, order_id: &str) -> Result<OrderResponse> {
        orders::cancel_order(self, auth, order_id).await
    }

    async fn cancel_all_orders(&self, auth: &AuthToken) -> Result<CancelAllResult> {
        orders::cancel_all_orders(self, auth).await
    }

    async fn close_all_positions(&self, auth: &AuthToken) -> Result<CloseAllResult> {
        orders::close_all_positions(self, auth).await
    }

    async fn get_open_position(
        &self,
        auth: &AuthToken,
        symbol: &str,
        exchange: Exchange,
        product: Product,
    ) -> Result<i64> {
        orders::get_open_position(self, auth, symbol, exchange, product).await
    }

    async fn get_order_book(&self, auth: &AuthToken) -> Result<Vec<Order>> {
        orders::get_order_book(self, auth).await
    }

    async fn get_trade_book(&self, auth: &AuthToken) -> Result<Vec<Trade>> {
        orders::get_trade_book(self, auth).await
    }

    async fn get_positions(&self, auth: &AuthToken) -> Result<Vec<Position>> {
        orders::get_positions(self, auth).await
    }

    async fn get_holdings(&self, auth: &AuthToken) -> Result<Vec<Holding>> {
        orders::get_holdings(self, auth).await
    }

    async fn get_funds(&self, auth: &AuthToken) -> Result<Funds> {
        orders::get_funds(self, auth).await
    }

    async fn calculate_margin(&self, auth: &AuthToken, legs: &[MarginLeg]) -> Result<MarginResult> {
        orders::calculate_margin(self, auth, legs).await
    }

    async fn get_quote(&self, auth: &AuthToken, key: &QuoteKey) -> Result<Quote> {
        data::get_quote(self, auth, key).await
    }

    async fn get_multiquotes(
        &self,
        auth: &AuthToken,
        keys: &[QuoteKey],
    ) -> Result<Vec<QuoteResult>> {
        data::get_multiquotes(self, auth, keys).await
    }

    async fn get_market_depth(&self, auth: &AuthToken, key: &QuoteKey) -> Result<MarketDepth> {
        data::get_market_depth(self, auth, key).await
    }

    async fn get_history(&self, auth: &AuthToken, req: &HistoryRequest) -> Result<Vec<Candle>> {
        // Without the market calendar no day has a session: candles come as
        // Firstock sends them. The history service asks with it.
        let no_calendar: SessionReader = Arc::new(|_| Ok(None));
        history::get_history(self, auth, req, no_calendar).await
    }

    async fn get_history_in_sessions(
        &self,
        auth: &AuthToken,
        req: &HistoryRequest,
        session: SessionReader,
    ) -> Result<Vec<Candle>> {
        history::get_history(self, auth, req, session).await
    }

    fn history_drops_holiday_bars(&self, req: &HistoryRequest) -> bool {
        req.interval != "D"
    }

    async fn place_gtt(&self, auth: &AuthToken, req: &GttRequest) -> Result<GttResponse> {
        gtt::place_gtt(self, auth, req).await
    }

    async fn modify_gtt(
        &self,
        auth: &AuthToken,
        trigger_id: &str,
        req: &GttRequest,
    ) -> Result<GttResponse> {
        gtt::modify_gtt(self, auth, trigger_id, req).await
    }

    async fn cancel_gtt(&self, auth: &AuthToken, trigger_id: &str) -> Result<GttResponse> {
        gtt::cancel_gtt(self, auth, trigger_id).await
    }

    fn no_gtt_book(&self) -> Option<&'static str> {
        Some(gtt::NO_BOOK)
    }

    async fn download_master_contract(&self, auth: &AuthToken) -> Result<Vec<SymbolData>> {
        master_contract::download(self, auth, None).await
    }

    /// The stored index rows, among those of every share's type, are carried
    /// forward when `/indexList` fails (web `get_existing_index_rows`).
    fn carries_stored(&self) -> Option<&'static str> {
        Some("EQ")
    }

    async fn download_master_carrying(
        &self,
        auth: &AuthToken,
        stored: Vec<SymbolData>,
    ) -> Result<MasterContract> {
        Ok(MasterContract::new(
            master_contract::download(self, auth, Some(stored)).await?,
        ))
    }

    fn create_feed(&self, auth: &AuthToken) -> Result<Box<dyn BrokerFeed>> {
        let s = session(auth)?;
        Ok(Box::new(streaming::FirstockFeed::new(
            &self.ws_url,
            &s.uid,
            &s.jkey,
        )))
    }

    fn create_order_feed(&self, auth: &AuthToken) -> Result<OrderFeed> {
        let feed = order_stream::FirstockOrderFeed::new(self, auth)?;
        Ok(OrderFeed::Socket(Box::new(feed)))
    }

    async fn complete_order_update(&self, auth: &AuthToken, update: OrderUpdate) -> OrderUpdate {
        order_stream::complete_order_update(self, auth, update).await
    }
}
