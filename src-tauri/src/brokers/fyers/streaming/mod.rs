//! Fyers streaming (web `streaming/fyers_hsm_websocket.py`,
//! `fyers_mapping.py`, `fyers_token_converter.py`, `fyers_adapter.py`,
//! `fyers_tbt_websocket.py`, `fyers_order_adapter.py`).
//!
//! HSM market data (`HsmFeed`):
//! * `wss://socket.fyers.in/hsm/v1-5/prod` with **no** `Authorization`
//!   header (the gateway silently drops a handshake that carries one,
//!   `fyers_hsm_websocket.py` `_run_websocket`).
//! * Auth is in-band: a binary request-type-1 frame carrying the `hsm_key`
//!   claim of the access-token JWT; the reply's first field is `"K"` when
//!   accepted (`_auth_response_ok`). Subscriptions wait for it.
//! * Topics: `sf|<seg>|<fytoken[10:]>` (LTP/quote), `dp|<seg>|<fytoken[10:]>`
//!   (5-level depth), `if|<seg>|<index display name>` (indices, any mode);
//!   `<seg>` from `fytoken[:4]` (`fyers_token_converter.py`
//!   `_convert_to_hsm_token`). The fytoken is the master's token column.
//! * Data frames: type 6, scrip count `[7:9]` big-endian, then 83 snapshot /
//!   85 update records (`_parse_data_feed`). Values are big-endian `i32`
//!   with `-2147483648` meaning absent; the topic id is read in host
//!   (little-endian) order, as the web does.
//! * Prices: `value / (10^precision * multiplier)`, the official SDK's
//!   formula, rounded to the precision (`fyers_mapping.py` `_price_scale`).
//!   Precision is per instrument: 2 for equity, F&O and commodity, 4 for
//!   currency. An index's first answer cut short before them divides by 100.
//! * Several first answers come in one message, each with the same trailing
//!   part, an index's too (`Cursor::trailing`): unread, it hid every symbol
//!   after the index (web openalgo#2932).
//! * HSM has no selective unsubscribe (web `unsubscribe_symbols`); an
//!   unsubscribed topic is dropped locally and is gone after a reconnect.
//! * A subscribe frame carries at most 100 topics and 2048 bytes
//!   (`frames`, openalgo#2735): a larger one was acknowledged and streamed
//!   nothing. For a symbol whose quote and depth topics are in one frame
//!   Fyers streams the depth alone (measured in web openalgo#2982), so the two
//!   kinds go in frames of their own, quotes first.
//! * Nothing Fyers does not send is published (web #2318, #2323, #2376): an
//!   update frame is applied whole and published once; a field the record
//!   does not hold is marked absent and left out of the frames, never sent
//!   as 0; a depth message carries only the book (the bridge gives it the
//!   quote feed's LTP and quote fields, `feed::bridge::depth_update`, never a
//!   bid/ask midpoint), and one sent before the scrip's first quote goes
//!   again once it comes; an index has no order book, so it gets no depth
//!   message, only its real value, and no trade time.
//! * LTP, Quote and Depth of one instrument are one effective subscription
//!   on the manager, which counts references per mode, and a frame is
//!   routed by its HSM topic name only: the web's shared callback slot and
//!   symbol-name fallbacks (#2376) have no counterpart here.
//!
//! TBT 50-level depth (`TbtFeed`, in `tbt`): `wss://rtsocket-api.fyers.in/versova`,
//! `authorization: app_id:access_token`, JSON subscribe, protobuf
//! `SocketMessage` frames (`msg.proto`), text `ping` every 10 s.
//!
//! Order updates (`OrderFeed`, in `order_feed`): `wss://socket.fyers.in/trade/v3`,
//! `Authorization: app_id:access_token`, `{"T":"SUB_ORD",...}` after open.
//!
//! Both are re-exported here, so every `streaming::` path holds.

mod frames;
mod order_feed;
pub(crate) mod plan_limits;
mod tbt;

pub use frames::{chunk_topics, MAX_FRAME_BYTES, MAX_TOPICS_PER_FRAME};
pub use order_feed::*;
pub use tbt::*;

