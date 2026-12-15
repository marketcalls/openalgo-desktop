//! Web `test/test_fyers_plan_limits.py` (openalgo#2735): the plan limits
//! and the refusal's words. The counting (held, lingering until the socket
//! is replaced) is the market data manager's, tested with it
//! (`websocket::manager::room::tests`); the refusal a client reads in the
//! subscribe reply is tested through the feed server in
//! `tests/it/feed_capacity.rs` (`the_101st_symbol_on_fyers_standard_is_refused_in_the_reply`).

use super::*;
use crate::brokers::common::streaming::FeedMode;

fn sbin() -> FeedSubscription {
    FeedSubscription {
        symbol: "SBIN".into(),
        exchange: "NSE".into(),
        token: "10100000003045".into(),
        brsymbol: "NSE:SBIN-EQ".into(),
        brexchange: "NSE".into(),
        mode: FeedMode::Quote,
        depth: 5,
    }
}

fn count(held: usize, lingering: usize) -> Occupancy {
    Occupancy { held, lingering }
}

/// web test_shipped_file_holds_the_documented_limits: Fyers Plans & Limits.
#[test]
fn each_plan_has_fyers_published_limits() {
    let standard = profile(FyersPlan::Standard);
    assert_eq!((standard.total_symbols, standard.tbt_symbols), (100, 1));
    let prime = profile(FyersPlan::Prime);
    assert_eq!((prime.total_symbols, prime.tbt_symbols), (5000, 5));
    // web test_factory_sizes_the_pool_from_pool_limits: (5000, 1).
    assert_eq!(POOL_SIZE, 5000);
}

/// web test_the_101st_symbol_is_refused_with_counts: the exact sentence of
/// the web adapter's FYERS_PLAN_LIMIT answer, which the web proxy hands the
/// client as the item's message.
#[test]
fn the_101st_symbol_on_standard_is_refused_in_the_webs_words() {
    for held in 0..100 {
        assert_eq!(
            plan_refusal(FyersPlan::Standard, &sbin(), count(held, 0)),
            None
        );
    }
    assert_eq!(
        plan_refusal(FyersPlan::Standard, &sbin(), count(100, 0)).as_deref(),
        Some(
            "Fyers Standard plan streams at most 100 symbols per user, all connections \
             together. 100 are in use, so NSE:SBIN was not subscribed. Unsubscribe other \
             symbols or choose Prime on Broker Configuration if your Fyers API subscription \
             is Prime."
        )
    );
}

/// web test_let_go_keeps_the_slot_until_the_socket_resets: what Fyers
/// still counts after an unsubscribe is named.
#[test]
fn a_refusal_names_what_fyers_still_holds_after_an_unsubscribe() {
    assert_eq!(
        plan_refusal(FyersPlan::Standard, &sbin(), count(99, 1)).as_deref(),
        Some(
            "Fyers Standard plan streams at most 100 symbols per user, all connections \
             together. 100 are in use (99 subscribed, 1 unsubscribed but still held by Fyers \
             until the feed reconnects), so NSE:SBIN was not subscribed. Unsubscribe other \
             symbols or choose Prime on Broker Configuration if your Fyers API subscription \
             is Prime."
        )
    );
    assert_eq!(
        plan_refusal(FyersPlan::Standard, &sbin(), count(98, 1)),
        None
    );
}

/// web test_prime_refusal_does_not_suggest_prime.
#[test]
fn a_prime_refusal_does_not_suggest_prime() {
    assert_eq!(
        plan_refusal(FyersPlan::Prime, &sbin(), count(4999, 0)),
        None
    );
    assert_eq!(
        plan_refusal(FyersPlan::Prime, &sbin(), count(5000, 0)).as_deref(),
        Some(
            "Fyers Prime plan streams at most 5000 symbols per user, all connections \
             together. 5000 are in use, so NSE:SBIN was not subscribed. Unsubscribe other \
             symbols."
        )
    );
}

