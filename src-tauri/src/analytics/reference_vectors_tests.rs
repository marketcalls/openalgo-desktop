//! The web's math reference vectors (openalgo#2719, `evals/math/data`, copied
//! to `tests/fixtures/math`): Black-76 prices and Greeks, the normal CDF,
//! put-call parity, the chain forward and a priced option chain, each worked
//! from a 60-digit reference rather than from the code under test.

use super::black76::{self as b76, Flag};
use super::chain::{self, StrikeOi};
use super::parity_forward::{chain_forward, StrikePair};
use super::py_round;
use serde_json::Value;

const BLACK76: &str = include_str!("../../tests/fixtures/math/black76.json");
const NORM_CDF: &str = include_str!("../../tests/fixtures/math/norm_cdf.json");
const PARITY: &str = include_str!("../../tests/fixtures/math/parity.json");
const CHAIN_FORWARD: &str = include_str!("../../tests/fixtures/math/chain_forward.json");
const OPTION_CHAIN: &str = include_str!("../../tests/fixtures/math/option_chain.json");

const MINUTES_PER_YEAR: f64 = 525_600.0;

fn json(text: &str) -> Value {
    serde_json::from_str(text).unwrap()
}

fn f(v: &Value, k: &str) -> f64 {
    v[k].as_f64().unwrap_or_else(|| panic!("{k} in {v}"))
}

fn flag(v: &Value) -> Flag {
    if v["flag"] == "c" {
        Flag::Call
    } else {
        Flag::Put
    }
}

/// `got` agrees with `want` to `rel` of its size, or to `abs` near zero.
fn near(what: &str, got: f64, want: f64, rel: f64, abs: f64) {
    assert!(
        (got - want).abs() <= rel * want.abs() + abs,
        "{what}: {got} against {want}"
    );
}

/// Every price and Greek of `black76.json`, and the volatility solved back
/// from the price: the 600 percent vector read 500 before openalgo#2773.
#[test]
fn black76_prices_greeks_and_solved_volatility() {
    let data = json(BLACK76);
    for v in data["vectors"].as_array().unwrap() {
        let id = v["id"].as_str().unwrap();
        let (fw, k, sigma) = (f(v, "forward"), f(v, "strike"), f(v, "sigma"));
        let t = f(v, "minutes") / MINUTES_PER_YEAR;
        let r = f(v, "rate_pct") / 100.0;
        let e = &v["expected"];
        let px = b76::price(flag(v), fw, k, t, r, sigma);
        near(&format!("{id} price"), px, f(e, "price"), 1e-9, 1e-9);
        let g = b76::greeks(flag(v), fw, k, t, r, sigma);
        near(&format!("{id} delta"), g.delta, f(e, "delta"), 1e-9, 1e-12);
        near(&format!("{id} gamma"), g.gamma, f(e, "gamma"), 1e-9, 1e-15);
        near(&format!("{id} theta"), g.theta, f(e, "theta"), 1e-9, 1e-9);
        near(&format!("{id} vega"), g.vega, f(e, "vega"), 1e-9, 1e-9);
        near(&format!("{id} rho"), g.rho, f(e, "rho"), 1e-9, 1e-12);
        let iv = b76::implied_volatility(f(e, "price"), fw, k, r, t, flag(v)).unwrap();
        near(&format!("{id} iv"), iv, sigma, 1e-6, 0.0);
    }
}

#[test]
fn norm_cdf_at_the_reference_points() {
    for p in json(NORM_CDF)["points"].as_array().unwrap() {
        let x = f(p, "x");
        near(
            &format!("cdf({x})"),
            b76::norm_cdf(x),
            f(p, "cdf"),
            1e-12,
            1e-16,
        );
    }
}

/// A call and a put on the same terms differ by the discounted F - K.
#[test]
fn put_call_parity_points() {
    for p in json(PARITY)["points"].as_array().unwrap() {
        let id = p["id"].as_str().unwrap();
        let (fw, k, sigma) = (f(p, "forward"), f(p, "strike"), f(p, "sigma"));
        let t = f(p, "minutes") / MINUTES_PER_YEAR;
        let r = f(p, "rate_pct") / 100.0;
        let call = b76::price(Flag::Call, fw, k, t, r, sigma);
        let put = b76::price(Flag::Put, fw, k, t, r, sigma);
        near(&format!("{id} call"), call, f(p, "call"), 1e-9, 1e-9);
        near(&format!("{id} put"), put, f(p, "put"), 1e-9, 1e-9);
        near(
            &format!("{id} parity"),
            call - put,
            f(p, "discount") * (fw - k),
            1e-9,
            1e-8,
        );
    }
}

