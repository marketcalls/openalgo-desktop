//! The Greeks API around the expiry cut-off (web `test_greeks_expiry_day.py`,
//! `test_iv_above_cap.py`; openalgo#2766, #2773, #2774). Every number is
//! worked by hand or priced at a known volatility and solved back.

use super::*;
use crate::analytics::black76::{self as bs, Flag};
use crate::brokers::BrokerRegistry;
use crate::state::testing::{build, TestCtx};

fn ist(y: i32, mo: u32, d: u32, h: u32, mi: u32) -> DateTime<Utc> {
    Kolkata
        .with_ymd_and_hms(y, mo, d, h, mi, 0)
        .single()
        .unwrap()
        .with_timezone(&Utc)
}

fn at(now: DateTime<Utc>) -> TestCtx {
    build(BrokerRegistry::with(vec![]), now)
}

fn greeks(ctx: &AppState, symbol: &str, exchange: &str, forward: f64, price: f64) -> Reply {
    let c = parse_option_symbol(symbol).unwrap();
    GreeksInput::new(symbol, exchange, &c, forward, price).calculate(ctx)
}

/// From 15:30 to the NFO close an expiring leg answers 200 with its
/// settled Greeks: a stock call in the money is exercised into the stock
/// (delta 1), a put out of the money is worth nothing (0), and a NIFTY call
/// settles in cash (0). The desktop answered 400 "Option has expired".
#[tokio::test]
async fn a_leg_past_its_cutoff_answers_its_settled_greeks() {
    let t = at(ist(2026, 10, 30, 15, 35));
    let r = greeks(&t.ctx, "RELIANCE30OCT261400CE", "NFO", 1410.0, 10.5);
    assert_eq!(r.status, 200, "{}", r.body);
    let b = &r.body;
    assert_eq!(b["implied_volatility"], Value::Null);
    assert_eq!(b["time_value"], json!(0));
    assert_eq!(b["days_to_expiry"], json!(0));
    assert_eq!(b["intrinsic_value"], json!(10.0));
    assert_eq!(b["greeks"]["delta"], json!(1.0));
    assert_eq!(b["greeks"]["gamma"], json!(0));
    let note = b["note"].as_str().unwrap();
    assert!(
        note.starts_with("Settlement price fixed at 15:30 IST on 30-Oct-2026: "),
        "{note}"
    );
    assert!(note.contains("Delta is 1 (call) or -1 (put)"), "{note}");

    let r = greeks(&t.ctx, "RELIANCE30OCT261400PE", "NFO", 1410.0, 0.5);
    assert_eq!(r.body["greeks"]["delta"], json!(0.0));
    let r = greeks(&t.ctx, "RELIANCE30OCT261400PE", "NFO", 1390.0, 10.5);
    assert_eq!(r.body["greeks"]["delta"], json!(-1.0));

    let r = greeks(&t.ctx, "NIFTY30OCT2624000CE", "NFO", 24_100.0, 100.5);
    assert_eq!(r.status, 200);
    assert_eq!(r.body["greeks"]["delta"], json!(0.0));
    assert!(r.body["note"].as_str().unwrap().contains("settles in cash"));
}

/// After the session closes the contract is gone: 400, as before.
#[tokio::test]
async fn after_the_close_the_leg_has_expired() {
    let t = at(ist(2026, 10, 30, 16, 0));
    let r = greeks(&t.ctx, "RELIANCE30OCT261400CE", "NFO", 1410.0, 10.5);
    assert_eq!(r.status, 400);
    assert_eq!(r.message(), "Option has expired on 30-Oct-2026");
}

/// Thirty minutes before the cut-off is priced as thirty minutes, not the
/// old floor of 0.0001 years (52.6 minutes), which read a 15 percent leg at
/// about 11.3 percent.
#[tokio::test]
async fn the_last_hour_is_priced_as_the_time_left() {
    let t = at(ist(2026, 10, 30, 15, 0));
    let years = 30.0 / 1440.0 / 365.0;
    let px = bs::price(Flag::Call, 24_000.0, 24_000.0, years, 0.0, 0.15);
    let r = greeks(&t.ctx, "NIFTY30OCT2624000CE", "NFO", 24_000.0, px);
    assert_eq!(r.status, 200, "{}", r.body);
    assert_eq!(r.body["implied_volatility"], json!(15.0));
    assert_eq!(r.body["days_to_expiry"], json!(0.0208));
}

