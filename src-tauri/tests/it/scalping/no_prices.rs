//! A stop that nothing can make sell is not said to protect a position: while
//! no prices come for its contract, while OpenAlgo is signed in to another
//! account or to none, and while the position book cannot be read. The review
//! of 28 December, sixth round.

use super::true_words::{protects_the_other, two_alike};
use super::*;
use openalgo_desktop_lib::services::live_owner::LiveOwner;

const NO_PRICES: &str = "No prices reach OpenAlgo for this contract, so the stop sends nothing";
const PROTECTS: &str = "The stop still protects";
const CLOSE_SENDS_130: &str = "A Close still sends the other 130.";

impl M {
    /// The feed streams like this from now on.
    pub(super) async fn feed_is(&self, now: Streaming) {
        *self.prices.streams.lock() = now;
        self.mon.sync().await;
    }

    /// What the row of the stop says of its exit.
    pub(super) fn on_the_row(&self) -> String {
        let leg = self.mon.exit_leg("live", OPT, "NFO", "MIS");
        let said = self.mon.unfinished(&leg.key());
        said.map(|u| u.message).unwrap_or_default()
    }
}

/// 260 held with a stop, no prices, and the answer to a Sell of 130 is lost.
/// The message, the row, the Health page and the reminders after 5 and 15
/// minutes say that the stop sends nothing until prices come, and what a Close
/// still does.
#[tokio::test]
async fn a_stop_without_prices_is_not_said_to_protect_the_rest() {
    let ended = || Streaming::Ended("Sign in again".into());
    for (dark, feed) in [
        (true, Streaming::Down),
        (false, Streaming::Down),
        (false, ended()),
    ] {
        let case = format!("dark {dark}, {feed:?}");
        let m = M::with_a_stop_on(260).await;
        m.feed_is(feed).await;
        m.presses("SELL", 130, None).await;
        m.passes(dark, 15, &[]).await;
        let told = m.alerts.lock().clone();
        let words = [OPT, "SELL of 130", NO_PRICES, CLOSE_SENDS_130];
        assert_eq!(m.heard(0, &words), 1, "{case}: {told:?}");
        let row = m.on_the_row();
        assert!(row.contains(NO_PRICES), "{case}: {row}");
        m.passes(dark, 60, &[]).await;
        let listed = m.listed_there();
        assert!(listed.contains(NO_PRICES), "{case}: {listed}");
        m.passes(dark, 840, &[]).await;
        for minutes in ["sent 5 minutes ago", "sent 15 minutes ago"] {
            let told = m.alerts.lock().clone();
            let said = m.heard(0, &[OPT, minutes, NO_PRICES, CLOSE_SENDS_130]);
            assert_eq!(said, 1, "{case}, {minutes}: {told:?}");
        }
        assert_eq!(m.heard(0, &[PROTECTS]), 0, "{case}: {:?}", m.alerts.lock());
        let both = [m.on_the_row(), m.listed_there()].join(" ");
        assert!(!both.contains(PROTECTS), "{case}: {both}");
    }
}

/// The same beside a Buy: "The stop still protects the position" was not so.
#[tokio::test]
async fn a_stop_without_prices_is_not_said_to_protect_beside_a_buy() {
    let m = M::with_a_stop_on(130).await;
    m.feed_is(Streaming::Down).await;
    m.presses("BUY", 130, None).await;
    m.passes_with(5, &two_alike("BUY", 130)).await;
    let words = [NO_PRICES, "A Close still closes all that is open."];
    m.is_told_and_listed(&words, "no prices");
    assert_eq!(m.heard(0, &[PROTECTS]), 0, "{:?}", m.alerts.lock());
}

