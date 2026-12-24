//! One streamed symbol: the channels its mode needs, the latest each has said,
//! and what an update publishes (web `nubra_adapter.py::_Stream`).

use super::super::market_data_v2::{Instrument, InstrumentId};
use super::market_frames::{Book, Item, Said};
use crate::brokers::common::streaming::{
    now_ms, FeedEvent, FeedMode, NormalizedDepth, NormalizedTick, QuoteField,
};
use std::time::Duration;
use tokio::time::Instant;

/// A symbol's first candle that comes later than this after its previous close
/// was asked for may be the beginning of a day. Of one already under way Nubra
/// sends the candle with the subscription.
const CURRENT_CANDLE: Duration = Duration::from_secs(60);

/// Ordered as the web sends their commands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Channel {
    Candle,
    Fast,
    Orderbook,
    Stats,
}

impl Channel {
    pub(super) const ALL: [Channel; 4] = [
        Channel::Candle,
        Channel::Fast,
        Channel::Orderbook,
        Channel::Stats,
    ];

    pub(super) fn name(self) -> &'static str {
        match self {
            Channel::Candle => "candle",
            Channel::Fast => "fast",
            Channel::Orderbook => "orderbook",
            Channel::Stats => "stats",
        }
    }

    /// The channels `mode` needs. An index has no trades and no book.
    fn needed(mode: FeedMode, id: &InstrumentId) -> &'static [Channel] {
        match (mode, id) {
            (FeedMode::Ltp, _) => &[Channel::Fast],
            (_, InstrumentId::Index(_)) => &[Channel::Candle, Channel::Fast],
            (FeedMode::Quote, _) => &[Channel::Candle, Channel::Fast, Channel::Stats],
            (FeedMode::Depth, _) => &Channel::ALL,
        }
    }
}

/// Whether `at` is no older than `last`, which it then replaces.
fn is_news(last: &mut i64, at: i64) -> bool {
    let news = at >= *last;
    if news {
        *last = at;
    }
    news
}

/// `said` over what was known; a value Nubra did not send changes nothing.
fn overlay<T>(known: &mut Option<T>, said: Option<T>) {
    if said.is_some() {
        *known = said;
    }
}

/// Put `value` in its field of `t`; one that is not known is taken off what was
/// shown before.
fn show<T>(
    t: &mut NormalizedTick,
    field: QuoteField,
    slot: fn(&mut NormalizedTick) -> &mut T,
    value: Option<T>,
) {
    match value {
        Some(value) => {
            *slot(t) = value;
            t.mark_carried(field);
        }
        None => t.mark_cleared(field),
    }
}

/// What `fast` has said of a symbol. Each channel's `at` is when it last
/// spoke, in nanoseconds, 0 before it has.
#[derive(Default)]
struct Trades {
    at: i64,
    ltp: Option<f64>,
}

#[derive(Default)]
struct Stats {
    at: i64,
    volume: Option<i64>,
    oi: Option<i64>,
    last_quantity: Option<i64>,
}

/// The day's prices; `at` is the start of the day.
#[derive(Default)]
struct Day {
    at: i64,
    open: Option<f64>,
    high: Option<f64>,
    low: Option<f64>,
}

/// A symbol's previous close, read once a day: one without a close is not
/// asked for again with every update.
#[derive(Default, PartialEq)]
enum PreviousClose {
    #[default]
    Due,
    Reading,
    Read(Option<f64>),
}

/// What one frame changed of a symbol.
#[derive(Default)]
pub(super) struct Changed {
    /// `fast` or `stats` spoke.
    trades: bool,
    day: bool,
    book: bool,
}

/// A subscribed symbol and the latest its channels have said.
pub(super) struct Stream {
    instrument: Instrument,
    mode: FeedMode,
    trades: Trades,
    stats: Stats,
    day: Day,
    book: Option<(i64, Book)>,
    previous_close: PreviousClose,
    /// When the previous close was last asked for.
    close_asked: Option<Instant>,
    /// Whether its book waits for a price (`hold_book`).
    book_held: bool,
}

impl Stream {
    pub(super) fn new(instrument: Instrument, mode: FeedMode) -> Self {
        Self {
            instrument,
            mode,
            trades: Trades::default(),
            stats: Stats::default(),
            day: Day::default(),
            book: None,
            previous_close: PreviousClose::Due,
            close_asked: None,
            book_held: false,
        }
    }

    /// Whether its last price is known, or was on the connection before and is
    /// still to come on this one.
    pub(super) fn had_price(&self) -> bool {
        self.trades.ltp.is_some() || self.book_held
    }