use crate::brokers::common::mpp::py_round;
use crate::brokers::common::streaming::{
    now_ms, AbsentFields, BrokerFeed, BrokerField, BrokerValue, FeedEvent, FeedMode,
    FeedSubscription, Message, NormalizedDepth, NormalizedTick, QuoteField, WsRequest,
};
use crate::brokers::common::symbols::SymbolResolver;
use crate::brokers::types::{AuthToken, DepthLevel};
use crate::error::{AppError, Result};
use crate::security::Secret;
use std::collections::{HashMap, HashSet};
use std::time::Duration;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::HeaderValue;

pub const HSM_URL: &str = "wss://socket.fyers.in/hsm/v1-5/prod";
pub const TBT_URL: &str = "wss://rtsocket-api.fyers.in/versova";
pub const ORDER_WS_URL: &str = "wss://socket.fyers.in/trade/v3";

/// web `self.source`.
pub const HSM_SOURCE: &str = "OpenAlgo-HSM";
/// web subscription channel.
pub const HSM_CHANNEL: u8 = 11;
/// Absent value marker in HSM frames.
pub const HSM_ABSENT: i32 = i32::MIN;

/// web `DATA_FIELDS` (scrip feed).
pub const DATA_FIELDS: &[&str] = &[
    "ltp",
    "vol_traded_today",
    "last_traded_time",
    "exch_feed_time",
    "bid_size",
    "ask_size",
    "bid_price",
    "ask_price",
    "last_traded_qty",
    "tot_buy_qty",
    "tot_sell_qty",
    "avg_trade_price",
    "OI",
    "low_price",
    "high_price",
    "Yhigh",
    "Ylow",
    "lower_ckt",
    "upper_ckt",
    "open_price",
    "prev_close_price",
    "type",
    "symbol",
];

/// web `INDEX_FIELDS`.
pub const INDEX_FIELDS: &[&str] = &[
    "ltp",
    "prev_close_price",
    "exch_feed_time",
    "high_price",
    "low_price",
    "open_price",
    "type",
    "symbol",
];

/// web `DEPTH_FIELDS`: bid prices 1-5, ask prices 1-5, bid sizes, ask
/// sizes, bid orders, ask orders, then type and symbol (32 fields).
pub const DEPTH_FIELD_COUNT: usize = 32;

/// `fytoken[:4]` -> HSM segment (web `EXCHANGE_SEGMENTS`).
pub fn hsm_segment(code: &str) -> Option<&'static str> {
    match code {
        "1010" => Some("nse_cm"),
        "1011" => Some("nse_fo"),
        "1120" => Some("mcx_fo"),
        "1210" => Some("bse_cm"),
        "1211" => Some("bse_fo"),
        "1212" => Some("bcs_fo"),
        "1012" => Some("cde_fo"),
        "1020" => Some("nse_com"),
        _ => None,
    }
}

/// Kind of an HSM topic.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Topic {
    Scrip,
    Index,
    Depth,
}

impl Topic {
    pub fn of(name: &str) -> Option<Topic> {
        if name.starts_with("sf|") {
            Some(Topic::Scrip)
        } else if name.starts_with("if|") {
            Some(Topic::Index)
        } else if name.starts_with("dp|") {
            Some(Topic::Depth)
        } else {
            None
        }
    }

    fn field_len(self) -> usize {
        match self {
            Topic::Scrip => DATA_FIELDS.len(),
            Topic::Index => INDEX_FIELDS.len(),
            Topic::Depth => DEPTH_FIELD_COUNT,
        }
    }
}

/// HSM topics for one subscription (web `_convert_to_hsm_token`): an index
/// is always `if|` (a depth subscriber gets its value: an index has no
/// order book); a scrip
/// is `sf|`, plus `dp|` when depth is wanted (the desktop serves every mode
/// of an instrument from one effective subscription, so a depth
/// subscription still needs the quote topic).
pub fn hsm_topics(fytoken: &str, brsymbol: &str, index_name: &str, mode: FeedMode) -> Vec<String> {
    let (Some(code), true) = (fytoken.get(..4), fytoken.len() >= 10) else {
        return Vec::new();
    };
    let Some(seg) = hsm_segment(code) else {
        return Vec::new();
    };
    if brsymbol.ends_with("-INDEX") {
        let name = if index_name.is_empty() {
            brsymbol
                .split_once(':')
                .map(|(_, s)| s)
                .unwrap_or(brsymbol)
                .replace("-INDEX", "")
        } else {
            index_name.to_string()
        };
        return vec![format!("if|{}|{}", seg, name)];
    }
    let suffix = &fytoken[10..];
    let mut v = vec![format!("sf|{}|{}", seg, suffix)];
    if mode == FeedMode::Depth {
        v.push(format!("dp|{}|{}", seg, suffix));
    }
    v
}