/// The prices stop after the trader was told that the stop protects the rest,
/// and come back later: each time they are told, after ten seconds, once.
#[tokio::test]
async fn what_was_said_of_a_stop_follows_its_prices() {
    let m = M::with_a_stop_on(260).await;
    m.presses("SELL", 130, None).await;
    m.dark_for(15).await;
    let the_other = protects_the_other(130);
    assert_eq!(m.heard(0, &[&the_other]), 1, "{:?}", m.alerts.lock());
    m.feed_is(Streaming::Down).await;
    m.dark_for(5).await;
    m.feed_is(Streaming::Live).await;
    m.dark_for(5).await;
    let told = m.alerts.lock().len();
    m.feed_is(Streaming::Down).await;
    m.dark_for(30).await;
    let said = m.heard(told, &[OPT, NO_PRICES, CLOSE_SENDS_130]);
    assert_eq!(said, 1, "{:?}", m.alerts.lock());
    let told = m.alerts.lock().len();
    m.feed_is(Streaming::Live).await;
    m.dark_for(30).await;
    assert_eq!(
        m.heard(told, &[OPT, &the_other]),
        1,
        "{:?}",
        m.alerts.lock()
    );
    assert_eq!(m.heard(told, &[NO_PRICES]), 0, "{:?}", m.alerts.lock());
}

/// A price that has just come says more than the last look at the feed: the
/// stop is reached and sells what the message says.
#[tokio::test]
async fn a_stop_that_is_reached_has_its_prices() {
    let m = M::with_a_stop_on(260).await;
    m.feed_is(Streaming::Down).await;
    m.presses("SELL", 130, None).await;
    m.clock.advance(chrono::Duration::seconds(5));
    m.price_after(0, 94.0).await;
    let words = [OPT, "stop was reached", &protects_the_other(130)];
    assert_eq!(m.heard(0, &words), 1, "{:?}", m.alerts.lock());
    assert_eq!(m.sent(), [-130]);
}

/// Signed in to another broker, or to none: neither the stop nor a Close sends
/// anything for a position of the first one.
#[tokio::test]
async fn a_stop_of_another_session_is_not_said_to_protect() {
    for signed_out in [true, false] {
        let m = monitor();
        *m.gw.net.lock() = 260;
        let stop = SlUpsert {
            owner: Some(LiveOwner::new("fake", "")),
            ..leg("live")
        };
        m.store.upsert_sl(&stop).unwrap();
        m.mon.sync().await;
        m.presses("SELL", 130, None).await;
        m.passes_with(15, &[]).await;
        let the_other = protects_the_other(130);
        assert_eq!(m.heard(0, &[&the_other]), 1, "{:?}", m.alerts.lock());
        let said = if signed_out {
            *m.gw.signed_out.lock() = Some("No broker session");
            "OpenAlgo is not signed in to your broker"
        } else {
            *m.gw.other_broker.lock() = Some("other");
            "OpenAlgo is signed in to"
        };
        m.passes_with(30, &[]).await;
        let words = [OPT, said, "nothing is sent for this position"];
        assert_eq!(m.heard(0, &words), 1, "{said}: {:?}", m.alerts.lock());
        let both = [m.on_the_row(), m.listed_there()].join(" ");
        assert!(both.contains(said), "{both}");
        for w in [PROTECTS, "A Close still"] {
            assert!(!both.contains(w), "{w}: {both}");
        }
        m.price_after(0, 94.0).await;
        assert!(m.sent().is_empty(), "{said}");
    }
}

/// Every exit reads the position book first. While that cannot be read, the
/// stop sends nothing, whatever the orders leave of the position.
#[tokio::test]
async fn a_stop_is_not_said_to_protect_while_the_position_book_cannot_be_read() {
    let m = M::with_a_stop_on(260).await;
    m.presses("SELL", 130, None).await;
    m.dark_for(15).await;
    let the_other = protects_the_other(130);
    assert_eq!(m.heard(0, &[&the_other]), 1, "{:?}", m.alerts.lock());
    let told = m.alerts.lock().len();
    *m.gw.unread.lock() = Some("Too many requests");
    m.dark_for(35).await;
    let words = [
        OPT,
        "position book could not be read",
        "the stop sends nothing",
    ];
    assert_eq!(m.heard(told, &words), 1, "{:?}", m.alerts.lock());
    assert!(m.on_the_row().contains(words[1]), "{}", m.on_the_row());
    m.price_after(0, 94.0).await;
    assert!(m.sent().is_empty(), "nothing is sent");
    let told = m.alerts.lock().len();
    *m.gw.unread.lock() = None;
    m.dark_for(20).await;
    assert_eq!(
        m.heard(told, &[OPT, &the_other]),
        1,
        "{:?}",
        m.alerts.lock()
    );
    m.price_after(20, 94.0).await;
    assert_eq!(m.sent(), [-130], "it can again");
}
