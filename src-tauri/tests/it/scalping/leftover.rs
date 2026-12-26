//! Stops that outlived their position: one on a contract that has expired.

use super::*;
use openalgo_desktop_lib::services::obligations::open_live_obligations;

fn stops(h: &H) -> usize {
    h.ctx.scalping.store.active_sl(None).unwrap().len()
}

/// C7: a stop on a contract that expired (29 September) stayed active for
/// ever. The monitor removes it at its start; one that expires today stays.
#[tokio::test]
async fn a_stop_on_an_expired_contract_is_removed_at_the_start() {
    let h = H::new().await;
    let mon = h.ctx.scalping.monitor.clone();
    wait_for(|| mon.is_running()).await;
    mon.stop().await;
    let on = |symbol: &str| SlUpsert {
        symbol: symbol.into(),
        ..leg("live")
    };
    // The app's day is 3 October 2026.
    let (expired, today) = ("NIFTY29SEP2622000CE", "NIFTY03OCT2622000CE");
    h.ctx.scalping.store.upsert_sl(&on(expired)).unwrap();
    h.ctx.scalping.store.upsert_sl(&on(today)).unwrap();
    let open = || {
        open_live_obligations(&h.ctx, "zerodha")
            .unwrap()
            .scalping_stops
    };
    assert_eq!(open(), 1, "the expired one holds nothing back");
    mon.start();
    wait_for(|| mon.leg_count() == 1 && stops(&h) == 1).await;
    let left = h.ctx.scalping.store.active_sl(None).unwrap();
    assert_eq!(
        left.iter().map(|s| s.symbol.as_str()).collect::<Vec<_>>(),
        [today]
    );
    assert_eq!(mon.leg_count(), 1);
    h.shutdown().await;
}