/// web `_create_auth_message`.
pub fn auth_frame(hsm_key: &str, source: &str) -> Vec<u8> {
    let size = 18 + hsm_key.len() + source.len();
    let mut b = Vec::with_capacity(size);
    b.extend(((size - 2) as u16).to_be_bytes());
    b.push(1); // request type: authentication
    b.push(4); // field count
    b.push(1);
    b.extend((hsm_key.len() as u16).to_be_bytes());
    b.extend(hsm_key.as_bytes());
    b.push(2);
    b.extend(1u16.to_be_bytes());
    b.push(b'P'); // production mode
    b.push(3);
    b.extend(1u16.to_be_bytes());
    b.push(1);
    b.push(4);
    b.extend((source.len() as u16).to_be_bytes());
    b.extend(source.as_bytes());
    b
}

/// web `_create_subscription_message`.
pub fn subscribe_frame(topics: &[String], channel: u8) -> Vec<u8> {
    let mut scrips = Vec::new();
    scrips.extend((topics.len() as u16).to_be_bytes());
    for t in topics {
        let bytes = t.as_bytes();
        scrips.push(bytes.len().min(255) as u8);
        scrips.extend(&bytes[..bytes.len().min(255)]);
    }
    let mut b = Vec::with_capacity(scrips.len() + 11);
    b.extend(((6 + scrips.len()) as u16).to_be_bytes());
    b.push(4); // request type: subscribe
    b.push(2); // field count
    b.push(1);
    b.extend((scrips.len() as u16).to_be_bytes());
    b.extend(scrips);
    b.push(2);
    b.extend(1u16.to_be_bytes());
    b.push(channel);
    b
}

/// web `_auth_response_ok`: field 1 of a type-1 frame is `"K"`.
pub fn auth_response_ok(data: &[u8]) -> bool {
    if data.len() < 8 {
        return false;
    }
    let len = u16::from_be_bytes([data[5], data[6]]) as usize;
    data.get(7..7 + len) == Some(b"K".as_slice())
}

#[derive(Debug, Clone)]
struct TopicSub {
    symbol: String,
    exchange: String,
    mode: FeedMode,
}

#[derive(Debug, Clone)]
struct TopicState {
    name: String,
    kind: Topic,
    values: Vec<Option<i32>>,
    multiplier: u16,
    precision: u8,
    /// The exchange's number of the instrument, as the first answer names it.
    exchange_token: Option<u32>,
}

/// The part every first answer ends with.
struct Trailing {
    /// The multiplier and the precision, when both are there.
    scale: Option<(u16, u8)>,
    exchange_token: Option<u32>,
    /// Whether the part is whole: only then is the next record's place known.
    whole: bool,
}

/// Bytes cursor that never panics.
struct Cursor<'a> {
    b: &'a [u8],
    off: usize,
}

impl<'a> Cursor<'a> {
    fn u8(&mut self) -> Option<u8> {
        let v = *self.b.get(self.off)?;
        self.off += 1;
        Some(v)
    }
    fn u16_be(&mut self) -> Option<u16> {
        let s = self.b.get(self.off..self.off + 2)?;
        self.off += 2;
        Some(u16::from_be_bytes([s[0], s[1]]))
    }
    fn u16_le(&mut self) -> Option<u16> {
        let s = self.b.get(self.off..self.off + 2)?;
        self.off += 2;
        Some(u16::from_le_bytes([s[0], s[1]]))
    }
    fn i32_be(&mut self) -> Option<i32> {
        let s = self.b.get(self.off..self.off + 4)?;
        self.off += 4;
        Some(i32::from_be_bytes([s[0], s[1], s[2], s[3]]))
    }
    fn bytes(&mut self, n: usize) -> Option<&'a [u8]> {
        let s = self.b.get(self.off..self.off + n)?;
        self.off += n;
        Some(s)
    }
    fn skip(&mut self, n: usize) {
        self.off = (self.off + n).min(self.b.len());
    }
    /// Two unused bytes, the multiplier, the precision and three strings
    /// (exchange, exchange token, symbol).
    fn trailing(&mut self) -> Trailing {
        self.skip(2);
        let scale = self.u16_be().zip(self.u8());
        let strings = if scale.is_some() { 3 } else { 0 };
        let strings: Vec<&[u8]> = (0..strings)
            .map_while(|_| self.u8().and_then(|len| self.bytes(usize::from(len))))
            .collect();
        Trailing {
            scale,
            exchange_token: strings
                .get(1)
                .and_then(|text| std::str::from_utf8(text).ok()?.parse().ok()),
            whole: strings.len() == 3,
        }
    }
    fn values(&mut self, count: usize) -> Vec<Option<i32>> {
        (0..count)
            .map_while(|_| self.i32_be())
            .map(|v| (v != HSM_ABSENT).then_some(v))
            .collect()
    }
}