/// Chains priced off one forward: a stale ATM pair is outvoted by its
/// neighbours, and a forward far from the underlying is kept.
#[test]
fn chain_forward_scenarios() {
    for s in json(CHAIN_FORWARD)["scenarios"].as_array().unwrap() {
        let id = s["id"].as_str().unwrap();
        let pairs: Vec<StrikePair> = s["rows"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| {
                StrikePair::new(
                    f(r, "strike"),
                    r["ce"]["ltp"].as_f64(),
                    r["pe"]["ltp"].as_f64(),
                )
            })
            .collect();
        let years = f(s, "days") / 365.0;
        let got = chain_forward(&pairs, f(s, "atm_strike"), f(s, "underlying"), years);
        near(id, got.price, f(s, "forward"), 1e-9, 1e-6);
    }
}

/// The priced NIFTY chain: leg prices and gamma off the near expiry's
/// forward, PCR, max pain and the GEX Dashboard's GEX (gamma x open
/// interest in units). The open interest is read back from the call and
/// put GEX, which the reference wrote as gamma x units.
#[test]
fn priced_option_chain() {
    let d = json(OPTION_CHAIN);
    let near_expiry = &d["expiries"]["30DEC26"];
    let (fw, t) = (f(near_expiry, "forward"), f(near_expiry, "days") / 365.0);
    let sigma = f(&d, "sigma_pct") / 100.0;
    let mut oi = Vec::new();
    for s in d["strikes"].as_array().unwrap() {
        let k = f(s, "strike");
        near(
            &format!("{k} ce"),
            b76::price(Flag::Call, fw, k, t, 0.0, sigma),
            f(s, "ce_price"),
            1e-9,
            1e-9,
        );
        near(
            &format!("{k} pe"),
            b76::price(Flag::Put, fw, k, t, 0.0, sigma),
            f(s, "pe_price"),
            1e-9,
            1e-9,
        );
        let gamma = b76::gamma(fw, k, t, 0.0, sigma);
        near(&format!("{k} gamma"), gamma, f(s, "gamma"), 1e-9, 1e-15);
        let (ce_oi, pe_oi) = (
            (f(s, "ce_gex") / gamma).round(),
            (f(s, "pe_gex") / gamma).round(),
        );
        // NIFTY open interest is in units: counted once, never again times
        // the lot (openalgo#2768), so the reference's GEX comes back only
        // through the factor the service takes for an NFO leg.
        let units = crate::services::oi_units::units_per_oi("NFO", 75.0, "NIFTY", None, 1.0);
        let row = chain::gex_row(k, (ce_oi, gamma, units), (pe_oi, gamma, units));
        near(
            &format!("{k} ce_gex"),
            row.ce_gex,
            f(s, "ce_gex"),
            0.0,
            0.005 + 1e-9,
        );
        near(
            &format!("{k} net_gex"),
            row.net_gex,
            f(s, "net_gex"),
            0.0,
            0.01 + 1e-9,
        );
        oi.push(StrikeOi {
            strike: k,
            ce_oi,
            pe_oi,
        });
    }
    let (ce, pe) = oi
        .iter()
        .fold((0.0, 0.0), |(c, p), r| (c + r.ce_oi, p + r.pe_oi));
    assert_eq!(ce, f(&d, "total_ce_oi"));
    assert_eq!(pe, f(&d, "total_pe_oi"));
    assert_eq!(chain::pcr(pe, ce), Some(py_round(f(&d, "pcr_oi"), 2)));
    let (strike, pain) = chain::max_pain(&oi).unwrap();
    assert_eq!(strike, f(&d, "max_pain_strike"));
    for (row, want) in pain.iter().zip(d["pain"].as_array().unwrap()) {
        near("pain", row.total_pain, want.as_f64().unwrap(), 0.0, 0.005);
    }
}
