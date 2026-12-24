//! The web's price feed tests (`test/test_nubra_websocket_subscriptions.py`,
//! openalgo#2928), and the places where the desktop's one subscription per
//! symbol differs from them. What needs a server is in
//! `tests/it/brokers_direct_batch_b/nubra_feed.rs`.

use super::super::market_frames::{Book, Said};
use super::super::LOGGED_TEXT;
use super::*;
use crate::brokers::common::streaming::{
    AbsentFields, FeedMode, NormalizedDepth, NormalizedTick, QuoteField,
};
use crate::brokers::common::symbols::SymbolResolver;
use crate::brokers::nubra::tests::hexframe;
use crate::brokers::nubra::NubraBroker;
use crate::brokers::types::DepthLevel;

/// The start of a day, in nanoseconds.
const DAY: i64 = 1_797_984_000 * SECOND;
const SECOND: i64 = 1_000_000_000;
const RELIANCE: i64 = 71878;

fn sub(symbol: &str, exchange: &str, mode: FeedMode) -> FeedSubscription {
    let token = match symbol {
        "RELIANCE" => "71878",
        "TCS" => "71900",
        "NIFTY29DEC26FUT" => "1746685",
        "NIFTYMIDCAP100" => "NIFTYMIDCAP",
        name => name,
    };
    FeedSubscription {
        symbol: symbol.into(),
        exchange: exchange.into(),
        token: token.into(),
        brsymbol: symbol.into(),
        brexchange: "NSE".into(),
        mode,
        depth: 5,
    }
}

fn reliance(mode: FeedMode) -> FeedSubscription {
    sub("RELIANCE", "NSE", mode)
}

fn feed() -> NubraFeed {
    let broker = NubraBroker::with_base_url(SymbolResolver::new(), "http://127.0.0.1:1");
    NubraFeed::new(broker.api, AuthToken::new("token"))
}

fn holding(sub: FeedSubscription) -> NubraFeed {
    let mut feed = feed();
    feed.subscribe_frames(&[sub]);
    feed
}

fn texts(frames: Vec<Message>) -> Vec<String> {
    frames
        .into_iter()
        .map(|frame| match frame {
            Message::Text(text) => text,
            other => panic!("not text: {:?}", other),
        })
        .collect()
}

fn update(item: i64, at: i64, said: Said) -> Update {
    Update {
        item: Item::Ref(item),
        at,
        said,
    }
}

fn fast(at: i64, ltp: f64) -> Update {
    update(RELIANCE, at, Said::Fast { ltp: Some(ltp) })
}

fn stats(at: i64, volume: Option<i64>, oi: Option<i64>, last_quantity: Option<i64>) -> Update {
    let said = Said::Stats {
        volume,
        oi,
        last_quantity,
    };
    update(RELIANCE, at, said)
}

fn candle(day: i64, open: Option<f64>, high: Option<f64>, low: Option<f64>) -> Update {
    update(RELIANCE, day, Said::Candle { open, high, low })
}

const BID: DepthLevel = DepthLevel {
    price: 1227.0,
    quantity: 30,
    orders: 2,
};

/// A book of one bid and no ask.
fn book(at: i64) -> Update {
    let book = Book {
        buy: vec![BID],
        sell: Vec::new(),
        total_buy: 30,
        total_sell: 0,
    };
    update(RELIANCE, at, Said::Orderbook(book))
}

fn tick(events: &[FeedEvent]) -> &NormalizedTick {
    let [FeedEvent::Tick(tick)] = events else {
        panic!("one tick: {:?}", events)
    };
    tick
}

fn tick_and_book(events: &[FeedEvent]) -> (&NormalizedTick, &NormalizedDepth) {
    let [FeedEvent::Tick(tick), FeedEvent::Depth(depth)] = events else {
        panic!("a tick, then its book: {:?}", events)
    };
    (tick, depth)
}

/// What the feed says of its own accord within so many seconds.
async fn aside(f: &mut NubraFeed, within: u64) -> Option<Vec<FeedEvent>> {
    let aside = std::future::poll_fn(|cx| f.poll_aside(cx));
    tokio::time::timeout(Duration::from_secs(within), aside)
        .await
        .ok()
}

