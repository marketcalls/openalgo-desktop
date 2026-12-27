//! XTS order updates on the Interactive socket (web
//! `broker/rmoney/streaming/rmoney_order_adapter.py`, openalgo#2849), for a
//! member that asks for them (`XtsHooks::order_socket`: RMoney).
//!
//! The socket is `{host}{interactive_path}/socket.io/?token=<interactive
//! token>&userID=<account>&apiType=INTERACTIVE&EIO=3&transport=websocket`.
//! The XTS servers speak Engine.IO v3, where the client pings (`2` every
//! 20 s; the servers drop a client silent for 45 s) and the server answers
//! `3`. Events come as `42["<event>", "<JSON text>"]`: the payload is JSON
//! text inside the Socket.IO array, so it is decoded twice. Only `order`
//! is published: each `trade` is followed by an `order` with the same
//! cumulative fill, so publishing both would count every fill twice.
//!
//! The account in the address is the one the login stored; without one it
//! is read from `GET /user/profile` (`ClientId`) before connecting. XTS
//! refusing the session (`socketError` code `e-socket-0003`, or an error
//! naming the session or token, or `logout`) stops the feed until the next
//! login, as the web stands its adapter down; any other error, and a
//! server close (`1`, `41`), closes the socket and the manager reconnects.

use super::auth::profile_account;
use super::mapping::{self, oa_exchange};
use super::socketio::{self, EioPacket, SioPacket};
use super::streaming::ws_base;
use super::XtsConfig;
use crate::brokers::common::streaming::{
    BrokerFeed, FeedEvent, FeedSubscription, Message, OrderUpdate, PrepareError, WsRequest,
    WEB_ORDER_PING_INTERVAL,
};
use crate::brokers::common::symbols::SymbolResolver;
use crate::error::{AppError, Result};
use crate::security::Secret;
use async_trait::async_trait;
use serde_json::Value;
use std::time::Duration;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;

/// The `socketError` code of an expired session (web `_SESSION_ERROR_CODES`).
const SESSION_EXPIRED: &str = "e-socket-0003";
/// How long the account lookup may take (web `fetch_xts_client_id`).
const PROFILE_TIMEOUT: Duration = Duration::from_secs(15);

/// The order-update feed of one XTS member.
pub struct XtsOrderFeed {
    cfg: &'static XtsConfig,
    http: reqwest::Client,
    base_url: String,
    /// Socket host when it is not the REST host (tests).
    socket_base: Option<String>,
    token: Secret,
    /// The account the login stored, else the profile's, once read.
    user_id: Option<String>,
    symbols: SymbolResolver,
    /// The address from the last `prepare` (it carries the token).
    url: Option<Secret>,
}

impl XtsOrderFeed {
    pub(crate) fn new(
        cfg: &'static XtsConfig,
        http: reqwest::Client,
        base_url: String,
        socket_base: Option<String>,
        token: Secret,
        user_id: Option<String>,
        symbols: SymbolResolver,
    ) -> Self {
        Self {
            cfg,
            http,
            base_url,
            socket_base,
            token,
            user_id: user_id.filter(|u| !u.trim().is_empty()),
            symbols,
            url: None,
        }
    }

    fn refused(&self) -> String {
        format!(
            "{} refused the order update connection. Log in to {} again.",
            self.cfg.name, self.cfg.name
        )
    }

    /// The account of the interactive token (web `fetch_xts_client_id`).
    async fn profile_user(&self) -> std::result::Result<String, PrepareError> {
        let url = format!(
            "{}{}/user/profile",
            self.base_url, self.cfg.interactive_path
        );
        let resp = self
            .http
            .get(url)
            .header("authorization", self.token.expose())
            .header("Content-Type", "application/json")
            .timeout(PROFILE_TIMEOUT)
            .send()
            .await
            .map_err(|_| PrepareError::Unavailable)?;
        let status = resp.status().as_u16();
        let v: Value = resp.json().await.unwrap_or(Value::Null);
        if let Some(account) = profile_account(&v) {
            return Ok(account);
        }
        let code = mapping::s(&v, "code");
        if matches!(status, 401 | 403)
            || code.starts_with("e-token")
            || code.starts_with("e-session")
        {
            tracing::warn!(
                broker = self.cfg.id,
                "Order updates: the session was refused"
            );
            return Err(PrepareError::AuthFailed(self.refused()));
        }
        tracing::warn!(
            broker = self.cfg.id,
            "Order updates: the account could not be read (HTTP {})",
            status
        );
        Err(PrepareError::Unavailable)
    }

