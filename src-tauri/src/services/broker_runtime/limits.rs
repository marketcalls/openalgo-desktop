//! How many instruments each broker's market data feed carries per
//! connection and how many connections it opens for them (audit C07), in
//! one place. The web pools every broker the same way, with no broker
//! opting out (`websocket_proxy/connection_manager.ConnectionPool`: 1,000 a
//! connection, up to 3, `base_adapter.py:24-32`, `broker_factory.py:184`);
//! the desktop keeps that wherever the broker allows it, and lowers it
//! where the broker's own documented limit, or another socket the session
//! opens on the same key, would make a further connection evict one,
//! refuse its subscriptions, or never connect. The web pools those
//! brokers past their limits: recorded deviations, each with its source
//! (web a1b9e3250).

use crate::brokers::dhan::depth200;
use crate::feed::bridge::Silence;
use crate::websocket::PoolLimits;
use std::time::Duration;

/// The Symphony XTS members.
const XTS: [&str; 7] = [
    "fivepaisaxts",
    "jainamxts",
    "compositedge",
    "rmoney",
    "ibulls",
    "wisdom",
    "iifl",
];

/// The market data pool for `broker`.
pub fn pool_limits(broker: &str) -> PoolLimits {
    match broker {
        // One feed per token and client code: a second socket evicts the
        // first, and both then flap (web services/order_update_service.py:
        // 89-97, broker/fivepaisa/streaming/fivepaisa_order_adapter.py:7-18).
        "fivepaisa" => PoolLimits::single(1000),
        // PiConnect allows one WebSocket session per user and token: another
        // one evicts it (web broker/flattrade/streaming/flattrade_adapter.py:
        // 46-55, issue #1965); order updates ride that socket here.
        "flattrade" => PoolLimits::single(1000),
        // Market Data Feed V3: two connections per user on the Standard plan
        // (web broker/upstox/streaming/upstox_adapter.py:36-47: "the generic
        // default of 3 is ONE TOO MANY for a Standard account").
        "upstox" => PoolLimits {
            per_connection: 1000,
            connections: 2,
        },
        // "Up to 300 instruments per connection and up to three simultaneous
        // connections per API key" (web hdfcsky_mapping.py:42-46), refused
        // past 300 (hdfcsky_adapter.py:239-254); the REST quote snapshots
        // open a feed socket of their own for a moment (`hdfcsky::data`,
        // web api/data.py:440-490), so the feed keeps one free. The web's
        // pool never opens a second connection (it waits for 1,000), so it
        // tops out at 300.
        "hdfcsky" => PoolLimits {
            per_connection: 300,
            connections: 2,
        },
        // "Up to 1500 instruments on a single connection and up to three
        // simultaneous connections per API key" (web
        // hdfcsecurities_mapping.py:42-46); one is kept for the REST quote
        // snapshots' sockets, as for HDFC Sky. The web pool's 1,000 a
        // connection stays.
        "hdfcsecurities" => PoolLimits {
            per_connection: 1000,
            connections: 2,
        },
        // "Per Sahi docs": 1,000 instruments a connection and five
        // connections a token (web broker/sahi/streaming/sahi_mapping.py:
        // 67-69); the web's adapter refuses the 1,001st with
        // MAX_SYMBOLS_REACHED "Sahi allows 1000 instruments per connection"
        // (sahi_adapter.py:221-225), which its pool, moving on at 1,000,
        // never reaches. The feed's own bound is the same number
        // (`sahi::streaming::MAX_INSTRUMENTS`), so no instrument past it is
        // acknowledged and then dropped; the three connections stay within
        // the five.
        "sahi" => PoolLimits {
            per_connection: crate::brokers::sahi::streaming::MAX_INSTRUMENTS,
            connections: 3,
        },
        // XTS subscribes over REST with the market-data session's token
        // (web broker/fivepaisaxts/streaming/fivepaisaxts_websocket.py:27-29),
        // so the subscriptions belong to the session, not a socket: every
        // socket of the session streams all of them, a second one adds no
        // room and doubles every tick. One socket carries the web pool's
        // 3,000.
        id if XTS.contains(&id) => PoolLimits::single(3000),
        // Fyers counts symbols per user, all connections together: 100 on
        // Standard, 5,000 on Prime (openalgo#2735). One connection carries
        // the largest plan's total, as the web sizes its Fyers pool; the
        // trader's plan refuses first, in its own words
        // (`fyers::streaming::plan_limits`, `Broker::feed_room`).
        "fyers" => PoolLimits::single(crate::brokers::fyers::streaming::plan_limits::POOL_SIZE),
        // Up to 5,000 instruments a connection, and five connections a
        // login, the oldest dropped for each one past them (web broker/dhan/
        // streaming/dhan_mapping.py:98-104, openalgo#2899): one connection
        // carries the web pool's 3,000, so the three of 200-level books and
        // the 20-level one never cost the market feed its own.
        "dhan" => PoolLimits::single(3000),
        _ => PoolLimits::WEB_DEFAULT,
    }
}