    /// Publish no book before the first price. Its Depth holders have had
    /// prices, and a frame that says `ltp` 0 between two of them reads as one.
    pub(super) fn hold_book(&mut self) {
        self.book_held = true;
    }

    /// The price did not come: the book as it is.
    pub(super) fn release_book(&mut self) -> Option<FeedEvent> {
        let held = std::mem::take(&mut self.book_held);
        let (_, book) = self.book.as_ref().filter(|_| held)?;
        Some(FeedEvent::Depth(self.depth(book)))
    }

    /// What Nubra calls the symbol: its ref id, or an index's possible names.
    pub(super) fn items(&self) -> Vec<Item> {
        match &self.instrument.id {
            InstrumentId::Listed(id) => vec![Item::Ref(*id)],
            InstrumentId::Index(names) => names.iter().cloned().map(Item::Name).collect(),
        }
    }

    pub(super) fn channels(&self) -> &'static [Channel] {
        Channel::needed(self.mode, &self.instrument.id)
    }

    /// Change the mode, forgetting what the channels it leaves have said:
    /// Nubra sends the current values when one is subscribed again.
    pub(super) fn set_mode(&mut self, mode: FeedMode) {
        self.mode = mode;
        let needed = self.channels();
        if !needed.contains(&Channel::Stats) {
            self.stats = Stats::default();
        }
        if !needed.contains(&Channel::Orderbook) {
            self.book = None;
        }
        if !needed.contains(&Channel::Candle) {
            self.day = Day::default();
            self.previous_close = PreviousClose::Due;
        }
    }

    /// Whether its previous close is to be read.
    pub(super) fn close_due(&self) -> bool {
        self.mode >= FeedMode::Quote && self.previous_close == PreviousClose::Due
    }

    /// The symbol, when its previous close is to be read; it is being read
    /// from now on.
    pub(super) fn read_close(&mut self) -> Option<Instrument> {
        self.close_due().then(|| {
            self.previous_close = PreviousClose::Reading;
            self.close_asked = Some(Instant::now());
            self.instrument.clone()
        })
    }

    /// The previous close came, or Nubra has none: the quote it changes. A day
    /// that began meanwhile, or a symbol let go of and taken again, waits for
    /// its own.
    pub(super) fn close_read(&mut self, close: Option<f64>) -> Option<FeedEvent> {
        if self.previous_close != PreviousClose::Reading {
            return None;
        }
        self.previous_close = PreviousClose::Read(close);
        (close.is_some() && self.trades.ltp.is_some())
            .then(|| FeedEvent::Tick(self.tick(FeedMode::Quote)))
    }

    /// A read ended without this symbol's previous close.
    pub(super) fn close_unanswered(&mut self) {
        if self.previous_close == PreviousClose::Reading {
            self.previous_close = PreviousClose::Due;
        }
    }

    /// Merge one channel's update into `changed`, unless it is older than what
    /// the channel said before or no longer asked for.
    pub(super) fn apply(&mut self, at: i64, said: Said, changed: &mut Changed) {
        let channel = match &said {
            Said::Fast { .. } => Channel::Fast,
            Said::Stats { .. } => Channel::Stats,
            Said::Orderbook(_) => Channel::Orderbook,
            Said::Candle { .. } => Channel::Candle,
        };
        if !self.channels().contains(&channel) {
            return;
        }
        match said {
            Said::Fast { ltp } => {
                if is_news(&mut self.trades.at, at) {
                    overlay(&mut self.trades.ltp, ltp);
                    changed.trades = true;
                    if self.book_held && self.trades.ltp.is_some() {
                        self.book_held = false;
                        changed.book = true;
                    }
                }
            }
            Said::Stats {
                volume,
                oi,
                last_quantity,
            } => {
                if is_news(&mut self.stats.at, at) {
                    overlay(&mut self.stats.volume, volume);
                    overlay(&mut self.stats.oi, oi);
                    overlay(&mut self.stats.last_quantity, last_quantity);
                    changed.trades = true;
                }
            }
            Said::Orderbook(book) => {
                if self.book.as_ref().is_none_or(|(last, _)| at >= *last) {
                    self.book = Some((at, book));
                    changed.book = true;
                }
            }
            Said::Candle { open, high, low } => {
                let last = self.day.at;
                if is_news(&mut self.day.at, at) {
                    if last != 0 && at > last {
                        self.start_day(at);
                    } else if last == 0 && self.close_is_older_than_the_day() {
                        self.previous_close = PreviousClose::Due;
                    }
                    overlay(&mut self.day.open, open);
                    overlay(&mut self.day.high, high);
                    overlay(&mut self.day.low, low);
                    changed.day = true;
                }
            }
        }
    }

    /// A candle of a later day: the prices and volume of the one before it are
    /// over, and there is a new previous close.
    fn start_day(&mut self, at: i64) {
        self.day = Day {
            at,
            ..Default::default()
        };
        self.stats.volume = None;
        self.previous_close = PreviousClose::Due;
    }

    /// Whether the close was asked for before the day whose first candle has
    /// just come may have begun. It can be the day before's then, and the web
    /// shows that one until the next connection.
    fn close_is_older_than_the_day(&self) -> bool {
        self.close_asked
            .is_some_and(|asked| asked.elapsed() > CURRENT_CANDLE)
    }

    /// What `changed` publishes: the price and quote as far as they are known,
    /// then the book. A book reaches Depth holders alone, and the day's prices
    /// alone do not reach them, as on the web.
    pub(super) fn events(&self, changed: &Changed) -> Vec<FeedEvent> {
        let mut events = Vec::new();
        let priced = self.trades.ltp.is_some();
        if (changed.trades || changed.day) && (priced || self.book.is_some()) {
            let mode = match self.mode {
                FeedMode::Depth if !changed.trades || self.book.is_none() => FeedMode::Quote,
                mode => mode,
            };
            events.push(FeedEvent::Tick(self.tick(mode)));
        }
        if let Some((_, book)) = &self.book {
            // A tick without a price is published to nobody, and what it
            // brought belongs in the Depth frame.
            if !self.book_held && (changed.book || (changed.trades && !priced)) {
                events.push(FeedEvent::Depth(self.depth(book)));
            }
        }
        events
    }

    /// When Nubra last spoke of the symbol, epoch milliseconds. A candle's time
    /// is the start of its day, so it says nothing of that.
    fn timestamp_ms(&self) -> i64 {
        let book_at = self.book.as_ref().map_or(0, |(at, _)| *at);
        let last = self.trades.at.max(self.stats.at).max(book_at);
        if last > 0 {
            last / 1_000_000
        } else {
            now_ms()
        }
    }

    fn tick(&self, mode: FeedMode) -> NormalizedTick {
        use QuoteField as F;
        let mut t = NormalizedTick {
            symbol: self.instrument.key.symbol.clone(),
            exchange: self.instrument.key.exchange.clone(),
            mode: mode.code(),
            ltp: self.trades.ltp.unwrap_or_default(),
            timestamp_ms: self.timestamp_ms(),
            ..Default::default()
        };
        if self.trades.ltp.is_none() {
            t.mark_absent(F::Ltp);
        }
        t.mark_absent(F::LastTradeTime);
        if mode == FeedMode::Ltp {
            return t;
        }
        t.mark_absent(F::AveragePrice);
        let close = match self.previous_close {
            PreviousClose::Read(close) => close,
            PreviousClose::Due | PreviousClose::Reading => None,
        };
        let book = self.book.as_ref().map(|(_, book)| book);
        show(&mut t, F::Open, |t| &mut t.open, self.day.open);
        show(&mut t, F::High, |t| &mut t.high, self.day.high);
        show(&mut t, F::Low, |t| &mut t.low, self.day.low);
        show(&mut t, F::Close, |t| &mut t.close, close);
        show(&mut t, F::Volume, |t| &mut t.volume, self.stats.volume);
        show(&mut t, F::OpenInterest, |t| &mut t.oi, self.stats.oi);
        show(
            &mut t,
            F::LastQuantity,
            |t| &mut t.last_quantity,
            self.stats.last_quantity,
        );
        show(
            &mut t,
            F::TotalBuyQuantity,
            |t| &mut t.total_buy_quantity,
            book.map(|b| b.total_buy),
        );
        show(
            &mut t,
            F::TotalSellQuantity,
            |t| &mut t.total_sell_quantity,
            book.map(|b| b.total_sell),
        );
        t.derive_change();
        t
    }

    fn depth(&self, book: &Book) -> NormalizedDepth {
        let mut d = NormalizedDepth {
            symbol: self.instrument.key.symbol.clone(),
            exchange: self.instrument.key.exchange.clone(),
            ltp: self.trades.ltp.unwrap_or_default(),
            buy: book.buy.clone(),
            sell: book.sell.clone(),
            total_buy_quantity: book.total_buy,
            total_sell_quantity: book.total_sell,
            own_totals: true,
            timestamp_ms: self.timestamp_ms(),
            ..Default::default()
        };
        if self.trades.ltp.is_none() {
            d.absent = d.absent.with(QuoteField::Ltp);
        }
        d
    }
}
