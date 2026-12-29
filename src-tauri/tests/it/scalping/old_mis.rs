//! The stops that an earlier version saved under MIS at a broker with NRML
//! alone for F&O (`one_product`), when they are looked for: one on a contract
//! that has expired goes without a word, none goes while it is not known which
//! account is signed in, and asking that never holds up the prices. The notes
//! of the last scalping review, 29 December.

use super::*;
use openalgo_desktop_lib::services::live_owner::LiveOwner;
use std::time::Instant;

/// Its expiry day is over in these tests, on 5 October 2026.
const EXPIRED: &str = "NIFTY29SEP2622000CE";
const ACCOUNT: &str = "AB1234";

/// The monitor at a broker with NRML alone, signed in to `account`.
fn at_one_product(account: &'static str) -> M {
    let m = monitor();
    *m.gw.nrml_only.lock() = true;
    *m.gw.account.lock() = account;
    m
}

/// A Live stop on `symbol` that `account` of this broker saved.
fn saved_by(account: &str, symbol: &str, product: &str) -> SlUpsert {
    SlUpsert {
        symbol: symbol.into(),
        product: product.into(),
        owner: Some(LiveOwner::new("fake", account)),
        ..leg("live")
    }
}

impl M {
    /// The contracts that have an active stop.
    fn with_a_stop(&self) -> Vec<String> {
        let stops = self.store.active_sl(None).unwrap();
        stops.into_iter().map(|s| s.symbol).collect()
    }
}

/// The contract is over, and so is what the stop was for: there is no
/// position to set one on again, which is what the message asks for. The one
/// on a contract that still trades is told of as before.
#[tokio::test]
async fn an_old_stop_on_an_expired_contract_goes_without_a_word() {
    let m = at_one_product(ACCOUNT);
    for symbol in [EXPIRED, OPT] {
        let stop = saved_by(ACCOUNT, symbol, "MIS");
        m.store.upsert_sl(&stop).unwrap();
    }
    assert!(m.mon.sync().await);
    assert_eq!(m.with_a_stop(), Vec::<String>::new());
    let told = m.alerts.lock().clone();
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(told[0].contains(OPT), "{told:?}");
}

/// The account cannot be told while the saved keys cannot be read. Whose the
/// stop is cannot be told either then: it stays, and so it does when another
/// account turns out to be signed in, which must not remove it.
#[tokio::test]
async fn no_old_stop_goes_while_the_account_is_not_known() {
    for (signed_in, stays) in [("ZZ9999", true), (ACCOUNT, false)] {
        let m = at_one_product("");
        let stop = saved_by(ACCOUNT, OPT, "MIS");
        m.store.upsert_sl(&stop).unwrap();
        assert!(m.mon.sync().await);
        assert_eq!(m.with_a_stop(), [OPT], "nobody knows whose it is");
        let told = m.alerts.lock().clone();
        assert!(told.is_empty(), "{told:?}");

        *m.gw.account.lock() = signed_in;
        assert!(m.mon.sync().await);
        assert_eq!(m.with_a_stop().len(), usize::from(stays), "{signed_in}");
        let told = m.alerts.lock().clone();
        assert_eq!(told.len(), usize::from(!stays), "{signed_in}: {told:?}");
    }
}

/// Every read of the stops asks who is signed in, and the answer reads the
/// database until the account is known. No connection is free for three
/// seconds: a price that comes meanwhile is judged all the same.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_price_is_judged_while_the_old_stops_are_looked_for() {
    let m = at_one_product(ACCOUNT);
    let trails = SlUpsert {
        trailing_enabled: Some(true),
        trailing_step: Some(5.0),
        ..saved_by(ACCOUNT, OPT, "NRML")
    };
    m.store.upsert_sl(&trails).unwrap();
    m.mon.start();
    let watched = within(Duration::from_secs(5), || !m.prices.held.lock().is_empty()).await;
    assert!(watched, "the stop is watched");
    let reads = m.mon.stop_reads();
    *m.gw.keys.lock() = Some(m.db.clone());
    let db = m.db.clone();
    let holder = tokio::task::spawn_blocking(move || hold_the_pool(&db, 3000));
    let holder = holder.await.unwrap();
    m.mon.request_sync();
    // The consumer has begun the sync by then.
    tokio::time::sleep(Duration::from_millis(200)).await;
    let sent_at = Instant::now();
    send_tick(&m, 110.0);
    let moved = || {
        let stop = m.mon.leg("live", OPT, "NFO", "NRML").unwrap();
        stop.current_sl == Some(105.0)
    };
    let judged = within(Duration::from_secs(8), moved).await;
    let after = sent_at.elapsed();
    let held = !holder.is_finished();
    join(holder).await;
    assert!(judged, "the stop never moved");
    assert!(
        after < Duration::from_secs(1) && held,
        "judged {after:?} after it came, the database held: {held}"
    );
    let read = within(Duration::from_secs(5), || m.mon.stop_reads() > reads).await;
    assert!(read, "the sync ended once the database answered");
    m.mon.stop().await;
}