/// A deeper-book socket's room: Dhan's 20 levels stream for at most 50
/// instruments, refused past it with "Maximum 50 subscriptions allowed for
/// 20-depth" (web broker/dhan/streaming/dhan_mapping.py:99-100,
/// dhan_adapter.py:389-396), and its 200 levels for one instrument on each
/// of three connections (openalgo#2899).
pub(crate) fn depth_limits(broker: &str, levels: u8) -> PoolLimits {
    match (broker, levels) {
        ("dhan", 200) => PoolLimits {
            per_connection: 1,
            connections: depth200::MAX_BOOKS,
        },
        ("dhan", _) => PoolLimits::single(50),
        _ => PoolLimits::single(3000),
    }
}

/// How a deeper-book socket's broker words a subscribe past its room, where
/// its web adapter answers it before the pool does: Dhan's
/// SUBSCRIPTION_LIMIT (dhan_adapter.py:395) for its 20 levels, and what its
/// log says of a 200-level book served 20 instead. Others: the pool's words.
pub(crate) fn depth_room_refusal(broker: &str, levels: u8) -> Option<&'static str> {
    match (broker, levels) {
        ("dhan", 200) => Some("All 3 Dhan 200-level connections are in use, using 20-level depth"),
        ("dhan", _) => Some("Maximum 50 subscriptions allowed for 20-depth"),
        _ => None,
    }
}

/// When a silent deep book steps down, for a broker whose web adapter does
/// so (audit P-10): Dhan's 20 levels 30 s after the subscription and after
/// the last book (web broker/dhan/streaming/dhan_adapter.py:409-412,
/// 972-1066), its 200 levels 30 s after the subscription until the first
/// book (`_check_200depth_fallbacks`, openalgo#2899). Fyers' 50-level TBT
/// book has no such fallback on the web.
pub fn deep_book_silence(broker: &str, levels: u8) -> Option<Silence> {
    (broker == "dhan").then_some(Silence {
        after: Duration::from_secs(30),
        until_first: levels == 200,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every broker has a pool, the web's unless its own limits are lower,
    /// and no pool is larger than the web's 3,000 instruments but Fyers',
    /// which the web sizes to its Prime plan's 5,000 on one connection
    /// (openalgo#2735), where the trader's plan refuses first.
    #[test]
    fn every_broker_has_a_pool_no_larger_than_the_webs() {
        for id in crate::brokers::catalog::ALL_BROKERS {
            let l = pool_limits(id);
            assert!(l.connections >= 1 && l.per_connection >= 1, "{id}");
            if *id != "fyers" {
                assert!(l.total() <= PoolLimits::WEB_DEFAULT.total(), "{id}");
            }
        }
        assert_eq!(pool_limits("fyers"), PoolLimits::single(5000));
        assert_eq!(pool_limits("zerodha"), PoolLimits::WEB_DEFAULT);
        assert_eq!(pool_limits("angel"), PoolLimits::WEB_DEFAULT);
        assert_eq!(pool_limits("fivepaisa").connections, 1);
        assert_eq!(pool_limits("hdfcsky").per_connection, 300);
        assert_eq!(pool_limits("sahi").per_connection, 1000);
        assert_eq!(pool_limits("sahi").total(), 3000);
        assert_eq!(pool_limits("compositedge"), PoolLimits::single(3000));
        assert_eq!(depth_limits("dhan", 20), PoolLimits::single(50));
        assert_eq!(
            depth_room_refusal("dhan", 20),
            Some("Maximum 50 subscriptions allowed for 20-depth")
        );
        assert_eq!(depth_room_refusal("fyers", 50), None);
        let silence = |levels| deep_book_silence("dhan", levels).map(|s| (s.after, s.until_first));
        assert_eq!(silence(20), Some((Duration::from_secs(30), false)));
        assert_eq!(silence(200), Some((Duration::from_secs(30), true)));
        assert_eq!(deep_book_silence("fyers", 50), None);
    }

    /// Dhan drops a login's oldest connection for each one past five
    /// (openalgo#2899): all its market data sockets together stay within
    /// them, so no 200-level book ever costs another feed its connection.
    #[test]
    fn dhans_sockets_together_stay_within_its_five_connections() {
        let deep: usize = [20, 200]
            .map(|levels| depth_limits("dhan", levels).connections)
            .iter()
            .sum();
        assert_eq!(depth_limits("dhan", 200).total(), 3);
        assert_eq!(pool_limits("dhan").connections + deep, 5);
        assert_eq!(pool_limits("dhan").total(), PoolLimits::WEB_DEFAULT.total());
    }

    /// A feed that bounds its own connection (and logs what it leaves out)
    /// is never handed more than that bound, so no instrument is
    /// acknowledged and then dropped (audit C02).
    #[test]
    fn no_pool_hands_a_connection_more_than_its_feed_takes() {
        use crate::brokers::{iiflcapital, kotak, rupeezy, sahi};
        for (id, bound) in [
            ("sahi", sahi::streaming::MAX_INSTRUMENTS),
            ("rupeezy", rupeezy::streaming::MAX_INSTRUMENTS),
            ("kotak", kotak::streaming::MAX_SUBSCRIPTIONS),
            ("iiflcapital", iiflcapital::streaming::MAX_INSTRUMENTS),
        ] {
            assert!(pool_limits(id).per_connection <= bound, "{id}");
        }
    }
}