/// Inside the last day a price needing more than 500 percent is a stale
/// last trade: no IV, the Greeks of a leg worth its intrinsic value, and
/// why. A price at or above the strike (put) gives no volatility at all:
/// 200 with that note, where the solver read its 500 percent cap.
#[tokio::test]
async fn an_iv_the_time_left_cannot_carry_is_not_reported() {
    let t = at(ist(2026, 10, 30, 15, 0));
    let years = 30.0 / 1440.0 / 365.0;
    let px = bs::price(Flag::Call, 24_000.0, 24_000.0, years, 0.0, 6.0);
    let r = greeks(&t.ctx, "NIFTY30OCT2624000CE", "NFO", 24_000.0, px);
    assert_eq!(r.status, 200, "{}", r.body);
    assert_eq!(r.body["implied_volatility"], Value::Null);
    assert_eq!(r.body["greeks"]["delta"], json!(0.0));
    assert_eq!(r.body["note"], json!(greeks_answers::STALE_PRICE_NOTE));

    let t = at(ist(2026, 10, 26, 10, 0));
    let r = greeks(&t.ctx, "NIFTY30OCT2624000PE", "NFO", 23_900.0, 24_000.0);
    assert_eq!(r.status, 200, "{}", r.body);
    assert_eq!(r.body["implied_volatility"], Value::Null);
    assert_eq!(r.body["greeks"]["delta"], json!(-1.0));
    assert_eq!(r.body["time_value"], json!(23_900.0));
    assert_eq!(r.body["note"], json!(greeks_answers::ABOVE_BOUND_NOTE));
}

/// MCX options expire at the close of the expiry day's session, read from
/// the market calendar (23:55 by default), not at 23:30; Delta Exchange
/// options at 17:30 IST and XAUT ones at 21:30, not at 15:30; currency
/// options on CDS and BCD at 12:30.
#[tokio::test]
async fn the_cutoff_follows_the_venue() {
    let t = at(ist(2026, 11, 17, 23, 40));
    let r = greeks(&t.ctx, "CRUDEOIL17NOV265000CE", "MCX", 5000.0, 20.0);
    assert_eq!(r.status, 200, "{}", r.body);
    assert_eq!(r.body["days_to_expiry"], json!(0.0104));

    let t = at(ist(2026, 11, 27, 16, 30));
    let r = greeks(&t.ctx, "BTC27NOV2690000CE", "CRYPTO", 90_000.0, 400.0);
    assert_eq!(r.status, 200, "{}", r.body);
    assert_eq!(r.body["days_to_expiry"], json!(0.0417));
    let r = greeks(&t.ctx, "XAUT27NOV264000CE", "CRYPTO", 4000.0, 30.0);
    assert_eq!(r.status, 200, "{}", r.body);
    assert_eq!(r.body["days_to_expiry"], json!(0.2083));

    let day = NaiveDate::from_ymd_opt(2026, 11, 17).unwrap();
    let hm = |h, m| NaiveTime::from_hms_opt(h, m, 0).unwrap();
    assert_eq!(
        expiry_cutoff::expiry_cutoff_time(&t.ctx, "NFO", "NIFTY", day),
        hm(15, 30)
    );
    assert_eq!(
        expiry_cutoff::expiry_cutoff_time(&t.ctx, "BFO", "RELIANCE", day),
        hm(15, 30)
    );
    assert_eq!(
        expiry_cutoff::expiry_cutoff_time(&t.ctx, "CDS", "USDINR", day),
        hm(12, 30)
    );
    // A BSE currency option stops at 12:30 like an NSE one (web
    // test_a_currency_option_on_either_exchange_stops_at_1230, openalgo#2792).
    assert_eq!(
        expiry_cutoff::expiry_cutoff_time(&t.ctx, "BCD", "USDINR", day),
        hm(12, 30)
    );
    assert_eq!(
        expiry_cutoff::expiry_cutoff_time(&t.ctx, "NCO", "GUARSEED10", day),
        hm(23, 55)
    );
    assert_eq!(
        expiry_cutoff::expiry_cutoff_time(&t.ctx, "NCDEX", "GUARSEED10", day),
        hm(15, 30)
    );
}