    fn socket_url(&self, user_id: &str) -> String {
        let base = self.socket_base.as_deref().unwrap_or(&self.base_url);
        let enc = |s: &str| urlencoding::encode(s).into_owned();
        format!(
            "{}{}/socket.io/?token={}&userID={}&apiType=INTERACTIVE&EIO=3&transport=websocket",
            ws_base(base),
            self.cfg.interactive_path,
            enc(self.token.expose()),
            enc(user_id)
        )
    }

    /// One text frame (web `normalize`).
    fn parse_text(&self, text: &str) -> Vec<FeedEvent> {
        let m = match socketio::decode_eio(text) {
            Some(EioPacket::Message(m)) => m,
            Some(EioPacket::Close) => return self.server_ended(),
            _ => return Vec::new(),
        };
        let (name, args) = match socketio::decode_sio(m) {
            Some(SioPacket::Disconnect) => return self.server_ended(),
            Some(SioPacket::Event { name, args }) => (name, args),
            _ => return Vec::new(),
        };
        let payload = args.first().map(decode_twice).unwrap_or(Value::Null);
        match name.as_str() {
            "joined" => {
                tracing::info!(broker = self.cfg.id, "Order update socket joined");
                Vec::new()
            }
            "socketError" | "error" => self.socket_error(&payload),
            "logout" => {
                tracing::warn!(
                    broker = self.cfg.id,
                    "Order updates: XTS logged the session out"
                );
                vec![FeedEvent::AuthFailed(self.refused())]
            }
            "order" => order_update(&payload, &self.symbols)
                .map(FeedEvent::OrderUpdate)
                .into_iter()
                .collect(),
            _ => Vec::new(),
        }
    }

    fn socket_error(&self, payload: &Value) -> Vec<FeedEvent> {
        let (code, description) = match payload {
            Value::Object(_) => (
                mapping::s(payload, "code"),
                mapping::s(payload, "description"),
            ),
            Value::String(s) => (String::new(), s.clone()),
            _ => (String::new(), String::new()),
        };
        let text = description.to_lowercase();
        if code == SESSION_EXPIRED || text.contains("session") || text.contains("token") {
            tracing::warn!(
                broker = self.cfg.id,
                "Order updates stopped until the next login: XTS refused the session ({})",
                code
            );
            return vec![FeedEvent::AuthFailed(self.refused())];
        }
        tracing::warn!(
            broker = self.cfg.id,
            "Order update socket error {}: {}; reconnecting",
            code,
            description
        );
        vec![FeedEvent::Reply(Message::Close(None))]
    }

    /// The server ended the session (`1`, `41`): close, and reconnect.
    fn server_ended(&self) -> Vec<FeedEvent> {
        tracing::info!(
            broker = self.cfg.id,
            "Order update socket closed by the server"
        );
        vec![FeedEvent::Reply(Message::Close(None))]
    }
}

/// XTS sends event data as JSON text inside the Socket.IO array.
fn decode_twice(v: &Value) -> Value {
    match v {
        Value::String(s) => serde_json::from_str(s).unwrap_or_else(|_| v.clone()),
        _ => v.clone(),
    }
}

/// A numeric field, 0 when empty or unreadable (web `_number`).
fn number(o: &Value, key: &str) -> f64 {
    let n = mapping::num(o.get(key));
    if n.is_finite() {
        n
    } else {
        0.0
    }
}

/// XTS `OrderStatus` in OpenAlgo's lowercase words (web `_STATUS_MAP`):
/// every working state is open.
fn order_status(raw: &str) -> String {
    let key = raw.replace(' ', "").to_lowercase();
    match key.as_str() {
        "new" | "open" | "pendingnew" | "partiallyfilled" | "replaced" | "pendingreplace"
        | "pendingcancel" => "open".into(),
        "filled" => "complete".into(),
        "rejected" => "rejected".into(),
        "cancelled" => "cancelled".into(),
        _ => raw.to_lowercase(),
    }
}

