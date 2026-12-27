//! Kite ticker (web `streaming/zerodha_websocket.py`, `zerodha_adapter.py`,
//! `zerodha_order_adapter.py`).
//!
//! * URL `wss://ws.kite.trade?api_key=..&access_token=..` (the access-token
//!   half of the stored `api_key:access_token`).
//! * Subscribe is two JSON frames: `{"a":"subscribe","v":[..]}` then
//!   `{"a":"mode","v":["full",[..]]}`, batches of 200 tokens. OpenAlgo's
//!   Quote streams Kite's full mode, as Depth does (web 33ef372bf,
//!   openalgo#2534): the 44-byte quote packet carries no trade time and no
//!   OI. LTP stays on Kite's `ltp` mode.
//! * Binary frames are big-endian: `u16` packet count, then `u16` length +
//!   packet. Packet sizes: 8 (LTP), 28/32 (index quote/full), 44 (quote),
//!   184 (full with 5-level depth). A tick's mode is its packet's, read
//!   from the size, as the web reads it.
//! * Times are the packet's, never the clock: `ltt` is the last trade time
//!   (full packet bytes 44-48), an index's the exchange time of its value
//!   (32-byte packet bytes 28-32), and `exchange_timestamp` the exchange
//!   time (bytes 60-64 of a full packet), all epoch ms. A packet without a
//!   time (8, 28 and 44 bytes) has neither; `timestamp` is the receipt
//!   time.
//! * The exchange of a tick comes from the subscription map, never from the
//!   token, so `NSE_INDEX:NIFTY` stays `NSE_INDEX`.
//! * Prices are paise (/100), CDS /10^7 and BCD /10^4 by segment.
//! * Text frames carry order postbacks (`{"type":"order"}`).

use super::mapping::{from_kite_quantity, instrument_token, map_status};
use crate::brokers::common::streaming::{
    now_ms, ping, round2, AbsentFields, BrokerFeed, FeedEvent, FeedMode, FeedSubscription, Message,
    NormalizedDepth, NormalizedTick, OrderUpdate, QuoteField, WsRequest, WEB_PING_INTERVAL,
    WEB_PING_TIMEOUT,
};
use crate::brokers::common::symbols::SymbolResolver;
use crate::brokers::types::DepthLevel;
use crate::error::{AppError, Result};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::time::Duration;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;

pub const WS_URL: &str = "wss://ws.kite.trade";
/// Tokens per subscribe frame.
pub const BATCH: usize = 200;

/// What Kite's index packet does not carry (web openalgo#2347): no trade
/// quantities, average price, book totals or OI, so they are left out
/// rather than sent as 0. Volume stays, as 0, as the web's adapter sends
/// it for an index.
const NOT_IN_AN_INDEX_PACKET: AbsentFields = AbsentFields::of(&[
    QuoteField::LastQuantity,
    QuoteField::AveragePrice,
    QuoteField::TotalBuyQuantity,
    QuoteField::TotalSellQuantity,
    QuoteField::OpenInterest,
]);

/// The mode a packet's size says it was sent in (web `_parse_packet`): 8
/// bytes LTP, 28 (index) and 44 quote, 32 (index) and 184 full. A packet
/// carries what its mode carries, whatever the subscription asked for
/// last, so a mode change in flight never publishes a quote of zeros.
fn packet_mode(len: usize, subscribed: FeedMode) -> FeedMode {
    match len {
        8 => FeedMode::Ltp,
        28 | 44 => FeedMode::Quote,
        32 => FeedMode::Depth,
        n if n >= 184 => FeedMode::Depth,
        _ => subscribed,
    }
}

#[derive(Debug, Clone)]
struct SubInfo {
    symbol: String,
    exchange: String,
    mode: FeedMode,
}

pub struct KiteFeed {
    url: String,
    subs: HashMap<u32, SubInfo>,
    symbols: SymbolResolver,
}

impl KiteFeed {
    pub fn new(api_key: &str, access_token: &str, symbols: SymbolResolver) -> Self {
        Self::with_url(WS_URL, api_key, access_token, symbols)
    }

    pub fn with_url(
        base: &str,
        api_key: &str,
        access_token: &str,
        symbols: SymbolResolver,
    ) -> Self {
        Self {
            url: format!(
                "{}?api_key={}&access_token={}",
                base,
                urlencoding::encode(api_key),
                urlencoding::encode(access_token)
            ),
            subs: HashMap::new(),
            symbols,
        }
    }

