//! A sign-in that finds the current stored master already loaded keeps it
//! (web openalgo#2533, test/test_master_contract_cutoff_refresh.py, "Fix 1").
//! On the web a second device resuming the session rebuilt the whole cache;
//! on the desktop a resume while the session is live never reaches `ensure`,
//! so what remains is a sign-in again to the same broker, which reloaded
//! the whole stored master from SQLite.

use super::cutoff_refresh::tests::{ist, World};
use super::*;
use crate::brokers::types::AuthToken;
use crate::db::sqlite::master_contract_status as mcs;

/// A Kotak session whose master was downloaded at 08:28, after the cutoff:
/// the smart rule says no download.
async fn fresh() -> World {
    World::of("kotak", ist(1, 8, 28, 0)).await
}

/// Web test_symbols_are_loaded_when_the_cache_holds_the_broker
#[tokio::test]
async fn symbols_are_loaded_when_memory_holds_the_stored_master() {
    let w = fresh().await;
    assert!(symbols_already_loaded(&w.t.ctx, "kotak"));
}

/// Web test_symbols_are_not_loaded_otherwise
#[tokio::test]
async fn symbols_are_not_loaded_otherwise() {
    let w = fresh().await;
    let ctx = &w.t.ctx;
    assert!(!symbols_already_loaded(ctx, "zerodha"), "another broker's");

    {
        let _running = w.hold_claim();
        assert!(!symbols_already_loaded(ctx, "kotak"), "a download runs");
    }

    mcs::init_pending(&ctx.sqlite.conn().unwrap(), "kotak", ctx.now()).unwrap();
    assert!(
        !symbols_already_loaded(ctx, "kotak"),
        "the row is not ready"
    );
    mcs::mark_ready_cached(&ctx.sqlite.conn().unwrap(), "kotak", ctx.now()).unwrap();
    assert!(symbols_already_loaded(ctx, "kotak"));

    // Desktop: memory holds rows that did not come from the stored master.
    ctx.symbols
        .load(vec![crate::brokers::common::symbols::tests::row(
            "SBIN", "SBIN-EQ", "NSE", "3045",
        )]);
    assert!(
        !symbols_already_loaded(ctx, "kotak"),
        "not the stored master"
    );

    ctx.symbols.clear();
    assert!(!symbols_already_loaded(ctx, "kotak"), "nothing loaded");
}

/// Desktop: memory holds an older stored master than the one stored now
/// (a download that stored its rows after the session it ran for ended).
#[tokio::test]
async fn an_older_master_in_memory_is_not_kept() {
    let w = fresh().await;
    let ctx = &w.t.ctx;
    w.t.clock.set(ist(1, 9, 0, 0));
    let mut conn = ctx.sqlite.conn().unwrap();
    let rows = vec![crate::brokers::common::symbols::tests::row(
        "INFY", "INFY-EQ", "NSE", "1594",
    )];
    symbol::store_master(
        &mut conn,
        "kotak",
        ctx.now(),
        &crate::brokers::types::MasterContract::new(rows),
    )
    .unwrap();
    assert!(!symbols_already_loaded(ctx, "kotak"));
}

async fn sign_in_again(w: &World) -> usize {
    let adapter: Arc<dyn Broker> = w.kotak.clone();
    ensure(&w.t.ctx, &adapter, &AuthToken::new("t"))
        .await
        .unwrap()
}

/// Web test_a_login_keeps_symbols_already_loaded and
/// test/test_gthread_foundation_db.py::test_a_login_with_the_symbols_already_loaded_keeps_them:
/// the generation in memory stays, nothing is read or downloaded, and the
/// status row stays ready.
#[tokio::test]
async fn a_sign_in_keeps_symbols_already_loaded() {
    let w = fresh().await;
    w.t.clock.set(ist(1, 10, 35, 0));
    let before = w.t.ctx.symbols.snapshot();
    assert_eq!(sign_in_again(&w).await, 1);
    assert!(
        Arc::ptr_eq(&before, &w.t.ctx.symbols.snapshot()),
        "the sign-in rebuilt the symbols it already had"
    );
    assert_eq!(w.downloads(), 1);
    let conn = w.t.ctx.sqlite.conn().unwrap();
    let row = mcs::get(&conn, "kotak", w.t.ctx.now()).unwrap().unwrap();
    assert!(row.is_ready, "{}", row.status);
}

/// Web test_a_login_loads_the_saved_contract_when_the_cache_lacks_it
#[tokio::test]
async fn a_sign_in_loads_the_stored_master_when_memory_lacks_it() {
    let w = fresh().await;
    w.t.clock.set(ist(1, 10, 35, 0));
    w.t.ctx.symbols.clear();
    assert_eq!(sign_in_again(&w).await, 1);
    assert!(w.t.ctx.symbols.token("SBIN", "NSE").is_some());
    assert_eq!(w.downloads(), 1, "loaded from the store");
}

/// Web test_a_login_still_downloads_a_contract_from_before_the_cutoff:
/// loaded symbols do not stop a due download.
#[tokio::test]
async fn a_sign_in_still_downloads_a_master_from_before_the_cutoff() {
    let w = World::of("kotak", ist(1, 7, 46, 0)).await;
    w.t.clock.set(ist(1, 10, 35, 0));
    assert!(symbols_already_loaded(&w.t.ctx, "kotak"));
    assert_eq!(sign_in_again(&w).await, 1);
    assert_eq!(w.downloads(), 2);
}