/// The symbols whose previous close is due, being read from now on.
fn closes_due(feed: &mut NubraFeed) -> Vec<String> {
    let due = feed.streams.values_mut().filter_map(Stream::read_close);
    due.map(|instrument| instrument.key.symbol).collect()
}

/// The previous close of RELIANCE, read.
fn read_close(feed: &mut NubraFeed, close: Option<f64>) -> Vec<FeedEvent> {
    assert_eq!(closes_due(feed), ["RELIANCE"]);
    feed.closes_read(Some(vec![(QuoteKey::new("NSE", "RELIANCE"), close)]))
}

// ---------------------------------------------------------------------------
// Commands
// ---------------------------------------------------------------------------

/// Depth asks for `candle` too, which the web does only when a Quote client
/// holds the symbol as well: the feed is told the richest mode alone.
#[test]
fn a_mode_asks_for_the_channels_it_needs() {
    let asks = |sub| texts(feed().subscribe_frames(&[sub]));
    assert_eq!(
        asks(reliance(FeedMode::Ltp)),
        [r#"subscribe fast {"refIds":[71878]}"#]
    );
    let quote = [
        r#"subscribe candle {"refIds":[71878],"bucket":"1d"}"#,
        r#"subscribe fast {"refIds":[71878]}"#,
        r#"subscribe stats {"refIds":[71878]}"#,
    ];
    assert_eq!(asks(reliance(FeedMode::Quote)), quote);
    assert_eq!(
        asks(reliance(FeedMode::Depth)),
        [
            quote[0],
            quote[1],
            r#"subscribe orderbook {"refIds":[71878]}"#,
            quote[2]
        ]
    );
    assert_eq!(
        asks(sub("NIFTY", "NSE_INDEX", FeedMode::Quote)),
        [
            r#"subscribe candle {"indexes":["NIFTY"],"bucket":"1d"}"#,
            r#"subscribe fast {"indexes":["NIFTY"]}"#
        ]
    );
    assert_eq!(
        asks(sub("NIFTYMIDCAP100", "NSE_INDEX", FeedMode::Ltp)),
        [r#"subscribe fast {"indexes":["NIFTYMIDCAP","NIFTYMIDCAP100"]}"#]
    );
}

/// Web `test_only_what_changed_is_sent`: one command for each channel, letting
/// go before asking, and nothing for what Nubra already streams.
#[test]
fn only_what_changed_is_sent() {
    let mut f = feed();
    let nifty = sub("NIFTY", "NSE_INDEX", FeedMode::Ltp);
    let index_future = sub("NIFTY29DEC26FUT", "NFO", FeedMode::Ltp);
    assert_eq!(
        texts(f.subscribe_frames(&[
            reliance(FeedMode::Quote),
            nifty.clone(),
            index_future.clone()
        ])),
        [
            r#"subscribe candle {"refIds":[71878],"bucket":"1d"}"#,
            r#"subscribe fast {"refIds":[71878,1746685],"indexes":["NIFTY"]}"#,
            r#"subscribe stats {"refIds":[71878]}"#,
        ]
    );
    assert!(f.subscribe_frames(std::slice::from_ref(&nifty)).is_empty());
    assert_eq!(
        texts(f.unsubscribe_frames(&[nifty, index_future])),
        [r#"unsubscribe fast {"refIds":[1746685],"indexes":["NIFTY"]}"#]
    );
    // A change of mode moves only the channels that differ.
    let (quote, ltp) = (reliance(FeedMode::Quote), reliance(FeedMode::Ltp));
    assert_eq!(
        texts(f.mode_change_frames(&quote, &ltp)),
        [
            r#"unsubscribe candle {"refIds":[71878],"bucket":"1d"}"#,
            r#"unsubscribe stats {"refIds":[71878]}"#,
        ]
    );
    let tcs = |mode| sub("TCS", "NSE", mode);
    f.subscribe_frames(&[tcs(FeedMode::Ltp)]);
    let changes = [
        (ltp, quote.clone()),
        (tcs(FeedMode::Ltp), tcs(FeedMode::Quote)),
    ];
    assert_eq!(
        texts(f.mode_upgrade_frames(&changes).0),
        [
            r#"subscribe candle {"refIds":[71878,71900],"bucket":"1d"}"#,
            r#"subscribe stats {"refIds":[71878,71900]}"#,
        ]
    );
    assert_eq!(
        texts(
            f.mode_downgrade_frames(&[(quote, reliance(FeedMode::Ltp))])
                .0
        ),
        [
            r#"unsubscribe candle {"refIds":[71878],"bucket":"1d"}"#,
            r#"unsubscribe stats {"refIds":[71878]}"#,
        ]
    );
}

/// A new connection streams nothing yet and knows nothing yet.
#[tokio::test]
async fn a_new_connection_asks_for_everything_and_starts_afresh() {
    let mut f = holding(reliance(FeedMode::Quote));
    f.heard(vec![
        fast(DAY + 2, 1227.3),
        stats(DAY, Some(100), None, None),
    ]);
    assert!(f.on_connected().is_empty());
    assert_eq!(f.subscribe_frames(&[reliance(FeedMode::Quote)]).len(), 3);
    // Older than the last connection's price, and the only one known.
    let events = f.heard(vec![fast(DAY + 1, 1226.0)]);
    let t = tick(&events);
    assert_eq!(t.ltp, 1226.0);
    assert!(!t.knows(QuoteField::Volume));
}

// ---------------------------------------------------------------------------
// Prices
// ---------------------------------------------------------------------------

#[test]
fn a_quote_merges_the_channels_with_the_previous_close() {
    use QuoteField as F;
    let mut f = holding(reliance(FeedMode::Quote));
    assert!(read_close(&mut f, Some(1235.0)).is_empty(), "no price yet");
    let events = f.heard(vec![
        fast(DAY + 5 * SECOND, 1227.3),
        stats(DAY + 4 * SECOND, Some(100), None, Some(5)),
        candle(DAY, Some(1235.0), Some(1235.8), Some(1223.4)),
    ]);
    let t = tick(&events);
    assert_eq!(
        (t.symbol.as_str(), t.exchange.as_str()),
        ("RELIANCE", "NSE")
    );
    assert_eq!((t.mode, t.timestamp_ms), (2, 1_797_984_005_000));
    assert_eq!((t.ltp, t.close), (1227.3, 1235.0));
    assert_eq!((t.open, t.high, t.low), (1235.0, 1235.8, 1223.4));
    assert_eq!((t.volume, t.last_quantity), (100, 5));
    assert_eq!((t.change, t.change_percent), (-7.7, -0.62));
    let shown = [
        F::Close,
        F::Open,
        F::High,
        F::Low,
        F::Volume,
        F::LastQuantity,
    ];
    assert!(shown.into_iter().all(|field| t.knows(field)));
    // What Nubra did not send, or sends wrong (its average price).
    let left_out = [
        F::OpenInterest,
        F::AveragePrice,
        F::LastTradeTime,
        F::TotalBuyQuantity,
        F::TotalSellQuantity,
    ];
    assert!(!left_out.into_iter().any(|field| t.knows(field)));
}

/// The price of an LTP subscription is all a frame says.
#[test]
fn an_ltp_subscription_publishes_the_price_alone() {
    let mut f = holding(reliance(FeedMode::Ltp));
    assert!(closes_due(&mut f).is_empty(), "no close is read for it");
    let events = f.heard(vec![fast(DAY + SECOND, 1227.3)]);
    let t = tick(&events);
    assert_eq!((t.mode, t.ltp), (1, 1227.3));
    assert_eq!(t.known(), AbsentFields::of_mode(1));
}

/// The book goes out as Nubra sent it, its empty side included; the web pads it
/// to five levels.
#[test]
fn depth_has_the_book_and_the_last_price() {
    let mut f = holding(reliance(FeedMode::Depth));
    let events = f.heard(vec![fast(DAY, 1227.3), book(DAY)]);
    let (t, d) = tick_and_book(&events);
    assert_eq!((t.mode, t.ltp), (3, 1227.3));
    assert_eq!((d.ltp, d.timestamp_ms), (1227.3, DAY / 1_000_000));
    assert_eq!((d.buy.as_slice(), d.sell.len()), (&[BID][..], 0));
    assert_eq!((d.total_buy_quantity, d.total_sell_quantity), (30, 0));
    assert!(d.absent.is_empty());

    // Another price goes out with the book known, its totals included.
    let events = f.heard(vec![fast(DAY + 1, 1227.4)]);
    let t = tick(&events);
    assert_eq!(
        (t.mode, t.total_buy_quantity, t.total_sell_quantity),
        (3, 30, 0)
    );
    assert!(t.knows(QuoteField::TotalSellQuantity));
    // The day's prices alone are for the Quote holders.
    let events = f.heard(vec![candle(DAY, Some(1235.0), None, None)]);
    assert_eq!(tick(&events).mode, 2);
    // A book alone is for the Depth holders.
    let events = f.heard(vec![book(DAY + 2)]);
    assert!(matches!(events[..], [FeedEvent::Depth(_)]), "{:?}", events);
}

/// The web publishes a book before the first price, without `ltp`; what the
/// tick before it knows goes into the same frame.
#[test]
fn a_book_before_the_first_price_reaches_depth_without_one() {
    let mut f = holding(reliance(FeedMode::Depth));
    let events = f.heard(vec![stats(DAY, None, Some(5), None), book(DAY)]);
    let (t, d) = tick_and_book(&events);
    assert!(!t.knows(QuoteField::Ltp) && t.knows(QuoteField::OpenInterest));
    assert!(d.absent.contains(QuoteField::Ltp));
    // Its volume alone is a new Depth frame too.
    let events = f.heard(vec![stats(DAY + 1, Some(9), None, None)]);
    let (t, d) = tick_and_book(&events);
    assert_eq!((t.volume, d.buy.len()), (9, 1));
}

/// A price, then a new connection that has asked for everything again.
fn reconnected(mode: FeedMode) -> NubraFeed {
    let mut f = holding(reliance(mode));
    f.heard(vec![fast(DAY, 1301.25), book(DAY)]);
    f.on_connected();
    f.subscribe_frames(&[reliance(mode)]);
    f
}

/// The Depth holders of a symbol have had its price: a book that comes first on
/// the next connection waits for it instead of saying `ltp` 0 in between. The
/// web says the last connection's price.
#[tokio::test(start_paused = true)]
async fn a_book_after_a_reconnect_waits_for_the_price() {
    let mut f = reconnected(FeedMode::Depth);
    assert!(f.heard(vec![book(DAY + 1)]).is_empty());
    // What else comes is kept, and is no reason to publish the book either.
    let events = f.heard(vec![stats(DAY + 1, Some(9), None, None)]);
    assert!(!tick(&events).knows(QuoteField::Ltp));
    // A second drop before the price changes nothing.
    f.on_connected();
    f.subscribe_frames(&[reliance(FeedMode::Depth)]);
    assert!(f.heard(vec![book(DAY + 2)]).is_empty());

    let events = f.heard(vec![fast(DAY + 3, 1302.0)]);
    let (t, d) = tick_and_book(&events);
    assert_eq!(
        (t.ltp, d.ltp, d.buy.as_slice()),
        (1302.0, 1302.0, &[BID][..])
    );
    let events = f.heard(vec![book(DAY + 4)]);
    assert!(matches!(events[..], [FeedEvent::Depth(_)]), "{:?}", events);
}

/// No price came: the book is not kept back for good.
#[tokio::test(start_paused = true)]
async fn a_book_waits_five_seconds_for_the_price() {
    let mut f = reconnected(FeedMode::Depth);
    f.heard(vec![book(DAY + 1)]);
    let closes = std::mem::take(&mut f.closes);
    assert_eq!(aside(&mut f, 4).await, None);
    let events = aside(&mut f, 2).await.unwrap();
    let [FeedEvent::Depth(d)] = &events[..] else {
        panic!("the book: {:?}", events)
    };
    assert!(d.absent.contains(QuoteField::Ltp));
    assert_eq!(d.buy, [BID]);
    let events = f.heard(vec![book(DAY + 2)]);
    assert!(matches!(events[..], [FeedEvent::Depth(_)]), "{:?}", events);
    drop(closes);

    // A symbol taken later is new to its holders.
    f.unsubscribe_frames(&[reliance(FeedMode::Depth)]);
    f.subscribe_frames(&[reliance(FeedMode::Depth)]);
    let events = f.heard(vec![book(DAY + 3)]);
    assert!(matches!(events[..], [FeedEvent::Depth(_)]), "{:?}", events);
}

#[test]
fn nothing_is_published_as_a_price_before_there_is_one() {
    let mut f = holding(reliance(FeedMode::Quote));
    assert!(f.heard(vec![stats(DAY, None, Some(5), None)]).is_empty());
    let events = f.heard(vec![fast(DAY, 1227.3)]);
    assert_eq!(tick(&events).oi, 5, "and what was heard before it is kept");
}

#[test]
fn an_index_streams_under_either_of_its_names() {
    let mut f = holding(sub("NIFTYMIDCAP100", "NSE_INDEX", FeedMode::Ltp));
    for name in ["NIFTYMIDCAP", "NIFTYMIDCAP100"] {
        let events = f.heard(vec![Update {
            item: Item::Name(name.into()),
            at: DAY,
            said: Said::Fast {
                ltp: Some(61653.45),
            },
        }]);
        let t = tick(&events);
        assert_eq!(
            (t.symbol.as_str(), t.exchange.as_str(), t.ltp),
            ("NIFTYMIDCAP100", "NSE_INDEX", 61653.45)
        );
    }
}

/// Each channel has its own time: a price older than the last is dropped, one
/// of the same time is not, and a late volume still counts.
#[test]
fn an_update_older_than_the_last_one_is_ignored() {
    let mut f = holding(reliance(FeedMode::Depth));
    f.heard(vec![fast(DAY + 2, 1228.0), book(DAY + 2)]);
    assert!(f
        .heard(vec![fast(DAY + 1, 1227.0), book(DAY + 1)])
        .is_empty());
    let events = f.heard(vec![fast(DAY + 2, 1228.5)]);
    assert_eq!(tick(&events).ltp, 1228.5);
    let events = f.heard(vec![stats(DAY + 1, Some(7), None, None)]);
    assert_eq!((tick(&events).volume, tick(&events).ltp), (7, 1228.5));
}

/// What no holder asks for any more, still on its way when it was let go of,
/// is not published, and the values of a channel left are forgotten.
#[test]
fn a_channel_let_go_of_is_forgotten() {
    let mut f = holding(reliance(FeedMode::Quote));
    f.heard(vec![
        fast(DAY, 1227.3),
        stats(DAY, Some(100), None, None),
        candle(DAY, Some(1235.0), None, None),
    ]);
    let (quote, ltp) = (reliance(FeedMode::Quote), reliance(FeedMode::Ltp));
    f.mode_change_frames(&quote, &ltp);
    assert!(f
        .heard(vec![stats(DAY + 1, Some(101), None, None)])
        .is_empty());
    f.mode_change_frames(&ltp, &quote);
    assert_eq!(closes_due(&mut f), ["RELIANCE"], "a day may have passed");
    let events = f.heard(vec![fast(DAY + 2, 1227.4)]);
    let t = tick(&events);
    assert!(!t.knows(QuoteField::Volume) && !t.knows(QuoteField::Open));

    f.unsubscribe_frames(&[quote]);
    assert!(f.heard(vec![fast(DAY + 3, 1227.5)]).is_empty());
}

#[test]
fn a_new_day_clears_the_old_one_and_reads_the_close_again_once() {
    use QuoteField as F;
    let mut f = holding(reliance(FeedMode::Quote));
    read_close(&mut f, Some(1235.0));
    f.heard(vec![
        fast(DAY, 1227.3),
        stats(DAY, Some(100), Some(5), None),
        candle(DAY, None, Some(1235.8), None),
    ]);
    assert!(closes_due(&mut f).is_empty());

    let tomorrow = DAY + 86_400 * SECOND;
    let events = f.heard(vec![candle(tomorrow, Some(1230.0), None, None)]);
    let t = tick(&events);
    assert_eq!((t.open, t.oi), (1230.0, 5));
    assert!(![F::High, F::Close, F::Volume]
        .into_iter()
        .any(|field| t.knows(field)));
    // The close asked for now is the new day's, and asked for once.
    let events = read_close(&mut f, Some(1227.3));
    assert_eq!(tick(&events).close, 1227.3);
    f.heard(vec![candle(tomorrow, Some(1230.0), None, None)]);
    assert!(closes_due(&mut f).is_empty());
}

/// A symbol subscribed before the session has no candle yet, and the close read
/// then can be the day before's. The day's first candle asks for it once more;
/// one that comes with the subscription does not.
#[tokio::test(start_paused = true)]
async fn a_close_read_before_the_day_began_is_read_again() {
    let mut early = holding(reliance(FeedMode::Quote));
    read_close(&mut early, Some(1220.0));
    tokio::time::sleep(Duration::from_secs(3600)).await;
    early.heard(vec![fast(DAY, 1227.3)]);
    assert!(closes_due(&mut early).is_empty(), "no day began yet");
    early.heard(vec![candle(DAY, Some(1230.0), None, None)]);
    let events = read_close(&mut early, Some(1235.0));
    assert_eq!(tick(&events).close, 1235.0);
    tokio::time::sleep(Duration::from_secs(3600)).await;
    early.heard(vec![candle(DAY, Some(1230.0), None, None)]);
    assert!(closes_due(&mut early).is_empty(), "once");

    let mut later = holding(reliance(FeedMode::Quote));
    read_close(&mut later, Some(1235.0));
    tokio::time::sleep(Duration::from_secs(1)).await;
    later.heard(vec![candle(DAY, Some(1230.0), None, None)]);
    assert!(closes_due(&mut later).is_empty(), "the day was under way");
}

#[test]
fn a_symbol_without_a_previous_close_is_asked_for_once() {
    let mut f = holding(reliance(FeedMode::Quote));
    f.heard(vec![fast(DAY, 1227.3)]);
    assert!(read_close(&mut f, None).is_empty(), "nothing to publish");
    f.subscribe_frames(&[sub("TCS", "NSE", FeedMode::Quote)]);
    assert_eq!(closes_due(&mut f), ["TCS"]);
}

/// A read that failed leaves its closes to be read. So does a day that began
/// while the read ran: what it answers is the day before's.
#[test]
fn a_close_not_read_is_still_due() {
    let mut f = holding(reliance(FeedMode::Quote));
    assert_eq!(closes_due(&mut f), ["RELIANCE"]);
    assert!(closes_due(&mut f).is_empty(), "one read at a time");
    assert!(f.closes_read(None).is_empty());
    assert_eq!(closes_due(&mut f), ["RELIANCE"]);

    f.heard(vec![fast(DAY, 1227.3), candle(DAY, None, None, None)]);
    f.heard(vec![candle(DAY + 86_400 * SECOND, None, None, None)]);
    let late = vec![(QuoteKey::new("NSE", "RELIANCE"), Some(1235.0))];
    assert!(f.closes_read(Some(late)).is_empty());
    assert_eq!(closes_due(&mut f), ["RELIANCE"]);
}

// ---------------------------------------------------------------------------
// Frames
// ---------------------------------------------------------------------------

#[test]
fn a_frame_is_read_in_rupees_without_the_values_nubra_left_out() {
    let nifty = |at, said| Update {
        item: Item::Name("NIFTY".into()),
        at,
        said,
    };
    let opened = Said::Candle {
        open: Some(1.0),
        high: None,
        low: None,
    };
    assert_eq!(
        read_frame(&hexframe("market_rupees")).unwrap(),
        [
            fast(7, 1227.3),
            nifty(8, Said::Fast { ltp: Some(25377.4) }),
            stats(9, Some(100), None, None),
            nifty(DAY, opened),
        ]
    );
}

#[test]
fn a_frame_matches_the_bytes_of_nubras_documented_layout() {
    // MdsWsApiBatch.orderbook (5) > instruments (1) > ref_id 1, timestamp 2,
    // bids 3 {price 1, quantity 2, orders 3}, total_sell_quantity 6.
    let raw = hex::decode("2a110a0f080510061a0708e807100218033009").unwrap();
    let book = Book {
        buy: vec![DepthLevel {
            price: 10.0,
            quantity: 2,
            orders: 3,
        }],
        sell: Vec::new(),
        total_buy: 0,
        total_sell: 9,
    };
    assert_eq!(
        read_frame(&raw).unwrap(),
        [update(5, 6, Said::Orderbook(book))]
    );
}

/// Every field of the layout, written by the web's own message class.
#[test]
fn every_field_of_a_frame_reaches_its_place() {
    let mut f = feed();
    let mut held = reliance(FeedMode::Depth);
    held.token = "72329".into();
    f.subscribe_frames(&[held]);
    let events = f.parse(&Message::Binary(hexframe("market_every_field")));
    let (t, d) = tick_and_book(&events);
    assert_eq!((t.ltp, t.timestamp_ms), (1227.3, 1_797_984_006_000));
    assert_eq!((t.open, t.high, t.low), (1235.0, 1235.8, 1223.4));
    assert_eq!((t.volume, t.oi, t.last_quantity), (1_234_567, 987_654, 5));
    let level = |price, quantity, orders| DepthLevel {
        price,
        quantity,
        orders,
    };
    assert_eq!((d.buy.len(), d.sell.len()), (5, 5));
    assert_eq!(d.buy[0], level(1227.0, 100, 1));
    assert_eq!(d.buy[4], level(1226.8, 104, 5));
    assert_eq!(d.sell[0], level(1227.35, 200, 1));
    assert_eq!((d.total_buy_quantity, d.total_sell_quantity), (510, 1010));
}

#[test]
fn a_frame_that_cannot_be_read_is_skipped() {
    let mut f = holding(reliance(FeedMode::Quote));
    assert!(f.parse(&Message::Binary(vec![0x1a, 0x05, 0x01])).is_empty());
    assert_eq!(f.parse(&Message::Pong(Vec::new())), [FeedEvent::Heartbeat]);
}

// ---------------------------------------------------------------------------
// The connection
// ---------------------------------------------------------------------------

/// Nubra answers a command only to refuse it. When it was reloading its
/// instruments, everything is asked for again after a minute, once.
#[tokio::test(start_paused = true)]
async fn symbols_are_asked_for_again_when_nubra_was_reloading_them() {
    let mut f = holding(reliance(FeedMode::Ltp));
    assert!(f.parse(&Message::Text("invalid request".into())).is_empty());
    assert_eq!(aside(&mut f, 3600).await, None);
    for _ in 0..2 {
        let refusal = "Instruments Refreshing, try again";
        assert!(f.parse(&Message::Text(refusal.into())).is_empty());
    }
    assert_eq!(aside(&mut f, 59).await, None);
    let again = Message::Text(r#"subscribe fast {"refIds":[71878]}"#.into());
    assert_eq!(aside(&mut f, 2).await, Some(vec![FeedEvent::Reply(again)]));
    assert_eq!(aside(&mut f, 3600).await, None, "asked for again once");
}

#[test]
fn a_refused_session_waits_for_the_next_login() {
    let mut f = feed();
    let closed = |code| Ended::Closed { code, reason: "" };
    for code in [4001, 4002, 4004, 4006] {
        assert!(
            matches!(
                f.on_ended(closed(Some(code))),
                Reconnect::Stop { kind: StopKind::Auth, message } if message.contains("Log in to Nubra again")
            ),
            "{code}"
        );
    }
    for code in [None, Some(1006), Some(4003)] {
        assert_eq!(f.on_ended(closed(code)), Reconnect::Backoff);
    }
    for status in [401, 403, 440] {
        assert!(f.is_auth_failure(Some(status)), "{status}");
    }
    assert!(!f.is_auth_failure(Some(503)));
    assert!(f.ws_request().is_err(), "no address before one is read");
}

/// Web `run_forever(ping_interval=20, ping_timeout=10)`.
#[test]
fn a_ping_goes_out_every_20_seconds() {
    let f = feed();
    let ping = Message::Ping(Vec::new());
    assert_eq!(f.heartbeat(), Some((Duration::from_secs(20), ping)));
    assert_eq!(f.heartbeat_reply_timeout(), Some(Duration::from_secs(10)));
}

/// A text frame is logged shortened, on one line and without the token.
#[test]
fn a_text_frame_is_loggable() {
    let auth = AuthToken::new("s3cret");
    assert_eq!(
        loggable("bad token s3cret\nretry", &auth),
        r#""bad token <redacted>\nretry""#
    );
    assert_eq!(loggable(&"x".repeat(9000), &auth).len(), LOGGED_TEXT + 2);

    // An address holds it encoded.
    let auth = AuthToken::new("s3/cr+et=");
    let echoed = "no such feed: /ws?token=s3%2Fcr%2Bet%3D (s3/cr+et=)";
    assert_eq!(
        loggable(echoed, &auth),
        r#""no such feed: /ws?token=<redacted> (<redacted>)""#
    );
}