    /// Kite's mode for an OpenAlgo mode: Quote streams the full packet
    /// (web `mode_map`, 33ef372bf), whose depth the bridge gives only Depth
    /// holders.
    fn kite_mode(mode: FeedMode) -> &'static str {
        match mode {
            FeedMode::Ltp => "ltp",
            FeedMode::Quote | FeedMode::Depth => "full",
        }
    }

    fn tokens(&mut self, subs: &[FeedSubscription], register: bool) -> Vec<(u32, FeedMode)> {
        subs.iter()
            .filter_map(|s| {
                let t = instrument_token(&s.token);
                if t.is_none() {
                    tracing::warn!("No Kite instrument token for {}:{}", s.exchange, s.symbol);
                }
                let t = t?;
                if register {
                    self.subs.insert(
                        t,
                        SubInfo {
                            symbol: s.symbol.clone(),
                            exchange: s.exchange.clone(),
                            mode: s.mode,
                        },
                    );
                } else {
                    self.subs.remove(&t);
                }
                Some((t, s.mode))
            })
            .collect()
    }

    /// Frames by Kite mode, so Quote and Depth tokens go in one `full`
    /// frame, as the web's queue sends them.
    fn mode_frames(tokens: &[(u32, FeedMode)], with_subscribe: bool) -> Vec<Message> {
        let mut out = Vec::new();
        for kite in ["ltp", "full"] {
            let ts: Vec<u32> = tokens
                .iter()
                .filter(|(_, m)| Self::kite_mode(*m) == kite)
                .map(|(t, _)| *t)
                .collect();
            for batch in ts.chunks(BATCH) {
                if with_subscribe {
                    out.push(Message::Text(
                        json!({"a": "subscribe", "v": batch}).to_string(),
                    ));
                }
                out.push(Message::Text(
                    json!({"a": "mode", "v": [kite, batch]}).to_string(),
                ));
            }
        }
        out
    }

    fn parse_binary(&self, data: &[u8]) -> Vec<FeedEvent> {
        if data.len() < 4 {
            // 1-byte frames are Kite's heartbeat.
            return vec![FeedEvent::Heartbeat];
        }
        let n = be_u16(data, 0) as usize;
        let mut off = 2;
        let mut out = Vec::new();
        for _ in 0..n {
            if off + 2 > data.len() {
                break;
            }
            let len = be_u16(data, off) as usize;
            off += 2;
            if off + len > data.len() {
                break;
            }
            self.parse_packet(&data[off..off + len], &mut out);
            off += len;
        }
        out
    }

    fn parse_packet(&self, p: &[u8], out: &mut Vec<FeedEvent>) {
        if p.len() < 8 {
            return;
        }
        let token = be_u32(p, 0);
        let Some(sub) = self.subs.get(&token) else {
            return;
        };
        let packet = Packet {
            bytes: p,
            div: price_divisor(token),
        };
        let mut t = NormalizedTick {
            symbol: sub.symbol.clone(),
            exchange: sub.exchange.clone(),
            mode: packet_mode(p.len(), sub.mode).code(),
            ltp: packet.price(4),
            timestamp_ms: now_ms(),
            ..Default::default()
        };
        let depth = match p.len() {
            28 | 32 => {
                index_packet(&packet, &mut t);
                None
            }
            n if n >= 44 => regular_packet(&packet, &mut t),
            // The 8-byte LTP packet carries no time.
            _ => {
                t.mark_absent(QuoteField::LastTradeTime);
                None
            }
        };
        out.push(FeedEvent::Tick(t));
        if let Some(d) = depth {
            out.push(FeedEvent::Depth(d));
        }
    }

    /// Order postback text frame -> normalised order update.
    pub fn parse_text(&self, text: &str) -> Vec<FeedEvent> {
        let Ok(v) = serde_json::from_str::<Value>(text) else {
            return Vec::new();
        };
        match v.get("type").and_then(Value::as_str) {
            Some("order") => v
                .get("data")
                .map(|d| vec![FeedEvent::OrderUpdate(self.order_update(d))])
                .unwrap_or_default(),
            Some("error") => {
                let detail = v.get("data").and_then(|d| d.as_str()).unwrap_or("");
                tracing::warn!("Kite ticker error: {}", detail);
                Vec::new()
            }
            _ => Vec::new(),
        }
    }

    fn order_update(&self, d: &Value) -> OrderUpdate {
        let s = |k: &str| match d.get(k) {
            Some(Value::String(s)) => s.clone(),
            Some(Value::Null) | None => String::new(),
            Some(other) => other.to_string(),
        };
        let f = |k: &str| d.get(k).and_then(Value::as_f64).unwrap_or(0.0);
        let i = |k: &str| d.get(k).and_then(Value::as_i64).unwrap_or(0);
        let br = s("tradingsymbol");
        let ex = s("exchange");
        let lot = (ex == "MCX")
            .then(|| {
                self.symbols
                    .by_brsymbol(&ex, &br)
                    .map(|r| i64::from(r.lot_size))
            })
            .flatten();
        let units = |q: i64| from_kite_quantity(q, &br, &ex, lot);
        let status = s("status");
        OrderUpdate {
            orderid: s("order_id"),
            symbol: self.symbols.oa_symbol_or_raw(&br, &ex),
            exchange: ex.clone(),
            action: s("transaction_type"),
            quantity: units(i("quantity")),
            price: f("price"),
            trigger_price: f("trigger_price"),
            pricetype: s("order_type"),
            product: s("product"),
            order_status: map_status(&status),
            filled_quantity: units(i("filled_quantity")),
            pending_quantity: units(i("pending_quantity")),
            average_price: f("average_price"),
            rejection_reason: if status == "REJECTED" {
                s("status_message")
            } else {
                String::new()
            },
            ..OrderUpdate::default()
        }
    }
}