/// The HSM market-data feed.
pub struct HsmFeed {
    url: String,
    token: Secret,
    hsm_key: Secret,
    symbols: SymbolResolver,
    /// Subscribed topics (removed on unsubscribe).
    topics: HashMap<String, TopicSub>,
    /// Topic id -> state, for this connection (cleared on reconnect).
    live: HashMap<u16, TopicState>,
}

fn read_hsm_key(raw: &str) -> Result<String> {
    let claims = super::auth::decode_jwt_claims(raw).ok_or_else(|| {
        AppError::Auth(
            "Your Fyers session cannot be used for live market data. Log in to Fyers again.".into(),
        )
    })?;
    if claims.exp > 0 && claims.exp < chrono::Utc::now().timestamp() {
        return Err(super::session_expired());
    }
    claims.hsm_key.filter(|k| !k.is_empty()).ok_or_else(|| {
        AppError::Auth(
            "Your Fyers session cannot be used for live market data. Log in to Fyers again.".into(),
        )
    })
}

impl HsmFeed {
    pub fn new(url: &str, auth: &AuthToken, symbols: SymbolResolver) -> Result<Self> {
        let (_, access) = auth.pair().ok_or_else(super::session_expired)?;
        let hsm_key = read_hsm_key(access)?;
        Ok(Self {
            url: url.to_string(),
            token: Secret::new(access),
            hsm_key: Secret::new(hsm_key),
            symbols,
            topics: HashMap::new(),
            live: HashMap::new(),
        })
    }

    fn index_name(&self, s: &FeedSubscription) -> String {
        self.symbols
            .by_symbol(&s.exchange, &s.symbol)
            .map(|r| r.name)
            .unwrap_or_default()
    }

    fn topics_for(&self, s: &FeedSubscription) -> Vec<String> {
        let t = hsm_topics(&s.token, &s.brsymbol, &self.index_name(s), s.mode);
        if t.is_empty() {
            tracing::warn!(
                "No Fyers feed topic for {}:{} (token not in the master)",
                s.exchange,
                s.symbol
            );
        }
        t
    }

    fn register(&mut self, subs: &[FeedSubscription]) -> Vec<String> {
        let mut new = Vec::new();
        for s in subs {
            for t in self.topics_for(s) {
                let entry = TopicSub {
                    symbol: s.symbol.clone(),
                    exchange: s.exchange.clone(),
                    mode: s.mode,
                };
                self.topics.insert(t.clone(), entry);
                if !new.contains(&t) {
                    new.push(t);
                }
            }
        }
        new
    }

    /// The subscribe frames for `topics`, each within the HSM caps
    /// (`frames`, openalgo#2735): the quote and index topics first, then the
    /// depth topics in frames of their own. For a symbol with both in one
    /// frame Fyers streams the depth alone (web openalgo#2982).
    fn frames(topics: &[String]) -> Vec<Message> {
        let (depth, quotes): (Vec<String>, Vec<String>) =
            topics.iter().cloned().partition(|t| t.starts_with("dp|"));
        let frames: Vec<Message> = [quotes, depth]
            .iter()
            .flat_map(|kind| chunk_topics(kind))
            .map(|c| Message::Binary(subscribe_frame(c, HSM_CHANNEL)))
            .collect();
        if !frames.is_empty() {
            let largest = frames.iter().map(Message::len).max().unwrap_or(0);
            tracing::debug!(
                "Fyers HSM subscribe: {} topics in {} frames, largest frame {} bytes",
                topics.len(),
                frames.len(),
                largest
            );
        }
        frames
    }