/// CoinDCX settles every option at 13:30 IST, XAUT ones too: with its
/// master loaded the Greeks count to that time, and a contract stops being
/// listed then. The web prices them to Delta's times, four hours too long.
#[tokio::test]
async fn a_crypto_cutoff_follows_the_broker() {
    let now = ist(2026, 11, 27, 12, 30);
    let t = at(now);
    let stamp = crate::brokers::common::symbols::MasterStamp {
        broker: "coindcx".into(),
        stored_at: now,
    };
    let cleared = t.ctx.symbols.clear_generation();
    let loaded = t
        .ctx
        .symbols
        .load_master_if(Default::default(), cleared, stamp);
    assert!(loaded.is_some());
    for (symbol, forward, price) in [
        ("BTC27NOV2690000CE", 90_000.0, 400.0),
        ("XAUT27NOV264000CE", 4000.0, 30.0),
    ] {
        let r = greeks(&t.ctx, symbol, "CRYPTO", forward, price);
        assert_eq!(r.status, 200, "{}", r.body);
        assert_eq!(r.body["days_to_expiry"], json!(0.0417), "{symbol}");
    }
    let listed = |broker, now| listed_live_at(broker, "27-NOV-26", "CRYPTO", Some("BTC"), now);
    assert!(listed(Some("coindcx"), now));
    let after = ist(2026, 11, 27, 13, 30);
    assert!(!listed(Some("coindcx"), after));
    assert!(listed(Some("deltaexchange"), after));
}

/// A batch leg whose session has closed has no time value and no implied
/// volatility (web openalgo#2774), not the IV 0 of a solved leg.
#[tokio::test]
async fn an_expired_batch_leg_has_no_time_value_or_iv() {
    let c = parse_option_symbol("RELIANCE30OCT261400CE").unwrap();
    let g = GreeksInput::new("RELIANCE30OCT261400CE", "NFO", &c, 1410.0, 12.0);
    let v = greeks_answers::expired_entry(&g);
    assert_eq!(v["implied_volatility"], Value::Null);
    assert_eq!(v["time_value"], json!(0));
    assert_eq!(v["intrinsic_value"], json!(10.0));
    assert_eq!(v["interest_rate"], json!(0));
    assert_eq!(v["greeks"]["delta"], json!(0));
}

/// Web `evals/math/data/expiry_close.json` (openalgo#2719): days of time
/// value left at a fixed moment, to the 15:30 IST settlement cut-off of an
/// NFO index or stock option, and none after it.
#[tokio::test]
async fn expiry_close_reference_legs() {
    let data: Value = serde_json::from_str(include_str!(
        "../../../tests/fixtures/math/expiry_close.json"
    ))
    .unwrap();
    let t = at(ist(2026, 7, 1, 10, 0));
    for leg in data["legs"].as_array().unwrap() {
        let s = |k: &str| leg[k].as_str().unwrap();
        let when = |k: &str| {
            DateTime::parse_from_rfc3339(s(k))
                .unwrap()
                .with_timezone(&Utc)
        };
        let cutoff = contract_cutoff(&t.ctx, s("expiry"), "NFO", s("root"), None).unwrap();
        assert_eq!(cutoff, when("cutoff"), "{leg}");
        let days = time_to_expiry(cutoff, when("at")).map_or(0.0, |(d, _)| d);
        let want = leg["days"].as_f64().unwrap();
        assert!((days - want).abs() < 1e-9, "{leg}: {days}");
    }
}
