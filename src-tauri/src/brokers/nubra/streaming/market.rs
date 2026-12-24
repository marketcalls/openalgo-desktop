//! Live prices from Market Data V2 (web `streaming/market_socket.py` and
//! `nubra_adapter.py`).
//!
//! Nubra splits a symbol's data over channels: `fast` has the last price,
//! `stats` the volume and open interest, `orderbook` the book, and `candle` the
//! day's open, high and low. Each mode needs some of them, and an update is
//! merged with what the other channels said before it is published. A command
//! is a text frame, `subscribe <channel> <json>` or `unsubscribe <channel>
//! <json>`, and says only what changed; a new connection starts with nothing
//! subscribed. Nubra answers a command only to refuse it, in a text frame.
//!
//! An instrument is subscribed once, at the richest mode held (see
//! `BrokerFeed::subscribe_frames`), so Depth also asks for `candle`, which the
//! web asks for only when a Quote client holds the symbol too: one may, and its
//! frames would lose the day's prices.

use super::super::market_data_v2::{identified, Instrument};
use super::super::Api;
use super::closes::{Answer, Closes};
use super::market_frames::{read_frame, Item, Update};
use super::stream::{Changed, Channel, Stream};
use super::{loggable, login_refused, SocketAddress};
use crate::brokers::common::streaming::{
    ping, BrokerFeed, Ended, FeedEvent, FeedSubscription, Message, PrepareError, Reconnect,
    ReleaseAnswer, StopKind, WsRequest, WEB_PING_TIMEOUT,
};
use crate::brokers::types::{AuthToken, QuoteKey};
use crate::error::Result;
use async_trait::async_trait;
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll};
use std::time::Duration;
use tokio::time::Sleep;

/// The field of `env_info` that names this socket.
const SOCKET: &str = "market_v2_ws_url";

const REFUSED: &str =
    "Nubra did not accept the session for live prices. Log in to Nubra again to restart them.";

/// Nubra's close codes for a session it will not serve: no token or a wrong
/// one, an expired one, an account without market data, a token that is not
/// from an API login.
const LOGIN_NEEDED: [u16; 4] = [4001, 4002, 4004, 4006];

/// Web `run_forever(ping_interval=20, ping_timeout=10)`.
const PING_INTERVAL: Duration = Duration::from_secs(20);

/// Wait before asking again for symbols Nubra could not look up because it was
/// reloading its instruments.
const ASK_AGAIN: Duration = Duration::from_secs(60);

/// How long after a reconnect a book waits for its symbol's price, which Nubra
/// sends when `fast` is subscribed.
const PRICE_WAIT: Duration = Duration::from_secs(5);

/// The items asked for on each channel.
type Asked = BTreeMap<Channel, BTreeSet<Item>>;

/// `verb` for `items` of a channel, `None` when there are none.
fn command(verb: &str, channel: Channel, items: &BTreeSet<Item>) -> Option<Message> {
    #[derive(Default, Serialize)]
    struct Body<'a> {
        #[serde(rename = "refIds", skip_serializing_if = "Vec::is_empty")]
        ref_ids: Vec<i64>,
        #[serde(skip_serializing_if = "Vec::is_empty")]
        indexes: Vec<&'a str>,
        #[serde(skip_serializing_if = "Option::is_none")]
        bucket: Option<&'static str>,
    }
    if items.is_empty() {
        return None;
    }
    let mut body = Body {
        bucket: (channel == Channel::Candle).then_some("1d"),
        ..Default::default()
    };
    for item in items {
        match item {
            Item::Ref(id) => body.ref_ids.push(*id),
            Item::Name(name) => body.indexes.push(name),
        }
    }
    let body = serde_json::to_string(&body).ok()?;
    Some(Message::Text(format!(
        "{} {} {}",
        verb,
        channel.name(),
        body
    )))
}

/// Whether `wait` has just ended; it is taken off then.
fn over(wait: &mut Option<Pin<Box<Sleep>>>, cx: &mut Context<'_>) -> bool {
    let ended = wait
        .as_mut()
        .is_some_and(|until| until.as_mut().poll(cx).is_ready());
    if ended {
        *wait = None;
    }
    ended
}

