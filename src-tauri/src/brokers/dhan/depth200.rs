//! Dhan's 200-level depth socket (Data APIs Pro; web
//! `streaming/dhan_depth200.py`, openalgo#2899).
//!
//! `wss://full-depth-api.dhan.co/twohundreddepth?token=..&clientId=..&authType=2`,
//! NSE and NFO only, one instrument a connection: subscribed with a flat
//! `{"RequestCode": 23, "ExchangeSegment", "SecurityId"}` (no list, unlike
//! the other feeds) and let go of by closing the socket.
//!
//! Binary frames stack packets, each with a 12-byte header `u16 length @0
//! (header included), u8 code @2, u8 segment @3, u32 security id @4, u32
//! rows @8`; code 41 bids, 51 asks, each `rows` rows of `f64 price, u32
//! quantity, u32 orders` and zero padding after them. A side stays until
//! its next packet; the book goes out once a frame while both are known.
//!
//! Code 50 is a disconnect with a `u16` reason after the header. A reason a
//! new connection cannot cure ends the feed; the bridge then serves the
//! book from the 20-level socket (`feed::bridge::deep`).

use super::mapping::data_segment;
use super::streaming::{farewell, le_f64, le_u16, le_u32, request, url_with, SUBSCRIBE_20_DEPTH};
use crate::brokers::common::streaming::{
    now_ms, ping, AbsentFields, BrokerFeed, Ended, FeedEvent, FeedSubscription, Message,
    NormalizedDepth, QuoteField, Reconnect, StopKind, WsRequest, WEB_PING_INTERVAL,
    WEB_PING_TIMEOUT,
};
use crate::brokers::types::DepthLevel;
use crate::error::Result;
use serde_json::json;
use std::time::Duration;

pub const DEPTH200_URL: &str = "wss://full-depth-api.dhan.co/twohundreddepth";
/// Books of 200 levels at once, each on a connection of its own: Dhan allows
/// a login five connections and drops the oldest past them, so two are left
/// for the market feed and the 20-level socket (web
/// `MAX_SUBSCRIPTIONS_200_DEPTH`).
pub const MAX_BOOKS: usize = 3;
const LEVELS: usize = 200;
const HEADER: usize = 12;
const ROW: usize = 16;

/// Why Dhan ended the socket, for the reasons a new connection cannot cure
/// (web `FATAL_DISCONNECT_CODES`). 805 is one of them because Dhan drops the
/// oldest socket for each one past its limit: connecting again would only
/// knock out another feed. The web's 813 and 814 are about one contract, not
/// the login, so they do not end the feed for the others: that contract's
/// book steps down for its silence.
fn ended_for_good(reason: u16) -> Option<(StopKind, &'static str)> {
    let words = match reason {
        805 => "Dhan has too many connections open on this login",
        806 => "200-level depth needs the Dhan Data APIs Pro plan",
        810 => "Dhan does not accept the client ID for 200-level depth",
        _ => return None,
    };
    let kind = if reason == 805 {
        StopKind::ConnectionLimit
    } else {
        StopKind::Other
    };
    Some((kind, words))
}

/// The one instrument a connection carries.
struct Carried {
    segment: &'static str,
    id: u32,
    symbol: String,
    exchange: String,
}

/// One 200-level connection.
pub struct Dhan200DepthFeed {
    url: String,
    carried: Option<Carried>,
    /// The latest rows of each side on this connection.
    buy: Option<Vec<DepthLevel>>,
    sell: Option<Vec<DepthLevel>>,
}

impl Dhan200DepthFeed {
    pub fn new(access_token: &str, client_id: &str) -> Self {
        Self::with_url(DEPTH200_URL, access_token, client_id)
    }

    pub fn with_url(base: &str, access_token: &str, client_id: &str) -> Self {
        Self {
            url: url_with(base, access_token, client_id, false),
            carried: None,
            buy: None,
            sell: None,
        }
    }

    fn rows(p: &[u8], rows: usize) -> Vec<DepthLevel> {
        let count = rows.min(LEVELS).min(p.len() / ROW);
        (0..count)
            .map(|i| {
                let o = i * ROW;
                DepthLevel {
                    price: le_f64(p, o),
                    quantity: i64::from(le_u32(p, o + 8)),
                    orders: i64::from(le_u32(p, o + 12)),
                }
            })
            .collect()
    }

