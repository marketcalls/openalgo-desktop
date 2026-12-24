//! Order updates (web `streaming/nubra_order_adapter.py`): the socket
//! `/userinfo` names `order_service_ws_url`, subscribed by one text command.

use super::super::Api;
use super::order_frames::decode_order_update;
use super::{handshake, loggable, login_refused, socket_address};
use crate::brokers::common::streaming::{
    ping, BrokerFeed, FeedEvent, FeedSubscription, Message, PrepareError, WsRequest,
    WEB_ORDER_PING_INTERVAL, WEB_PING_TIMEOUT,
};
use crate::brokers::common::symbols::SymbolResolver;
use crate::brokers::types::AuthToken;
use crate::error::Result;
use crate::security::Secret;
use async_trait::async_trait;
use std::time::Duration;

/// The field of `env_info` that names this socket.
const SOCKET: &str = "order_service_ws_url";

const REFUSED: &str = "Nubra refused the order update session. Log in to Nubra again.";

pub struct NubraOrderFeed {
    api: Api,
    auth: AuthToken,
    /// This connection's address, read by `prepare`.
    address: Option<Secret>,
    symbols: SymbolResolver,
}

impl NubraOrderFeed {
    pub(in crate::brokers::nubra) fn new(
        api: Api,
        auth: AuthToken,
        symbols: SymbolResolver,
    ) -> Self {
        Self {
            api,
            auth,
            address: None,
            symbols,
        }
    }
}

#[async_trait]
impl BrokerFeed for NubraOrderFeed {
    fn broker(&self) -> &'static str {
        "nubra"
    }

    async fn prepare(&mut self) -> std::result::Result<(), PrepareError> {
        self.address = None;
        let address = socket_address(&self.api, &self.auth, SOCKET, REFUSED);
        self.address = Some(address.await?);
        Ok(())
    }

    fn ws_request(&self) -> Result<WsRequest> {
        handshake(self.address.as_ref())
    }

    fn is_auth_failure(&self, http_status: Option<u16>) -> bool {
        login_refused(http_status)
    }

    fn on_connected(&mut self) -> Vec<Message> {
        vec![Message::Text(format!(
            "subscribe {} direct_intent notification",
            self.auth.raw()
        ))]
    }

    fn subscribe_frames(&mut self, _subs: &[FeedSubscription]) -> Vec<Message> {
        Vec::new()
    }

    fn unsubscribe_frames(&mut self, _subs: &[FeedSubscription]) -> Vec<Message> {
        Vec::new()
    }

    fn parse(&mut self, msg: &Message) -> Vec<FeedEvent> {
        match msg {
            Message::Binary(b) => decode_order_update(b, &self.symbols)
                .map(FeedEvent::OrderUpdate)
                .into_iter()
                .collect(),
            Message::Text(t) if t.trim() == "Invalid Token" => {
                vec![FeedEvent::AuthFailed(REFUSED.into())]
            }
            Message::Text(t) if t.trim() == "OK" => Vec::new(),
            Message::Text(t) => {
                tracing::info!("Nubra order updates: {}", loggable(t, &self.auth));
                Vec::new()
            }
            _ => vec![FeedEvent::Heartbeat],
        }
    }

    fn heartbeat(&self) -> Option<(Duration, Message)> {
        Some((WEB_ORDER_PING_INTERVAL, ping()))
    }

    fn heartbeat_reply_timeout(&self) -> Option<Duration> {
        Some(WEB_PING_TIMEOUT)
    }
}

#[cfg(test)]
mod tests;