    fn parse_binary(&mut self, data: &[u8]) -> Vec<FeedEvent> {
        if data.len() < 3 {
            return Vec::new();
        }
        match data[2] {
            1 => {
                if auth_response_ok(data) {
                    vec![FeedEvent::AuthOk]
                } else {
                    tracing::warn!("Fyers HSM refused the session key");
                    vec![FeedEvent::AuthFailed(
                        "Fyers refused the live market data session. Log in to Fyers again.".into(),
                    )]
                }
            }
            6 => self.parse_data_feed(data),
            _ => Vec::new(),
        }
    }

    fn parse_data_feed(&mut self, data: &[u8]) -> Vec<FeedEvent> {
        let mut out = Vec::new();
        if data.len() < 9 {
            return out;
        }
        let count = u16::from_be_bytes([data[7], data[8]]);
        let mut c = Cursor { b: data, off: 9 };
        for _ in 0..count {
            let ok = match c.u8() {
                Some(83) => self.snapshot(&mut c, &mut out),
                Some(85) => self.update(&mut c, &mut out),
                _ => false,
            };
            if !ok {
                break;
            }
        }
        out
    }

    fn snapshot(&mut self, c: &mut Cursor<'_>, out: &mut Vec<FeedEvent>) -> bool {
        let (Some(id), Some(len)) = (c.u16_le(), c.u8()) else {
            return false;
        };
        let Some(name) = c
            .bytes(len as usize)
            .map(|b| String::from_utf8_lossy(b).into_owned())
        else {
            return false;
        };
        let Some(kind) = Topic::of(&name) else {
            // Unknown layout: the rest of the frame cannot be located.
            return false;
        };
        let Some(count) = c.u8() else {
            return false;
        };
        let mut values = c.values(count as usize);
        values.resize(kind.field_len().max(values.len()), None);
        values.truncate(kind.field_len());
        let end = c.trailing();
        // An index cut short here still gives its price, as on the web.
        if !end.whole && kind != Topic::Index {
            return false;
        }
        // web `_price_scale` defaults.
        let (multiplier, precision) = end.scale.unwrap_or((1, 2));
        let state = TopicState {
            name,
            kind,
            values,
            multiplier,
            precision,
            exchange_token: end.exchange_token,
        };
        self.emit(&state, SNAPSHOT, out);
        let first_quote = (kind == Topic::Scrip
            && !self.live.values().any(|s| s.name == state.name))
        .then(|| state.name.clone());
        // Only topics this feed subscribed are kept, so the map is bounded
        // by the subscriptions.
        if self.topics.contains_key(&state.name) {
            self.live.insert(id, state);
        } else {
            self.live.remove(&id);
        }
        // A depth sent before the scrip's first quote went out without the
        // quote fields; it goes once more, now complete (web
        // `depth_awaiting_quote`). A later quote, an update or another
        // snapshot of the same feed, does not send it again.
        if let Some(depth) = first_quote.and_then(|n| self.sibling(&n, "sf|", "dp|")) {
            self.emit(depth, SNAPSHOT, out);
        }
        end.whole
    }

    /// The live state of the scrip's other feed (`sf|<seg>|<token>` and
    /// `dp|<seg>|<token>` name one scrip): a depth message carries only the
    /// book, and its quote is the symbol feed's.
    fn sibling(&self, topic: &str, from: &str, to: &str) -> Option<&TopicState> {
        let other = format!("{}{}", to, topic.strip_prefix(from)?);
        self.live.values().find(|s| s.name == other)
    }

    fn update(&mut self, c: &mut Cursor<'_>, out: &mut Vec<FeedEvent>) -> bool {
        let (Some(id), Some(count)) = (c.u16_le(), c.u8()) else {
            return false;
        };
        let values = c.values(count as usize);
        let Some(mut state) = self.live.remove(&id) else {
            return true;
        };
        let mut changed = false;
        for (i, v) in values.into_iter().enumerate() {
            if let (Some(v), Some(slot)) = (v, state.values.get_mut(i)) {
                if *slot != Some(v) {
                    *slot = Some(v);
                    changed = true;
                }
            }
        }
        if changed {
            self.emit(&state, LIVE, out);
        }
        if self.topics.contains_key(&state.name) {
            self.live.insert(id, state);
        }
        true
    }

