//! A bare underlying read as its near-month future (openalgo#2746): the
//! exact base, the day it expires, a name that is neither, and an exchange
//! whose instruments are not loaded.

use super::*;
use crate::agent::contract::tool::Surface;
use crate::agent::tools::testkit::{future_rows, Kit};
use chrono::Duration;

fn kit() -> Kit {
    let kit = Kit::new();
    kit.app().symbols.load(future_rows());
    kit
}

fn near(kit: &Kit, name: &str, exchange: &str) -> Option<NearMonth> {
    match resolve_unlisted(kit.app(), name, exchange) {
        Some(Unlisted::Near(near)) => Some(near),
        _ => None,
    }
}

fn symbol(kit: &Kit, name: &str, exchange: &str) -> Option<String> {
    near(kit, name, exchange).map(|n| n.symbol)
}

/// CRUDEOIL is not CRUDEOILM and GOLD is not GOLDM or GOLDPETAL, though
/// their contracts expire sooner.
#[tokio::test]
async fn a_bare_name_is_its_own_near_month_future() {
    let kit = kit();
    let crude = near(&kit, "CRUDEOIL", "MCX").unwrap_or_else(|| panic!("no near month"));
    assert_eq!(crude.symbol, "CRUDEOIL19OCT26FUT");
    assert_eq!(crude.title(), "CRUDEOIL, near month: CRUDEOIL19OCT26FUT");
    assert_eq!(
        crude.notice(),
        "CRUDEOIL on MCX is an underlying, not a contract: this is its near-month future CRUDEOIL19OCT26FUT (expiry 19-OCT-26), not a spot price."
    );
    assert_eq!(
        crude.wire(),
        json!({"from": "CRUDEOIL", "symbol": "CRUDEOIL19OCT26FUT", "exchange": "MCX", "expiry": "19-OCT-26", "expires_today": false})
    );
    assert_eq!(
        symbol(&kit, "GOLD", "MCX").as_deref(),
        Some("GOLD04DEC26FUT")
    );
    assert_eq!(
        symbol(&kit, "NIFTY", "NFO").as_deref(),
        Some("NIFTY27OCT26FUT")
    );
    assert_eq!(
        symbol(&kit, "USDINR", "CDS").as_deref(),
        Some("USDINR09OCT26FUT")
    );
}

/// NATURALGAS expires today: it is the near month until the MCX session
/// ends, and says so; the next one is read after that.
#[tokio::test]
async fn on_its_expiry_day_a_contract_is_near_until_it_stops_trading() {
    let kit = kit();
    let today = near(&kit, "NATURALGAS", "MCX").unwrap_or_else(|| panic!("no near month"));
    assert_eq!(today.symbol, "NATURALGAS09OCT26FUT");
    assert!(today.expires_today);
    assert_eq!(
        today.title(),
        "NATURALGAS, near month: NATURALGAS09OCT26FUT (expires today)"
    );
    assert!(today.notice().ends_with("It expires today."));
    // 23:59 IST, after any MCX close.
    kit.t.clock.advance(Duration::minutes(13 * 60 + 59));
    assert_eq!(
        symbol(&kit, "NATURALGAS", "MCX").as_deref(),
        Some("NATURALGAS28OCT26FUT")
    );
}

/// A currency future stops trading at 12:30 on its expiry day, though the
/// segment trades on to 17:00: the dead contract is not read as the near
/// month for the rest of the afternoon.
#[tokio::test]
async fn a_currency_contract_gives_way_at_half_past_twelve() {
    let kit = kit();
    kit.t.clock.advance(Duration::minutes(2 * 60 + 29));
    assert_eq!(
        symbol(&kit, "USDINR", "CDS").as_deref(),
        Some("USDINR09OCT26FUT")
    );
    kit.t.clock.advance(Duration::minutes(2));
    assert_eq!(
        symbol(&kit, "USDINR", "CDS").as_deref(),
        Some("USDINR28OCT26FUT")
    );
}

#[tokio::test]
async fn a_name_that_is_neither_is_told_what_is_listed_near_it() {
    let kit = kit();
    assert_eq!(
        resolve_unlisted(kit.app(), "CRUDE", "MCX"),
        Some(Unlisted::Unknown)
    );
    // A bare name means nothing else on the cash exchanges.
    assert_eq!(resolve_unlisted(kit.app(), "CRUDEOIL", "NSE"), None);
    let ctx = kit.ctx(Surface::Chat);
    let said = unknown_name(&ctx, "CRUDEOILM", "MCX").await;
    assert_eq!(
        said,
        "CRUDEOILM is neither a symbol listed on MCX nor an underlying with a live future there. Near matches on MCX: CRUDEOILM19OCT26FUT."
    );
    let said = unknown_name(&ctx, "ZZZ", "MCX").await;
    assert!(
        said.ends_with("No symbol listed on MCX starts with ZZZ."),
        "{}",
        said
    );
}

/// An exchange whose instruments are not loaded cannot say what a name is:
/// the trader is told how to load them, never that the name is unknown.
#[tokio::test]
async fn an_exchange_without_instruments_says_how_to_load_them() {
    let kit = Kit::new();
    match resolve_unlisted(kit.app(), "CRUDEOIL", "MCX") {
        Some(Unlisted::NotLoaded(why)) => assert!(
            why.starts_with("Master contracts not ready: OpenAlgo holds no MCX instruments, so CRUDEOIL cannot be looked up. Master contracts download after login;"),
            "{}",
            why
        ),
        other => panic!("{:?}", other),
    }
}