/// XTS `OrderType` as OpenAlgo's price type (web `_PRICETYPE_MAP`; the
/// order event spells it `LIMIT`, the trade event `Limit`).
fn price_type(raw: &str) -> String {
    match raw.to_lowercase().as_str() {
        "limit" => "LIMIT".into(),
        "market" => "MARKET".into(),
        "stoplimit" => "SL".into(),
        "stopmarket" => "SL-M".into(),
        _ => raw.to_string(),
    }
}

/// An `order` event as an order update (web `_order_fields`), or `None`
/// without an `AppOrderID`.
pub(crate) fn order_update(o: &Value, symbols: &SymbolResolver) -> Option<OrderUpdate> {
    if !o.is_object() {
        return None;
    }
    let orderid = mapping::order_id(o.get("AppOrderID"));
    if orderid.is_empty() {
        return None;
    }
    let exchange = oa_exchange(&mapping::s(o, "ExchangeSegment"));
    let symbol = mapping::oa_symbol(
        symbols,
        &exchange,
        &mapping::s(o, "ExchangeInstrumentID"),
        mapping::s(o, "TradingSymbol"),
    );
    let order_status = order_status(&mapping::s(o, "OrderStatus"));
    let product = mapping::s(o, "ProductType");
    let product = match product.to_uppercase().as_str() {
        p @ ("CNC" | "NRML" | "MIS") => p.to_string(),
        _ => product,
    };
    Some(OrderUpdate {
        orderid,
        symbol,
        exchange,
        action: mapping::s(o, "OrderSide").to_uppercase(),
        quantity: number(o, "OrderQuantity").trunc() as i64,
        price: number(o, "OrderPrice"),
        trigger_price: number(o, "OrderStopPrice"),
        pricetype: price_type(&mapping::s(o, "OrderType")),
        product,
        filled_quantity: number(o, "CumulativeQuantity").trunc() as i64,
        pending_quantity: number(o, "LeavesQuantity").trunc() as i64,
        average_price: number(o, "OrderAverageTradedPrice"),
        rejection_reason: if order_status == "rejected" {
            mapping::s(o, "CancelRejectReason")
        } else {
            String::new()
        },
        order_status,
        ..OrderUpdate::default()
    })
}

#[async_trait]
impl BrokerFeed for XtsOrderFeed {
    fn broker(&self) -> &'static str {
        self.cfg.id
    }

    /// The account for the address: the login's, else `/user/profile`'s.
    async fn prepare(&mut self) -> std::result::Result<(), PrepareError> {
        let user = match &self.user_id {
            Some(u) => u.clone(),
            None => {
                let u = self.profile_user().await?;
                self.user_id = Some(u.clone());
                u
            }
        };
        self.url = Some(Secret::new(self.socket_url(&user)));
        Ok(())
    }

    fn ws_request(&self) -> Result<WsRequest> {
        let invalid =
            || AppError::Internal(format!("{} order update address is invalid", self.cfg.name));
        let url = self.url.as_ref().ok_or_else(invalid)?;
        url.expose().into_client_request().map_err(|_| invalid())
    }

    /// XTS answers a refused token with 400 as well as 401 / 403.
    fn is_auth_failure(&self, http_status: Option<u16>) -> bool {
        matches!(http_status, Some(400) | Some(401) | Some(403))
    }

    fn subscribe_frames(&mut self, _subs: &[FeedSubscription]) -> Vec<Message> {
        Vec::new()
    }

    fn unsubscribe_frames(&mut self, _subs: &[FeedSubscription]) -> Vec<Message> {
        Vec::new()
    }

    fn parse(&mut self, msg: &Message) -> Vec<FeedEvent> {
        match msg {
            Message::Text(t) => self.parse_text(t),
            _ => Vec::new(),
        }
    }

    /// Engine.IO v3: the client pings with `2` (web
    /// `XTS_PING_INTERVAL_SECONDS`, inside the servers' 25 s interval).
    fn heartbeat(&self) -> Option<(Duration, Message)> {
        Some((WEB_ORDER_PING_INTERVAL, Message::Text("2".into())))
    }
}