    /// `update` is the web's `update_type` for the message: `snapshot` for
    /// a full record (83), `live` for an update (85, fyers_hsm_websocket.py
    /// `_parse_update_data`).
    fn emit(&self, st: &TopicState, update: &'static str, out: &mut Vec<FeedEvent>) {
        let Some(sub) = self.topics.get(&st.name) else {
            return;
        };
        let now = now_ms();
        let typed = |mut t: NormalizedTick| {
            t.broker_fields
                .set(BrokerField::UpdateType, BrokerValue::Text(update));
            FeedEvent::Tick(t)
        };
        match st.kind {
            Topic::Scrip => out.push(typed(scrip_tick(sub, st, now))),
            // An index has no order book: its tick serves every mode,
            // depth included, and no levels are made up around its value
            // (web `map_index_to_depth`, #2318).
            Topic::Index => out.push(typed(index_tick(sub, st, now))),
            Topic::Depth => {
                if sub.mode == FeedMode::Depth {
                    let quote = self.sibling(&st.name, "dp|", "sf|");
                    let mut book = depth_event(sub, st, quote, now);
                    // fyers_adapter.py:555: a book message's own update_type.
                    book.broker_fields
                        .set(BrokerField::UpdateType, BrokerValue::Text(update));
                    out.push(FeedEvent::Depth(book));
                }
            }
        }
    }
}

impl TopicState {
    /// Field `i` in rupees (web `_price_scale` and `convert_price`): the
    /// SDK's `raw / (10^precision * multiplier)`, rounded to the precision;
    /// 0 for an absent or zero value. A zero multiplier counts as 1, so a
    /// bad field never zeroes or skips the conversion.
    fn price(&self, i: usize) -> f64 {
        match field(self, i) {
            Some(x) if x != 0 => {
                let divisor =
                    10f64.powi(i32::from(self.precision)) * f64::from(self.multiplier.max(1));
                py_round(f64::from(x) / divisor, i32::from(self.precision))
            }
            _ => 0.0,
        }
    }
}

fn int(v: Option<i32>) -> i64 {
    v.map(i64::from).unwrap_or(0)
}

fn field(st: &TopicState, i: usize) -> Option<i32> {
    st.values.get(i).copied().flatten()
}

/// web `update_type` (fyers_adapter.py:464, fyers_hsm_websocket.py:779).
const SNAPSHOT: &str = "snapshot";
const LIVE: &str = "live";

/// Where a scrip (`sf`) record carries each quote field (`DATA_FIELDS`).
const SCRIP_SOURCES: [(usize, QuoteField); 11] = [
    (1, QuoteField::Volume),
    (2, QuoteField::LastTradeTime),
    (8, QuoteField::LastQuantity),
    (9, QuoteField::TotalBuyQuantity),
    (10, QuoteField::TotalSellQuantity),
    (11, QuoteField::AveragePrice),
    (12, QuoteField::OpenInterest),
    (13, QuoteField::Low),
    (14, QuoteField::High),
    (19, QuoteField::Open),
    (20, QuoteField::Close),
];

/// Where an index (`if`) record carries each (`INDEX_FIELDS`).
const INDEX_SOURCES: [(usize, QuoteField); 4] = [
    (1, QuoteField::Close),
    (3, QuoteField::High),
    (4, QuoteField::Low),
    (5, QuoteField::Open),
];

/// What an index record never carries: no trade (so no trade time), no
/// volume, average price, traded quantity, book totals or OI.
const NOT_IN_INDEX_RECORDS: AbsentFields = AbsentFields::of(&[
    QuoteField::LastTradeTime,
    QuoteField::Volume,
    QuoteField::AveragePrice,
    QuoteField::LastQuantity,
    QuoteField::TotalBuyQuantity,
    QuoteField::TotalSellQuantity,
    QuoteField::OpenInterest,
]);

/// The fields of `sources` the record does not hold (HSM's absent marker,
/// or never sent): a field is published only when Fyers sent it (web
/// #2376). With no LTP or previous close there is no change either.
fn absent_from(
    st: &TopicState,
    sources: &[(usize, QuoteField)],
    never: AbsentFields,
) -> AbsentFields {
    let absent = sources
        .iter()
        .filter(|(i, _)| field(st, *i).is_none())
        .fold(never, |a, (_, f)| a.with(*f));
    if field(st, 0).is_none() || absent.contains(QuoteField::Close) {
        absent.with(QuoteField::Change)
    } else {
        absent
    }
}