pub struct NubraFeed {
    api: Api,
    auth: AuthToken,
    socket: SocketAddress,
    /// What this connection streams. A new one starts with none.
    streams: BTreeMap<QuoteKey, Stream>,
    by_item: HashMap<Item, QuoteKey>,
    asked: Asked,
    /// The symbols that had a price on the last connection and are not asked for
    /// again yet on this one.
    had_price: BTreeSet<QuoteKey>,
    /// When their books stop waiting for one.
    price_wait: Option<Pin<Box<Sleep>>>,
    closes: Closes,
    /// When to ask for everything again (`refused`).
    ask_again: Option<Pin<Box<Sleep>>>,
}

impl NubraFeed {
    pub(in crate::brokers::nubra) fn new(api: Api, auth: AuthToken) -> Self {
        Self {
            socket: SocketAddress::new(api.clone(), auth.clone(), SOCKET, REFUSED),
            api,
            auth,
            streams: BTreeMap::new(),
            by_item: HashMap::new(),
            asked: Asked::new(),
            had_price: BTreeSet::new(),
            price_wait: None,
            closes: Closes::default(),
            ask_again: None,
        }
    }

    fn place(&mut self, sub: &FeedSubscription) {
        let key = QuoteKey::new(&sub.exchange, &sub.symbol);
        let Some(instrument) = identified(&key, &sub.token) else {
            tracing::warn!(symbol = %sub.symbol, exchange = %sub.exchange,
                "This symbol has no Nubra id in the symbol list, so it has no live price");
            return;
        };
        let stream = self
            .streams
            .entry(key.clone())
            .or_insert_with(|| Stream::new(instrument, sub.mode));
        stream.set_mode(sub.mode);
        if self.had_price.remove(&key) {
            stream.hold_book();
        }
        if stream.close_due() {
            self.closes.subscribed();
        }
        let items = stream.items();
        self.by_item
            .extend(items.into_iter().map(|item| (item, key.clone())));
    }

    fn let_go(&mut self, sub: &FeedSubscription) {
        let key = QuoteKey::new(&sub.exchange, &sub.symbol);
        let Some(stream) = self.streams.remove(&key) else {
            return;
        };
        for item in stream.items() {
            if self.by_item.get(&item) == Some(&key) {
                self.by_item.remove(&item);
            }
        }
    }

    /// The commands that bring what Nubra streams in line with what is held:
    /// the difference, letting go before asking.
    fn changes(&mut self) -> Vec<Message> {
        let mut wanted = Asked::new();
        for stream in self.streams.values() {
            for channel in stream.channels() {
                wanted.entry(*channel).or_default().extend(stream.items());
            }
        }
        let none = BTreeSet::new();
        let mut commands = Vec::new();
        for channel in Channel::ALL {
            let asked = self.asked.get(&channel).unwrap_or(&none);
            let wanted = wanted.get(&channel).unwrap_or(&none);
            commands.extend(command("unsubscribe", channel, &(asked - wanted)));
            commands.extend(command("subscribe", channel, &(wanted - asked)));
        }
        self.asked = wanted;
        commands
    }

    fn change_modes(&mut self, changes: &[(FeedSubscription, FeedSubscription)]) -> Vec<Message> {
        for (_, new) in changes {
            self.place(new);
        }
        self.changes()
    }

    /// Merge one frame's updates and publish each symbol they changed.
    fn heard(&mut self, updates: Vec<Update>) -> Vec<FeedEvent> {
        let mut changed: BTreeMap<QuoteKey, Changed> = BTreeMap::new();
        for Update { item, at, said } in updates {
            let Some(key) = self.by_item.get(&item) else {
                continue;
            };
            if let Some(stream) = self.streams.get_mut(key) {
                stream.apply(at, said, changed.entry(key.clone()).or_default());
                if stream.close_due() {
                    self.closes.heard();
                }
            }
        }
        changed
            .iter()
            .filter_map(|(key, changed)| Some(self.streams.get(key)?.events(changed)))
            .flatten()
            .collect()
    }

    /// A text frame: Nubra sends one only when it refused something.
    fn refused(&mut self, text: &str) {
        tracing::warn!("Nubra market data: {}", loggable(text, &self.auth));
        if self.ask_again.is_none() && text.to_lowercase().contains("refreshing") {
            self.ask_again = Some(Box::pin(tokio::time::sleep(ASK_AGAIN)));
        }
    }