/// web test_tbt_cap_falls_back_to_five_levels and
/// test_tbt_on_prime_allows_five_on_the_connection: the words logged when
/// a 50-level book is served 5 levels.
#[test]
fn the_tbt_connection_takes_one_on_standard_and_five_on_prime() {
    assert_eq!(tbt_refusal(FyersPlan::Standard, &sbin(), count(0, 0)), None);
    assert_eq!(
        tbt_refusal(FyersPlan::Standard, &sbin(), count(1, 0)).as_deref(),
        Some(
            "Fyers Standard plan allows 1 symbol(s) of 50-level depth on a connection; 1 in \
             use, so NSE:SBIN gets 5-level depth."
        )
    );
    let prime: Vec<bool> = (0..6)
        .map(|held| tbt_refusal(FyersPlan::Prime, &sbin(), count(held, 0)).is_some())
        .collect();
    assert_eq!(prime, [false, false, false, false, false, true]);
}

/// web test_a_downgrade_evicts_nothing_and_refuses_new_symbols: said once,
/// only when more are in use than the new plan allows.
#[test]
fn a_downgrade_past_the_new_total_is_reported() {
    assert_eq!(downgrade_warning(FyersPlan::Standard, 100), None);
    assert_eq!(
        downgrade_warning(FyersPlan::Standard, 150).as_deref(),
        Some(
            "Fyers plan changed to Standard, which streams at most 100 symbols per user. 150 \
             are already in use and keep streaming; new symbols are refused until the count \
             is below the limit."
        )
    );
}

fn equity(i: usize) -> FeedSubscription {
    FeedSubscription {
        symbol: format!("S{i}"),
        token: format!("1010000000{:04}", 1000 + i),
        brsymbol: format!("NSE:S{i}-EQ"),
        ..sbin()
    }
}

/// web test_standard_keeps_the_first_100_of_150_in_request_order and
/// test_a_plan_change_applies_on_the_next_admit: the session's feed, with
/// the broker's rule on it, keeps the first 100 on Standard and refuses
/// the rest in the web's words; Prime, chosen on Broker Configuration,
/// applies to the next subscribe.
#[tokio::test]
async fn the_feed_keeps_100_symbols_on_standard_until_prime_is_chosen() {
    use crate::brokers::common::symbols::SymbolResolver;
    use crate::brokers::fyers::FyersBroker;
    use crate::brokers::Broker;
    use crate::websocket::{FeedConfig, WebSocketManager};

    let broker = FyersBroker::new(SymbolResolver::new());
    let feed = WebSocketManager::with_config(FeedConfig {
        max_instruments: POOL_SIZE,
        ..FeedConfig::default()
    });
    feed.set_room(broker.feed_room());
    let answers = feed.admit((0..150).map(equity).collect()).await;
    assert!(answers[..100].iter().all(Result::is_ok));
    assert_eq!(
        answers[100],
        Err(
            "Fyers Standard plan streams at most 100 symbols per user, all connections \
             together. 100 are in use, so NSE:S100 was not subscribed. Unsubscribe other \
             symbols or choose Prime on Broker Configuration if your Fyers API subscription \
             is Prime."
                .to_string()
        )
    );
    assert!(answers[101..].iter().all(Result::is_err));
    assert_eq!(feed.instrument_count(), 100);

    broker.set_rate_plan("prime");
    assert_eq!(feed.admit(vec![equity(100)]).await, vec![Ok(())]);
    // Back to Standard: nothing is dropped, new symbols are refused.
    broker.set_rate_plan("standard");
    assert!(feed.admit(vec![equity(101)]).await[0].is_err());
    assert_eq!(feed.instrument_count(), 101);
}

/// web test_tbt_cap_falls_back_to_five_levels: the 50-level socket's rule
/// takes one book on Standard and five on Prime.
#[test]
fn the_brokers_depth_rule_follows_the_plan() {
    use crate::brokers::common::symbols::SymbolResolver;
    use crate::brokers::fyers::FyersBroker;
    use crate::brokers::Broker;

    let broker = FyersBroker::new(SymbolResolver::new());
    let rule = broker
        .depth_feed_room()
        .expect("Fyers caps its 50-level socket");
    assert_eq!(rule(&sbin(), count(0, 0)), None);
    assert!(rule(&sbin(), count(1, 0)).is_some());
    broker.set_rate_plan("prime");
    assert_eq!(rule(&sbin(), count(4, 0)), None);
    assert!(rule(&sbin(), count(5, 0)).is_some());
}