fn scrip_tick(sub: &TopicSub, st: &TopicState, now: i64) -> NormalizedTick {
    let p = |i| st.price(i);
    let mut t = NormalizedTick {
        symbol: sub.symbol.clone(),
        exchange: sub.exchange.clone(),
        mode: sub.mode.code(),
        ltp: p(0),
        volume: int(field(st, 1)),
        last_trade_time_ms: int(field(st, 2)) * 1000,
        last_quantity: int(field(st, 8)),
        total_buy_quantity: int(field(st, 9)),
        total_sell_quantity: int(field(st, 10)),
        average_price: p(11),
        oi: int(field(st, 12)),
        low: p(13),
        high: p(14),
        open: p(19),
        close: p(20),
        timestamp_ms: now,
        absent: absent_from(st, &SCRIP_SOURCES, AbsentFields::default()),
        ..Default::default()
    };
    // A symbol-feed record is the whole quote whatever the subscription
    // (the web publishes it to LTP holders too, with OI): a Quote packet
    // that carries OI when Fyers sent it.
    t.mode = FeedMode::Quote.code();
    if field(st, 12).is_some() {
        t.mark_carried(QuoteField::OpenInterest);
    }
    scrip_extras(&mut t, st);
    t.derive_change();
    t
}

/// The web quote's extra keys (`fyers_mapping.py` `map_to_openalgo_quote`):
/// best bid and ask with sizes, circuit limits and the exchange feed time,
/// each only when the record holds it.
fn scrip_extras(t: &mut NormalizedTick, st: &TopicState) {
    let price = |i| field(st, i).map(|_| st.price(i));
    let qty = |i| field(st, i).map(i64::from);
    t.extras.bid_quantity = qty(4);
    t.extras.ask_quantity = qty(5);
    t.extras.bid_price = price(6);
    t.extras.ask_price = price(7);
    t.extras.lower_circuit = price(17);
    t.extras.upper_circuit = price(18);
    t.extras.exchange_time_ms = field(st, 3).map(|s| i64::from(s) * 1000);
}

fn index_tick(sub: &TopicSub, st: &TopicState, now: i64) -> NormalizedTick {
    let p = |i| st.price(i);
    let mut t = NormalizedTick {
        symbol: sub.symbol.clone(),
        exchange: sub.exchange.clone(),
        mode: sub.mode.code(),
        ltp: p(0),
        close: p(1),
        high: p(3),
        low: p(4),
        open: p(5),
        timestamp_ms: now,
        absent: absent_from(st, &INDEX_SOURCES, NOT_IN_INDEX_RECORDS),
        ..Default::default()
    };
    // web `map_to_openalgo_quote`: an index record's feed time goes out as
    // `exchange_time` too.
    t.extras.exchange_time_ms = field(st, 2).map(|s| i64::from(s) * 1000);
    t.extras.index_token = st.exchange_token;
    t.derive_change();
    t
}

/// web `map_to_openalgo_depth`: levels with a price only. A Fyers depth
/// message has no LTP, so none is set (0): the bridge gives the frame the
/// quote feed's last traded price and quote fields, as the web's adapter
/// merges the latest symbol-feed quote (`get_latest_quote`), never the
/// bid/ask midpoint it used to invent (#2318). The book totals are the
/// symbol feed's too (`tot_buy_qty`, `tot_sell_qty`; 0 before its first
/// quote), not a sum of the five levels.
fn depth_event(
    sub: &TopicSub,
    st: &TopicState,
    quote: Option<&TopicState>,
    now: i64,
) -> NormalizedDepth {
    let p = |i| st.price(i);
    let mut buy = Vec::new();
    let mut sell = Vec::new();
    for i in 0..5 {
        let bp = p(i);
        if bp > 0.0 {
            buy.push(DepthLevel {
                price: bp,
                quantity: int(field(st, 10 + i)),
                orders: int(field(st, 20 + i)),
            });
        }
        let ap = p(5 + i);
        if ap > 0.0 {
            sell.push(DepthLevel {
                price: ap,
                quantity: int(field(st, 15 + i)),
                orders: int(field(st, 25 + i)),
            });
        }
    }
    // A depth message has no LTP and no totals: they are the symbol feed's
    // (left out before its first quote, as the web does).
    let mut absent = AbsentFields::of(&[QuoteField::Ltp]);
    let (tbq, tsq) = (
        quote.and_then(|q| field(q, 9)),
        quote.and_then(|q| field(q, 10)),
    );
    if tbq.is_none() {
        absent = absent.with(QuoteField::TotalBuyQuantity);
    }
    if tsq.is_none() {
        absent = absent.with(QuoteField::TotalSellQuantity);
    }
    NormalizedDepth {
        symbol: sub.symbol.clone(),
        exchange: sub.exchange.clone(),
        ltp: 0.0,
        total_buy_quantity: int(tbq),
        total_sell_quantity: int(tsq),
        buy,
        sell,
        timestamp_ms: now,
        absent,
        ..Default::default()
    }
}