/// The divisor that turns a packet's int32 price into rupees, by the
/// segment in the token's low byte (web `_price_divisor`, openalgo#2829, from
/// Kite's websocket docs and its official tickers): currencies (cds) in
/// 10^7, BCD and NCO in 10^4, everything else in paise. Quantities, volume
/// and OI are never scaled.
pub(crate) fn price_divisor(token: u32) -> f64 {
    match token & 0xff {
        3 => 10_000_000.0,  // CDS
        6 | 12 => 10_000.0, // BCD, NCO
        _ => 100.0,
    }
}

/// One Kite packet and its segment's price divisor.
struct Packet<'a> {
    bytes: &'a [u8],
    div: f64,
}

impl Packet<'_> {
    fn price(&self, o: usize) -> f64 {
        f64::from(be_i32(self.bytes, o)) / self.div
    }

    fn qty(&self, o: usize) -> i64 {
        i64::from(be_u32(self.bytes, o))
    }
}

/// A packet time (epoch seconds) in epoch ms; 0 is no time (web
/// `_epoch_ms`).
fn epoch_ms(p: &Packet, o: usize) -> Option<i64> {
    let s = be_u32(p.bytes, o);
    (s > 0).then(|| i64::from(s) * 1000)
}

/// Index packet (Kite docs "Index packet structure"): ltp, high, low,
/// open, close, change, then the exchange time in full mode. Its order is
/// not the quote packet's. An index has no trades: its `ltt` is the
/// exchange time of its value (web `_time_fields`), and the 28-byte packet
/// has none.
fn index_packet(p: &Packet, t: &mut NormalizedTick) {
    t.high = p.price(8);
    t.low = p.price(12);
    t.open = p.price(16);
    t.close = p.price(20);
    t.change = p.price(24);
    if t.close > 0.0 {
        t.change_percent = round2(t.change / t.close * 100.0);
    }
    t.absent = NOT_IN_AN_INDEX_PACKET;
    let exchange_time = (p.bytes.len() == 32).then(|| epoch_ms(p, 28)).flatten();
    match exchange_time {
        Some(ms) => {
            t.last_trade_time_ms = ms;
            // Web `_transform_index_tick`: `exchange_timestamp`.
            t.extras.exchange_time_ms = Some(ms);
        }
        None => t.mark_absent(QuoteField::LastTradeTime),
    }
    // The packet's own change, sent even when it is 0 (web
    // `price_change`, as recorded).
    t.carried = AbsentFields::of(&[QuoteField::Change]);
}