    /// The end of a read of previous closes: the quotes they change.
    fn closes_read(&mut self, answer: Option<Answer>) -> Vec<FeedEvent> {
        let mut events = Vec::new();
        for (key, close) in answer.unwrap_or_default() {
            let Some(stream) = self.streams.get_mut(&key) else {
                continue;
            };
            events.extend(stream.close_read(close));
        }
        // What the read did not answer is still to be read.
        for stream in self.streams.values_mut() {
            stream.close_unanswered();
        }
        events
    }
}

#[async_trait]
impl BrokerFeed for NubraFeed {
    fn broker(&self) -> &'static str {
        "nubra"
    }

    async fn prepare(&mut self) -> std::result::Result<(), PrepareError> {
        self.socket.read().await
    }

    fn ws_request(&self) -> Result<WsRequest> {
        self.socket.handshake()
    }

    fn is_auth_failure(&self, http_status: Option<u16>) -> bool {
        login_refused(http_status)
    }

    fn on_ended(&mut self, ended: Ended<'_>) -> Reconnect {
        match ended {
            Ended::Closed {
                code: Some(code), ..
            } if LOGIN_NEEDED.contains(&code) => Reconnect::Stop {
                kind: StopKind::Auth,
                message: REFUSED.into(),
            },
            _ => Reconnect::Backoff,
        }
    }

    fn on_connected(&mut self) -> Vec<Message> {
        let last = std::mem::take(&mut self.streams).into_iter();
        let priced = last.filter(|(_, stream)| stream.had_price());
        self.had_price.extend(priced.map(|(key, _)| key));
        self.price_wait =
            (!self.had_price.is_empty()).then(|| Box::pin(tokio::time::sleep(PRICE_WAIT)));
        self.by_item.clear();
        self.asked.clear();
        self.closes = Closes::default();
        self.ask_again = None;
        Vec::new()
    }

    fn subscribe_frames(&mut self, subs: &[FeedSubscription]) -> Vec<Message> {
        for sub in subs {
            self.place(sub);
        }
        self.changes()
    }

    fn unsubscribe_frames(&mut self, subs: &[FeedSubscription]) -> Vec<Message> {
        for sub in subs {
            self.let_go(sub);
        }
        self.changes()
    }

    fn mode_change_frames(
        &mut self,
        _old: &FeedSubscription,
        new: &FeedSubscription,
    ) -> Vec<Message> {
        self.subscribe_frames(std::slice::from_ref(new))
    }

    fn mode_upgrade_frames(
        &mut self,
        changes: &[(FeedSubscription, FeedSubscription)],
    ) -> (Vec<Message>, Option<ReleaseAnswer>) {
        (self.change_modes(changes), None)
    }

    fn mode_downgrade_frames(
        &mut self,
        changes: &[(FeedSubscription, FeedSubscription)],
    ) -> (Vec<Message>, Option<ReleaseAnswer>) {
        (self.change_modes(changes), None)
    }

    fn parse(&mut self, msg: &Message) -> Vec<FeedEvent> {
        match msg {
            Message::Binary(raw) => match read_frame(raw) {
                Some(updates) => self.heard(updates),
                None => {
                    tracing::warn!("Nubra sent {} bytes that are no price update", raw.len());
                    Vec::new()
                }
            },
            Message::Text(text) => {
                self.refused(text);
                Vec::new()
            }
            _ => vec![FeedEvent::Heartbeat],
        }
    }

    fn poll_aside(&mut self, cx: &mut Context<'_>) -> Poll<Vec<FeedEvent>> {
        if over(&mut self.price_wait, cx) {
            self.had_price.clear();
            let streams = self.streams.values_mut();
            return Poll::Ready(streams.filter_map(Stream::release_book).collect());
        }
        if over(&mut self.ask_again, cx) {
            self.asked.clear();
            let commands = self.changes().into_iter().map(FeedEvent::Reply);
            return Poll::Ready(commands.collect());
        }
        let due = || -> Vec<Instrument> {
            let streams = self.streams.values_mut();
            streams.filter_map(Stream::read_close).collect()
        };
        self.closes
            .poll(cx, &self.api, &self.auth, due)
            .map(|answer| self.closes_read(answer))
    }

    fn heartbeat(&self) -> Option<(Duration, Message)> {
        Some((PING_INTERVAL, ping()))
    }

    fn heartbeat_reply_timeout(&self) -> Option<Duration> {
        Some(WEB_PING_TIMEOUT)
    }
}

#[cfg(test)]
mod tests;