impl BrokerFeed for HsmFeed {
    fn broker(&self) -> &'static str {
        "fyers"
    }

    /// HSM has no unsubscribe: a released topic streams, and Fyers counts
    /// it against the plan, until this socket closes (`plan_limits`).
    fn releases_linger(&self) -> bool {
        true
    }

    fn ws_request(&self) -> Result<WsRequest> {
        // Re-check expiry on every (re)connect so a rolled-over token stops
        // the reconnect loop instead of hammering the gateway.
        read_hsm_key(self.token.expose())?;
        let mut req = self
            .url
            .as_str()
            .into_client_request()
            .map_err(|_| AppError::Internal("Fyers feed address is invalid".into()))?;
        req.headers_mut()
            .insert("User-Agent", HeaderValue::from_static("OpenAlgo-HSM/1.0"));
        Ok(req)
    }

    fn on_connected(&mut self) -> Vec<Message> {
        self.live.clear();
        vec![Message::Binary(auth_frame(
            self.hsm_key.expose(),
            HSM_SOURCE,
        ))]
    }

    fn awaits_auth_ack(&self) -> bool {
        true
    }

    fn subscribe_frames(&mut self, subs: &[FeedSubscription]) -> Vec<Message> {
        let topics = self.register(subs);
        Self::frames(&topics)
    }

    fn unsubscribe_frames(&mut self, subs: &[FeedSubscription]) -> Vec<Message> {
        for s in subs {
            for t in self.topics_for(&s.with_mode(FeedMode::Depth)) {
                self.topics.remove(&t);
            }
        }
        self.live.retain(|_, st| self.topics.contains_key(&st.name));
        Vec::new()
    }

    fn mode_change_frames(
        &mut self,
        old: &FeedSubscription,
        new: &FeedSubscription,
    ) -> Vec<Message> {
        let before: HashSet<String> = self.topics_for(old).into_iter().collect();
        let after = self.topics_for(new);
        for t in before.iter().filter(|t| !after.contains(t)) {
            self.topics.remove(t);
        }
        self.live.retain(|_, st| self.topics.contains_key(&st.name));
        let added: Vec<FeedSubscription> = vec![new.clone()];
        let registered = self.register(&added);
        let fresh: Vec<String> = registered
            .into_iter()
            .filter(|t| !before.contains(t))
            .collect();
        Self::frames(&fresh)
    }

    fn parse(&mut self, msg: &Message) -> Vec<FeedEvent> {
        match msg {
            Message::Binary(b) => self.parse_binary(b),
            _ => Vec::new(),
        }
    }

    fn heartbeat(&self) -> Option<(Duration, Message)> {
        // web `ping_interval=30`: protocol pings keep a quiet socket alive
        // and the pongs feed the stall watchdog.
        Some((Duration::from_secs(30), Message::Ping(Vec::new())))
    }
}

/// A socket request carrying `name: value` as a header: the order and
/// depth sockets authenticate this way.
fn request_with_auth(url: &str, name: &'static str, value: &str) -> Result<WsRequest> {
    let mut req = url
        .into_client_request()
        .map_err(|_| AppError::Internal("Fyers feed address is invalid".into()))?;
    let v = HeaderValue::from_str(value).map_err(|_| super::session_expired())?;
    req.headers_mut().insert(name, v);
    Ok(req)
}
