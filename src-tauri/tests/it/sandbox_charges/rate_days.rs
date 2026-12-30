//! BSE's charges of 1 January 2027 where a trader meets them (web
//! marketcalls/openalgo#2998): a real sandbox fill on either side of
//! midnight, the settings page with its calculator, and one order's
//! charges. Every test names its day, so none depends on today's.

use super::*;

const SENSEX_OPTION: &str = "SENSEX07JAN2785000CE";
const SENSEX50_OPTION: &str = "SENSEX5028JAN2728000CE";

/// The last minute of the old rates and the first of the new, in IST. Both
/// are 31 December on a machine whose clock is in UTC.
const LAST_OF_2026: &str = "2026-12-31 23:59:00";
const FIRST_OF_2027: &str = "2027-01-01 00:01:00";

fn env_at(ist: &str) -> Env {
    let env = Env::at(ist);
    env.charges(true);
    assert_eq!(env.clock.now().date_naive().to_string(), "2026-12-31");
    env
}

/// Web test_gthread_sandbox_charges.py::test_a_bse_fill_pays_the_rate_of_its_ist_day_and_its_underlying
#[tokio::test]
async fn a_bse_fill_pays_the_rate_of_its_ist_day_and_its_underlying() {
    // 0.0325% and 0.0355% of 2,00,000 of premium; 0.00375% and 0.003% of
    // 1,25,000 of shares.
    for (at, sensex, share) in [
        (LAST_OF_2026, "65.00", "4.69"),
        (FIRST_OF_2027, "71.00", "3.75"),
    ] {
        let env = env_at(at);
        let mut paid = Decimal::ZERO;
        for (symbol, exchange, qty, price, product, exchange_charges) in [
            (SENSEX_OPTION, "BFO", 2000, "100", "NRML", sensex),
            // 0.005% of 2,00,000 on either day.
            (SENSEX50_OPTION, "BFO", 2000, "100", "NRML", "10.00"),
            ("RELIANCE", "BSE", 50, "2500", "CNC", share),
        ] {
            let id = fill(&env, symbol, exchange, "BUY", qty, price, product).await;
            let t = trade(&env, &id);
            assert!(t.trade_timestamp.starts_with(&at[..16]), "{symbol} {at}");
            assert_eq!(
                t.charges.exchange_charges,
                d(exchange_charges),
                "{symbol} {at}"
            );
            paid += t.charges.total();
        }
        let f = env.sb.funds_row().await.unwrap().unwrap();
        assert_eq!(f.total_charges, paid, "{at}");
        env.shutdown().await;
    }
}

/// A sandbox left open over the night: the rate follows the clock with no
/// restart, and the trade of the day before keeps what it paid.
#[tokio::test]
async fn the_new_rate_starts_at_midnight_without_a_restart() {
    let env = env_at(LAST_OF_2026);
    // Bought for 2,00,000: brokerage 20, exchange 65.00, SEBI 0.20, stamp
    // duty 6, GST 18% of 85.20 = 15.34.
    let before = fill(&env, SENSEX_OPTION, "BFO", "BUY", 2000, "100", "NRML").await;
    assert_eq!(trade(&env, &before).charges.total(), d("106.54"));
    env.set_time(FIRST_OF_2027);
    // The same with exchange 71.00 and GST 18% of 91.20 = 16.42.
    let after = fill(&env, SENSEX_OPTION, "BFO", "BUY", 2000, "100", "NRML").await;
    assert_eq!(trade(&env, &after).charges.total(), d("113.62"));
    assert_eq!(trade(&env, &before).charges.total(), d("106.54"));
    let f = env.sb.funds_row().await.unwrap().unwrap();
    assert_eq!(f.total_charges, d("220.16"));
    env.shutdown().await;
}

/// Web test_sandbox_charges_api.py::test_the_page_and_its_calculator_use_the_bse_rates_of_the_day
#[tokio::test]
async fn the_page_and_its_calculator_use_the_bse_rates_of_the_day() {
    for (at, as_of, equity, options, exchange_line) in [
        (LAST_OF_2026, "2026-12-30", "0.00375", "0.0325", 325.0),
        (FIRST_OF_2027, "2027-01-01", "0.003", "0.0355", 355.0),
    ] {
        let env = env_at(at);
        let page = env.sb.charge_settings(Market::Indian).await.unwrap();
        assert_rates(&page, as_of, equity, options);
        // The page is sent the plan again after a save and a reset.
        let save = json!({"segments": {"fno_options": {"flat": "15", "percent": "0"}}});
        let (_, saved) = env
            .sb
            .save_charge_settings(save, Market::Indian)
            .await
            .unwrap();
        assert_rates(&saved, as_of, equity, options);
        let reset = env.sb.reset_charge_settings(Market::Indian).await.unwrap();
        assert_rates(&reset, as_of, equity, options);

        let r = env
            .sb
            .estimate_charges(
                json!({"segment": "fno_options", "exchange": "BFO", "buy_price": 500,
                       "sell_price": 500, "quantity": 1000, "flat": "20", "percent": "0"}),
                Market::Indian,
            )
            .await
            .unwrap();
        assert_eq!(r["total"]["exchange_charges"], json!(exchange_line), "{at}");
        env.shutdown().await;
    }
}

fn assert_rates(page: &Value, as_of: &str, equity: &str, options: &str) {
    assert_eq!(page["statutory_as_of"], json!(as_of));
    let rates = |i: usize| page["segments"][i]["statutory"]["exchange_txn"].clone();
    assert_eq!(rates(0), json!({"NSE": "0.00307", "BSE": equity}));
    assert_eq!(rates(1), json!({"NSE": "0.00307", "BSE": equity}));
    assert_eq!(rates(3), json!({"NFO": "0.03553", "BFO": options}));
}

/// Web test_charges_api.py::test_an_exchange_with_no_levy_reports_none_and_the_rate_of_the_day
/// and ::test_a_bse_option_is_charged_by_its_underlying
#[tokio::test]
async fn one_order_is_priced_at_the_rate_of_the_day_and_its_underlying() {
    for (at, share, sensex) in [(LAST_OF_2026, 4.69, 32.5), (FIRST_OF_2027, 3.75, 35.5)] {
        let env = env_at(at);
        for (o, transaction) in [
            (order("SBIN", "BSE", "CNC", "BUY", "50", "2500"), share),
            (
                order(SENSEX_OPTION, "BFO", "NRML", "BUY", "1000", "100"),
                sensex,
            ),
            // 0.005% of 1,00,000 on either day.
            (
                order(SENSEX50_OPTION, "BFO", "NRML", "BUY", "1000", "100"),
                5.0,
            ),
        ] {
            let symbol = o.symbol.clone();
            let r = env.sb.order_charges(o).await.unwrap();
            let other = &r["charges"]["other_charges"];
            assert_eq!(other["transaction"], json!(transaction), "{symbol} {at}");
            assert_eq!(other["ipft"], json!(0.0), "{symbol} {at}");
        }
        env.shutdown().await;
    }
}
