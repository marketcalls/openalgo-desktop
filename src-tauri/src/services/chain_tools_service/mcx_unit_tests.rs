//! MCX open interest weighed in price units through the chain tools (web
//! `test_oi_units.py`, openalgo#2775): an MCX count is a lot, and a GOLDM
//! lot is 100 g quoted per 10 g, so each lot weighs 10, not its lot size
//! of 100 and not 1. Every total is worked by hand.

use super::*;
use crate::brokers::common::symbols::SymToken;
use crate::brokers::mock::MockBroker;
use crate::brokers::types::Quote;
use crate::brokers::{Broker, BrokerRegistry};
use crate::state::testing::{build, TestCtx};
use chrono::TimeZone;
use chrono_tz::Asia::Kolkata;
use std::sync::Arc;

fn contract(symbol: &str, expiry: &str, strike: f64, kind: &str) -> SymToken {
    SymToken {
        symbol: symbol.into(),
        brsymbol: symbol.into(),
        name: String::new(),
        exchange: "MCX".into(),
        brexchange: "MCX".into(),
        token: format!("MCX:{symbol}"),
        expiry: expiry.into(),
        strike,
        lot_size: 100,
        instrument_type: kind.into(),
        tick_size: 1.0,
    }
}

fn quote(symbol: &str, ltp: f64, oi: i64) -> Quote {
    Quote {
        symbol: symbol.into(),
        exchange: "MCX".into(),
        ltp,
        close: ltp,
        oi,
        ..Default::default()
    }
}

/// GOLDM 24DEC26 on Tuesday 1 December 2026, priced off the 05JAN27
/// future at 131050: call OI 100, 200, 300 and put OI 300, 200, 100 lots
/// on 130000, 131000 and 132000.
fn goldm() -> TestCtx {
    let now = Kolkata
        .with_ymd_and_hms(2026, 12, 1, 10, 0, 0)
        .single()
        .unwrap()
        .with_timezone(&chrono::Utc);
    let mock = Arc::new(MockBroker::new("zerodha"));
    let t = build(
        BrokerRegistry::with(vec![mock.clone() as Arc<dyn Broker>]),
        now,
    );
    let mut rows = vec![contract("GOLDM05JAN27FUT", "05-JAN-27", 0.0, "FUT")];
    mock.set_quote(quote("GOLDM05JAN27FUT", 131_050.0, 0));
    for (k, ce_oi, pe_oi) in [
        (130_000, 100, 300),
        (131_000, 200, 200),
        (132_000, 300, 100),
    ] {
        for (kind, oi) in [("CE", ce_oi), ("PE", pe_oi)] {
            let sym = format!("GOLDM24DEC26{k}{kind}");
            rows.push(contract(&sym, "24-DEC-26", f64::from(k), kind));
            mock.set_quote(quote(&sym, 500.0, oi));
        }
    }
    t.ctx.load_symbol_cache(rows);
    t.ctx.set_broker_session(Some(crate::state::BrokerSession {
        broker_id: "zerodha".into(),
        auth_token: crate::security::Secret::new("t"),
        feed_token: None,
        user_id: "AB1".into(),
        user_name: None,
        authenticated_at: now,
    }));
    t
}

/// At 131000 call writers lose 1000 x 100 lots and put writers 1000 x 100:
/// 200,000 in lots, 2,000,000 in price units (0.2 crore). At 130000 and
/// 132000 it is 400,000 lots, 4,000,000 units. Totalled as raw lots the
/// pain read a tenth of that.
#[tokio::test]
async fn max_pain_weighs_each_mcx_lot_by_its_price_units() {
    let t = goldm();
    let r = max_pain(&t.ctx, "GOLDM", "MCX", "24DEC26").await;
    assert_eq!(r.status, 200, "{}", r.body);
    assert_eq!(r.body["max_pain_strike"], json!(131_000.0));
    assert_eq!(r.body["lot_size"], json!(100));
    let pain: Vec<(f64, f64, f64)> = r.body["pain_data"]
        .as_array()
        .map(|a| {
            a.iter()
                .map(|p| {
                    let f = |k: &str| p[k].as_f64().unwrap_or(f64::NAN);
                    (f("strike"), f("total_pain"), f("total_pain_cr"))
                })
                .collect()
        })
        .unwrap_or_default();
    assert_eq!(
        pain,
        [
            (130_000.0, 4_000_000.0, 0.4),
            (131_000.0, 2_000_000.0, 0.2),
            (132_000.0, 4_000_000.0, 0.4),
        ],
        "{}",
        r.body
    );
}

fn legs(lots: [f64; 2]) -> Vec<Value> {
    vec![json!({"ce": {"lotsize": lots[0]}, "pe": {"lotsize": lots[1]}})]
}

/// Gamma Density's factor (web `calculate_gamma_density` `per_contract`):
/// a GOLDM lot is 10 price units; an MCX underlying the contract table does
/// not know falls back to the first leg's lot size that is not zero; NFO
/// counts units (1), and CDS, whose unit is not established, 1.
#[test]
fn gamma_density_reads_the_units_in_one_count_of_open_interest() {
    let body = json!({"underlying": "GOLDM"});
    let per = density_units_per_oi(&body, &legs([100.0, 100.0]), "MCX", "GOLDM", "24DEC26");
    assert_eq!(per, 10.0);
    let body = json!({"underlying": "PEPPER"});
    let per = density_units_per_oi(&body, &legs([0.0, 25.0]), "MCX", "PEPPER", "24DEC26");
    assert_eq!(per, 25.0);
    let body = json!({"underlying": "NIFTY"});
    let per = density_units_per_oi(&body, &legs([75.0, 75.0]), "NFO", "NIFTY", "29DEC26");
    assert_eq!(per, 1.0);
    let body = json!({"underlying": "USDINR"});
    let per = density_units_per_oi(&body, &legs([1000.0, 1000.0]), "CDS", "USDINR", "29DEC26");
    assert_eq!(per, 1.0);
}