    pub fn parse_binary(&mut self, data: &[u8]) -> Vec<FeedEvent> {
        let mut updated = false;
        let mut off = 0usize;
        while off + HEADER <= data.len() {
            let len = usize::from(le_u16(data, off));
            let code = data[off + 2];
            let id = le_u32(data, off + 4);
            let rows = usize::try_from(le_u32(data, off + 8)).unwrap_or(LEVELS);
            if len < HEADER || off + len > data.len() {
                break;
            }
            let p = &data[off + HEADER..off + len];
            off += len;
            if code == 50 {
                return Self::disconnected(p);
            }
            if !matches!(code, 41 | 51) || self.carried.as_ref().is_none_or(|c| c.id != id) {
                continue;
            }
            let side = if code == 41 {
                &mut self.buy
            } else {
                &mut self.sell
            };
            *side = Some(Self::rows(p, rows));
            updated = true;
        }
        match (updated, &self.carried, &self.buy, &self.sell) {
            (true, Some(c), Some(buy), Some(sell)) => {
                // As on the 20-level socket: no LTP and no book totals.
                vec![FeedEvent::Depth(NormalizedDepth {
                    symbol: c.symbol.clone(),
                    exchange: c.exchange.clone(),
                    buy: buy.clone(),
                    sell: sell.clone(),
                    timestamp_ms: now_ms(),
                    absent: AbsentFields::of(&[
                        QuoteField::Ltp,
                        QuoteField::TotalBuyQuantity,
                        QuoteField::TotalSellQuantity,
                    ]),
                    ..Default::default()
                })]
            }
            _ => Vec::new(),
        }
    }

    /// Dhan's disconnect packet: the end of the feed, or a drop the usual
    /// reconnect follows.
    fn disconnected(p: &[u8]) -> Vec<FeedEvent> {
        let reason = if p.len() >= 2 { le_u16(p, 0) } else { 0 };
        let ended = ended_for_good(reason);
        tracing::warn!(
            "Dhan closed the 200-level depth feed (code {}{})",
            reason,
            ended.map_or(String::new(), |(_, words)| format!(": {}", words))
        );
        ended
            .map(|(kind, words)| FeedEvent::Stop(kind, words.to_string()))
            .into_iter()
            .collect()
    }
}

impl BrokerFeed for Dhan200DepthFeed {
    fn broker(&self) -> &'static str {
        "dhan"
    }

    fn ws_request(&self) -> Result<WsRequest> {
        request(&self.url)
    }

    /// Never a side from before a reconnect beside one from after it.
    fn on_connected(&mut self) -> Vec<Message> {
        self.carried = None;
        self.buy = None;
        self.sell = None;
        Vec::new()
    }

    /// The manager places one instrument on a connection and closes it with
    /// that instrument, so a second one never comes here.
    fn subscribe_frames(&mut self, subs: &[FeedSubscription]) -> Vec<Message> {
        if self.carried.is_some() {
            return Vec::new();
        }
        let Some((s, segment, id)) = subs.iter().find_map(|s| {
            let segment = data_segment(&s.exchange)
                .filter(|_| matches!(s.exchange.as_str(), "NSE" | "NFO"))?;
            Some((s, segment, s.token.trim().parse::<u32>().ok()?))
        }) else {
            return Vec::new();
        };
        self.carried = Some(Carried {
            segment,
            id,
            symbol: s.symbol.clone(),
            exchange: s.exchange.clone(),
        });
        self.carried.iter().map(subscribe_frame).collect()
    }

    /// Closing the socket is the unsubscribe (`releases_linger`).
    fn unsubscribe_frames(&mut self, _subs: &[FeedSubscription]) -> Vec<Message> {
        Vec::new()
    }

    fn releases_linger(&self) -> bool {
        true
    }

    fn idle_close(&self) -> Option<Duration> {
        Some(Duration::ZERO)
    }

    fn parse(&mut self, msg: &Message) -> Vec<FeedEvent> {
        match msg {
            Message::Binary(b) => self.parse_binary(b),
            _ => Vec::new(),
        }
    }

    /// The web takes HTTP 429 for a login Dhan has blocked and connects no
    /// more (`_is_fatal_error`).
    fn on_ended(&mut self, ended: Ended<'_>) -> Reconnect {
        match ended {
            Ended::Refused(429) => Reconnect::Stop {
                kind: StopKind::Other,
                message: "Dhan refused the 200-level depth connection: too many requests".into(),
            },
            _ => Reconnect::Backoff,
        }
    }

    fn heartbeat(&self) -> Option<(Duration, Message)> {
        Some((WEB_PING_INTERVAL, ping()))
    }

    fn heartbeat_reply_timeout(&self) -> Option<Duration> {
        Some(WEB_PING_TIMEOUT)
    }

    fn supported_depth_levels(&self) -> &'static [u8] {
        &[200]
    }

    fn farewell_frames(&self) -> Vec<Message> {
        vec![farewell()]
    }
}

fn subscribe_frame(c: &Carried) -> Message {
    Message::Text(
        json!({
            "RequestCode": SUBSCRIBE_20_DEPTH,
            "ExchangeSegment": c.segment,
            "SecurityId": c.id.to_string(),
        })
        .to_string(),
    )
}

#[cfg(test)]
mod tests;