/// Quote (44 bytes) and full (184 bytes) packet of an instrument: the
/// quote fields, and in full mode the trade time, OI, the exchange time and
/// the five-level book, returned beside the tick. The quote packet has no
/// time.
fn regular_packet(p: &Packet, t: &mut NormalizedTick) -> Option<NormalizedDepth> {
    t.last_quantity = p.qty(8);
    t.average_price = p.price(12);
    t.volume = p.qty(16);
    t.total_buy_quantity = p.qty(20);
    t.total_sell_quantity = p.qty(24);
    t.open = p.price(28);
    t.high = p.price(32);
    t.low = p.price(36);
    t.close = p.price(40);
    t.derive_change();
    if p.bytes.len() < 184 {
        t.mark_absent(QuoteField::LastTradeTime);
        return None;
    }
    match epoch_ms(p, 44) {
        Some(ms) => t.last_trade_time_ms = ms,
        None => t.mark_absent(QuoteField::LastTradeTime),
    }
    t.extras.exchange_time_ms = epoch_ms(p, 60);
    t.oi = p.qty(48);
    let level = |o: usize| DepthLevel {
        quantity: p.qty(o),
        price: p.price(o + 4),
        orders: i64::from(be_u16(p.bytes, o + 8)),
    };
    Some(NormalizedDepth {
        symbol: t.symbol.clone(),
        exchange: t.exchange.clone(),
        ltp: t.ltp,
        total_buy_quantity: t.total_buy_quantity,
        total_sell_quantity: t.total_sell_quantity,
        buy: (0..5).map(|i| level(64 + i * 12)).collect(),
        sell: (0..5).map(|i| level(124 + i * 12)).collect(),
        timestamp_ms: t.timestamp_ms,
        ..Default::default()
    })
}

fn be_u16(b: &[u8], o: usize) -> u16 {
    u16::from_be_bytes([b[o], b[o + 1]])
}

fn be_u32(b: &[u8], o: usize) -> u32 {
    u32::from_be_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
}

fn be_i32(b: &[u8], o: usize) -> i32 {
    i32::from_be_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
}

impl BrokerFeed for KiteFeed {
    fn broker(&self) -> &'static str {
        "zerodha"
    }

    fn ws_request(&self) -> Result<WsRequest> {
        self.url
            .as_str()
            .into_client_request()
            .map_err(|_| AppError::Internal("Kite ticker address is invalid".into()))
    }

    fn subscribe_frames(&mut self, subs: &[FeedSubscription]) -> Vec<Message> {
        let tokens = self.tokens(subs, true);
        Self::mode_frames(&tokens, true)
    }

    fn unsubscribe_frames(&mut self, subs: &[FeedSubscription]) -> Vec<Message> {
        let tokens: Vec<u32> = self
            .tokens(subs, false)
            .into_iter()
            .map(|(t, _)| t)
            .collect();
        tokens
            .chunks(BATCH)
            .map(|b| Message::Text(json!({"a": "unsubscribe", "v": b}).to_string()))
            .collect()
    }

    /// Kite switches a subscribed token's mode with one `mode` frame; Quote
    /// and Depth are both Kite's `full`, so a move between them sends
    /// nothing (it provably changes nothing at Kite).
    fn mode_change_frames(
        &mut self,
        old: &FeedSubscription,
        new: &FeedSubscription,
    ) -> Vec<Message> {
        let tokens = self.tokens(std::slice::from_ref(new), true);
        if Self::kite_mode(old.mode) == Self::kite_mode(new.mode) {
            return Vec::new();
        }
        Self::mode_frames(&tokens, false)
    }

    fn parse(&mut self, msg: &Message) -> Vec<FeedEvent> {
        match msg {
            Message::Binary(b) => self.parse_binary(b),
            Message::Text(t) => self.parse_text(t),
            _ => Vec::new(),
        }
    }

    /// The web pings the ticker every 30 s, answered within 10 s
    /// (`zerodha_websocket.py`: `PING_INTERVAL`, `PING_TIMEOUT`). Kite's own
    /// one-byte heartbeats keep a quiet socket alive too; the ping also
    /// finds a half-open one sooner than the stall watchdog.
    fn heartbeat(&self) -> Option<(Duration, Message)> {
        Some((WEB_PING_INTERVAL, ping()))
    }

    fn heartbeat_reply_timeout(&self) -> Option<Duration> {
        Some(WEB_PING_TIMEOUT)
    }
}
