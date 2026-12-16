//! Option-chain analytics: put-call ratio, max pain, gamma exposure, the IV
//! smile's ATM IV and skew, and gamma density with expected-move bands.

use super::black76::{self as b76, Flag};
use super::py_round;
use serde::Serialize;

/// Web `round(pe / ce, 2) if ce > 0 else 0`; `None` is the `0` branch.
pub fn pcr(pe: f64, ce: f64) -> Option<f64> {
    (ce > 0.0).then(|| py_round(pe / ce, 2))
}

/// One strike's open interest.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StrikeOi {
    pub strike: f64,
    pub ce_oi: f64,
    pub pe_oi: f64,
}

/// Writers' loss if the underlying settles at `strike`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct PainRow {
    pub strike: f64,
    pub ce_pain: f64,
    pub pe_pain: f64,
    pub total_pain: f64,
    /// `total_pain` in crores.
    pub total_pain_cr: f64,
}

/// Max pain (web `oi_tracker_service.calculate_max_pain`): for every
/// candidate strike, CE writers lose `(candidate - k) * ce_oi` on strikes
/// below it and PE writers `(k - candidate) * pe_oi` on strikes above. The
/// strike with the least total (rounded, first on ties) is the max-pain
/// strike. `None` when no strike is positive.
pub fn max_pain(chain: &[StrikeOi]) -> Option<(f64, Vec<PainRow>)> {
    let valid: Vec<&StrikeOi> = chain
        .iter()
        .filter(|r| r.strike.is_finite() && r.strike > 0.0)
        .collect();
    if valid.is_empty() {
        return None;
    }
    let rows: Vec<PainRow> = valid
        .iter()
        .map(|c| {
            let (mut ce, mut pe) = (0.0, 0.0);
            for r in &valid {
                if c.strike > r.strike && r.ce_oi > 0.0 {
                    ce += (c.strike - r.strike) * r.ce_oi;
                }
                if c.strike < r.strike && r.pe_oi > 0.0 {
                    pe += (r.strike - c.strike) * r.pe_oi;
                }
            }
            let total = ce + pe;
            PainRow {
                strike: c.strike,
                ce_pain: py_round(ce, 2),
                pe_pain: py_round(pe, 2),
                total_pain: py_round(total, 2),
                total_pain_cr: py_round(total / 10_000_000.0, 2),
            }
        })
        .collect();
    let mut best = &rows[0];
    for r in &rows[1..] {
        if r.total_pain < best.total_pain {
            best = r;
        }
    }
    Some((best.strike, rows))
}

/// One strike of the GEX chain, rounded like the web.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct GexRow {
    pub strike: f64,
    pub ce_oi: f64,
    pub pe_oi: f64,
    pub ce_gamma: f64,
    pub pe_gamma: f64,
    pub ce_gex: f64,
    pub pe_gex: f64,
    pub net_gex: f64,
}

/// GEX = gamma * open interest in price units per side, each side's open
/// interest times the price units one count of it holds (1 on NFO and BFO,
/// `services::oi_units`); net = call - put (web `gex_service.get_gex_data`,
/// openalgo#2768). Gammas arrive as the Greeks service returns them (6
/// decimals).
pub fn gex_row(
    strike: f64,
    (ce_oi, ce_gamma, ce_units): (f64, f64, f64),
    (pe_oi, pe_gamma, pe_units): (f64, f64, f64),
) -> GexRow {
    let ce_gex = ce_gamma * ce_oi * ce_units;
    let pe_gex = pe_gamma * pe_oi * pe_units;
    GexRow {
        strike,
        ce_oi,
        pe_oi,
        ce_gamma: py_round(ce_gamma, 6),
        pe_gamma: py_round(pe_gamma, 6),
        ce_gex: py_round(ce_gex, 2),
        pe_gex: py_round(pe_gex, 2),
        net_gex: py_round(ce_gex - pe_gex, 2),
    }
}

/// Chain totals: (ce OI, pe OI, ce GEX, pe GEX, net GEX), GEX sums of the
/// rounded rows, rounded again.
pub fn gex_totals(rows: &[GexRow]) -> (f64, f64, f64, f64, f64) {
    let sum = |f: fn(&GexRow) -> f64| rows.iter().map(f).sum::<f64>();
    (
        sum(|r| r.ce_oi),
        sum(|r| r.pe_oi),
        py_round(sum(|r| r.ce_gex), 2),
        py_round(sum(|r| r.pe_gex), 2),
        py_round(sum(|r| r.net_gex), 2),
    )
}

/// ATM IV: the mean of call and put IV at the ATM strike, or whichever
/// exists (web `iv_smile_service`).
pub fn atm_iv(ce: Option<f64>, pe: Option<f64>) -> Option<f64> {
    match (ce, pe) {
        (Some(c), Some(p)) => Some(py_round((c + p) / 2.0, 2)),
        (Some(c), None) => Some(c),
        (None, p) => p,
    }
}

/// 25-delta skew proxy: put IV of the strike below ATM nearest to
/// ATM - 5%, minus call IV of the strike above ATM nearest to ATM + 5%.
/// Rows are `(strike, ce_iv, pe_iv)` in chain order; ties keep chain order
/// (Python's stable sort).
/// `(strike, ce_iv, pe_iv)`.
pub type SmileRow = (f64, Option<f64>, Option<f64>);

pub fn skew(rows: &[SmileRow], atm: f64) -> Option<f64> {
    if atm == 0.0 || rows.is_empty() {
        return None;
    }
    let d = atm * 0.05;
    let nearest = |target: f64, pick: &dyn Fn(&SmileRow) -> Option<f64>| {
        let mut order: Vec<&SmileRow> = rows.iter().collect();
        order.sort_by(|a, b| (a.0 - target).abs().total_cmp(&(b.0 - target).abs()));
        order.into_iter().find_map(pick)
    };
    let put = nearest(atm - d, &|r| if r.0 < atm { r.2 } else { None })?;
    let call = nearest(atm + d, &|r| if r.0 > atm { r.1 } else { None })?;
    Some(py_round(put - call, 2))
}

/// Intraday gamma horizon: one calendar day in years.
pub const INTRADAY_T_YEARS: f64 = 1.0 / 365.0;
/// IV used when no strike's IV can be inverted.
pub const FALLBACK_IV: f64 = 0.15;

/// One strike's chain inputs for gamma density.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DensityInput {
    pub strike: f64,
    pub ce_oi: f64,
    pub pe_oi: f64,
    pub ce_ltp: f64,
    pub pe_ltp: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct DensityRow {
    pub strike: f64,
    pub ce_oi: f64,
    pub pe_oi: f64,
    /// Strike IV in percent (2 dp), `None` when neither side inverts.
    pub iv: Option<f64>,
    pub density_intraday: f64,
    pub density_expiry: f64,
}

/// A 1 and 2 sigma expected-move band around spot.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Band {
    pub sigma_move: f64,
    pub one_sigma_low: f64,
    pub one_sigma_high: f64,
    pub two_sigma_low: f64,
    pub two_sigma_high: f64,
}

impl Band {
    pub fn around(spot: f64, sigma: f64) -> Self {
        Band {
            sigma_move: py_round(sigma, 2),
            one_sigma_low: py_round(spot - sigma, 2),
            one_sigma_high: py_round(spot + sigma, 2),
            two_sigma_low: py_round(spot - 2.0 * sigma, 2),
            two_sigma_high: py_round(spot + 2.0 * sigma, 2),
        }
    }
}

/// Where the ATM IV that prices the bands (and every leg without an IV of
/// its own) came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum AtmIvSource {
    /// The ATM strike's own option prices.
    Atm,
    /// The median of the strikes whose prices gave an IV (the ATM strike's
    /// gave none).
    Median,
    /// No price in the chain gave an IV: [`FALLBACK_IV`] is assumed.
    Assumed,
}

#[derive(Debug, Clone, PartialEq)]
pub struct GammaDensity {
    pub rows: Vec<DensityRow>,
    /// Decimal ATM IV actually used.
    pub atm_iv: f64,
    pub atm_iv_source: AtmIvSource,
    /// Legs with open interest whose gamma used the ATM IV because their
    /// own price gave no IV.
    pub estimated_iv_legs: usize,
    pub peak_intraday_strike: Option<f64>,
    pub peak_expiry_strike: Option<f64>,
    pub intraday_band: Band,
    pub expiry_band: Band,
}

/// The volatility of a leg whose IV is not reported (at or above the
/// no-arbitrage bound, or more than the time left can carry): it is worth
/// its intrinsic value, so its gamma is 0 (web `NOT_REPORTED_IV`).
pub const NOT_REPORTED_IV: f64 = 0.0;

/// Web `_safe_iv`: the leg's IV as a decimal, however high (openalgo#2773);
/// [`NOT_REPORTED_IV`] when it is not reported; `None` when it cannot be
/// inverted (the strike then takes the ATM IV).
pub fn safe_iv(price: f64, f: f64, k: f64, r: f64, t: f64, flag: Flag) -> Option<f64> {
    if price <= 0.0 || f <= 0.0 || k <= 0.0 || t <= 0.0 {
        return None;
    }
    if b76::at_or_above_no_arbitrage_bound(price, f, k, r, t, flag) {
        return Some(NOT_REPORTED_IV);
    }
    let iv = b76::implied_volatility(price, f, k, r, t, flag)
        .ok()
        .filter(|iv| iv.is_finite() && *iv > 0.0)?;
    if b76::iv_too_high_for_time_left(iv, t) {
        return Some(NOT_REPORTED_IV);
    }
    Some(iv)
}

/// Web `_safe_gamma`: a finite, non-negative gamma, else 0.
pub fn safe_gamma(f: f64, k: f64, t: f64, r: f64, sigma: f64) -> f64 {
    if sigma <= 0.0 || f <= 0.0 || k <= 0.0 || t <= 0.0 {
        return 0.0;
    }
    let g = b76::gamma(f, k, t, r, sigma);
    if g.is_finite() && g >= 0.0 {
        g
    } else {
        0.0
    }
}

/// Gamma density (web `gamma_density_service.calculate_gamma_density`):
/// per strike, gamma x OI summed over both legs at the intraday and the
/// to-expiry horizon, plus expected-move bands from the ATM IV.
///
/// `forward` prices the options; `spot` centres the bands. `t_years` is 0
/// once the contract has expired. `units_per_oi` is the price units one
/// count of open interest holds (`services::oi_units`, openalgo#2775).
pub fn gamma_density(
    chain: &[DensityInput],
    spot: f64,
    forward: f64,
    atm_strike: Option<f64>,
    t_years: f64,
    r: f64,
    units_per_oi: f64,
) -> GammaDensity {
    let t_intraday = if t_years > 0.0 {
        t_years.min(INTRADAY_T_YEARS)
    } else {
        INTRADAY_T_YEARS
    };
    let priced = implied_legs(chain, forward, atm_strike, t_years, r);
    let (atm_iv, atm_iv_source) = chosen_atm_iv(priced.atm_iv, priced.strike_ivs);
    let estimated_iv_legs = legs_without_own_iv(&priced.legs);
    let horizons = Horizons {
        forward,
        t_expiry: t_years,
        t_intraday,
        r,
        units_per_oi,
    };
    let (rows, peak_intraday_strike, peak_expiry_strike) =
        density_rows(&priced.legs, &horizons, atm_iv);
    let sigma_i = spot * atm_iv * INTRADAY_T_YEARS.sqrt();
    let sigma_e = spot * atm_iv * t_years.max(1e-9).sqrt();
    GammaDensity {
        rows,
        atm_iv,
        atm_iv_source,
        estimated_iv_legs,
        peak_intraday_strike,
        peak_expiry_strike,
        intraday_band: Band::around(spot, sigma_i),
        expiry_band: Band::around(spot, sigma_e),
    }
}

/// One strike with the IV each leg's price implies, if any.
struct ImpliedLeg {
    input: DensityInput,
    ce_iv: Option<f64>,
    pe_iv: Option<f64>,
    /// The mean of the legs that implied one.
    strike_iv: Option<f64>,
}

struct ImpliedChain {
    legs: Vec<ImpliedLeg>,
    /// Every strike IV, for the median when the ATM strike has none.
    strike_ivs: Vec<f64>,
    /// The ATM strike's own IV.
    atm_iv: Option<f64>,
}

/// Each valid strike's legs priced for their IV against `forward`.
fn implied_legs(
    chain: &[DensityInput],
    forward: f64,
    atm_strike: Option<f64>,
    t_years: f64,
    r: f64,
) -> ImpliedChain {
    let mut out = ImpliedChain {
        legs: Vec::new(),
        strike_ivs: Vec::new(),
        atm_iv: None,
    };
    for c in chain {
        if !c.strike.is_finite() || c.strike <= 0.0 {
            continue;
        }
        let ce_iv = safe_iv(c.ce_ltp, forward, c.strike, r, t_years, Flag::Call);
        let pe_iv = safe_iv(c.pe_ltp, forward, c.strike, r, t_years, Flag::Put);
        // A leg whose IV is not reported adds nothing to the strike's IV.
        let sides: Vec<f64> = [ce_iv, pe_iv]
            .into_iter()
            .flatten()
            .filter(|v| *v > 0.0)
            .collect();
        let strike_iv = (!sides.is_empty()).then(|| sides.iter().sum::<f64>() / sides.len() as f64);
        if let Some(v) = strike_iv {
            out.strike_ivs.push(v);
            if atm_strike == Some(c.strike) {
                out.atm_iv = Some(v);
            }
        }
        out.legs.push(ImpliedLeg {
            input: *c,
            ce_iv,
            pe_iv,
            strike_iv,
        });
    }
    out
}

/// The ATM strike's own IV, else the median strike IV, else the assumed
/// fallback, and which of the three it is (TOOLS-15).
fn chosen_atm_iv(atm_iv: Option<f64>, mut strike_ivs: Vec<f64>) -> (f64, AtmIvSource) {
    match atm_iv {
        Some(v) => (v, AtmIvSource::Atm),
        None if !strike_ivs.is_empty() => {
            strike_ivs.sort_by(|a, b| a.total_cmp(b));
            (strike_ivs[strike_ivs.len() / 2], AtmIvSource::Median)
        }
        None => (FALLBACK_IV, AtmIvSource::Assumed),
    }
}

/// Legs with open interest that are priced with the ATM IV because their
/// own price implied none.
fn legs_without_own_iv(legs: &[ImpliedLeg]) -> usize {
    legs.iter()
        .map(|l| {
            usize::from(l.ce_iv.is_none() && l.input.ce_oi > 0.0)
                + usize::from(l.pe_iv.is_none() && l.input.pe_oi > 0.0)
        })
        .sum()
}

/// The pricing inputs shared by every strike.
struct Horizons {
    forward: f64,
    t_expiry: f64,
    t_intraday: f64,
    r: f64,
    units_per_oi: f64,
}

/// Gamma x OI per strike at both horizons, and the strikes where each
/// peaks.
fn density_rows(
    legs: &[ImpliedLeg],
    h: &Horizons,
    atm_iv: f64,
) -> (Vec<DensityRow>, Option<f64>, Option<f64>) {
    let (mut max_i, mut max_e) = (0.0, 0.0);
    let (mut peak_i, mut peak_e) = (None, None);
    let rows = legs
        .iter()
        .map(|l| {
            let k = l.input.strike;
            let ce_sigma = l.ce_iv.unwrap_or(atm_iv);
            let pe_sigma = l.pe_iv.unwrap_or(atm_iv);
            // Black-76 gamma is the same for a call and a put.
            let density = |t: f64| {
                (safe_gamma(h.forward, k, t, h.r, ce_sigma) * l.input.ce_oi
                    + safe_gamma(h.forward, k, t, h.r, pe_sigma) * l.input.pe_oi)
                    * h.units_per_oi
            };
            let (e, i) = (density(h.t_expiry), density(h.t_intraday));
            if e > max_e {
                max_e = e;
                peak_e = Some(k);
            }
            if i > max_i {
                max_i = i;
                peak_i = Some(k);
            }
            DensityRow {
                strike: k,
                ce_oi: l.input.ce_oi,
                pe_oi: l.input.pe_oi,
                iv: l.strike_iv.map(|v| py_round(v * 100.0, 2)),
                density_intraday: i,
                density_expiry: e,
            }
        })
        .collect();
    (rows, peak_i, peak_e)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn oi(strike: f64, ce_oi: f64, pe_oi: f64) -> StrikeOi {
        StrikeOi {
            strike,
            ce_oi,
            pe_oi,
        }
    }

    /// Worked by hand from web `services/oi_tracker_service.py:288-318`.
    /// Strikes 100/110/120, CE OI 10/20/30, PE OI 30/20/10.
    ///   at 100: ce 0;                pe (110-100)*20 + (120-100)*10 = 400
    ///   at 110: ce (110-100)*10=100; pe (120-110)*10 = 100      -> 200
    ///   at 120: ce 20*10 + 10*20=400; pe 0                      -> 400
    #[test]
    fn max_pain_matches_the_hand_computed_web_case() {
        let (k, rows) = max_pain(&[
            oi(100.0, 10.0, 30.0),
            oi(110.0, 20.0, 20.0),
            oi(120.0, 30.0, 10.0),
        ])
        .unwrap();
        assert_eq!(k, 110.0);
        let totals: Vec<f64> = rows.iter().map(|r| r.total_pain).collect();
        assert_eq!(totals, vec![400.0, 200.0, 400.0]);
        assert_eq!(rows[1].ce_pain, 100.0);
        assert_eq!(rows[1].pe_pain, 100.0);
        assert_eq!(rows[0].total_pain_cr, 0.0);
    }

    #[test]
    fn max_pain_ties_go_to_the_first_strike_and_bad_strikes_are_dropped() {
        let (k, rows) =
            max_pain(&[oi(0.0, 5.0, 5.0), oi(100.0, 0.0, 0.0), oi(110.0, 0.0, 0.0)]).unwrap();
        assert_eq!(k, 100.0);
        assert_eq!(rows.len(), 2);
        assert!(max_pain(&[oi(0.0, 1.0, 1.0)]).is_none());
        // Crores: 2.5e7 of pain is 2.5 Cr.
        let (_, rows) = max_pain(&[oi(100.0, 250_000.0, 0.0), oi(200.0, 0.0, 0.0)]).unwrap();
        assert_eq!(rows[1].total_pain_cr, 2.5);
    }

    #[test]
    fn pcr_rounds_and_guards_zero() {
        assert_eq!(pcr(150.0, 100.0), Some(1.5));
        assert_eq!(pcr(2.0, 3.0), Some(0.67));
        assert_eq!(pcr(5.0, 0.0), None);
    }

    /// Web `services/gex_service.py`: gex = gamma * oi * the units one count
    /// of open interest holds (1 on NFO and BFO since openalgo#2768; 75 here
    /// exercises the factor).
    #[test]
    fn gex_rows_and_totals() {
        let a = gex_row(100.0, (1000.0, 0.001089, 75.0), (500.0, 0.001132, 75.0));
        assert_eq!(a.ce_gex, 81.67); // 81.675 is stored just below, as in Python
        assert_eq!(a.pe_gex, 42.45); // 0.001132 * 500 * 75 = 42.45
        assert_eq!(a.net_gex, 39.23); // 81.675 - 42.45 = 39.225
        let b = gex_row(110.0, (0.0, 0.0, 75.0), (200.0, 0.0005, 75.0));
        assert_eq!(b.pe_gex, 7.5);
        let t = gex_totals(&[a, b]);
        assert_eq!(t, (1000.0, 700.0, 81.67, 49.95, 31.73));
    }

    /// Web `services/iv_smile_service.py:126-162`.
    #[test]
    fn smile_atm_iv_and_skew() {
        assert_eq!(atm_iv(Some(15.0), Some(16.01)), Some(15.51));
        assert_eq!(atm_iv(None, Some(16.0)), Some(16.0));
        assert_eq!(atm_iv(None, None), None);
        // ATM 1000: put target 950, call target 1050.
        let rows = [
            (940.0, None, Some(20.0)),
            (950.0, Some(1.0), None), // no put IV: skipped for the put side
            (960.0, None, Some(18.0)),
            (1000.0, Some(15.0), Some(15.0)),
            (1050.0, Some(12.5), None),
            (1060.0, Some(12.0), None),
        ];
        // Nearest to 950 with a put IV below ATM: 940 and 960 tie at 10,
        // chain order keeps 940 first.
        assert_eq!(skew(&rows, 1000.0), Some(7.5));
        assert_eq!(skew(&rows, 0.0), None);
        assert_eq!(skew(&rows[3..], 1000.0), None);
    }

    #[test]
    fn gamma_density_peaks_at_the_money_and_bands_scale_with_time() {
        let f = 22_400.0;
        let t = 3.0 / 365.0;
        let mk = |k: f64| {
            let sigma = 0.18;
            DensityInput {
                strike: k,
                ce_oi: 1000.0,
                pe_oi: 1000.0,
                ce_ltp: b76::price(Flag::Call, f, k, t, 0.0, sigma),
                pe_ltp: b76::price(Flag::Put, f, k, t, 0.0, sigma),
            }
        };
        let chain: Vec<DensityInput> = (0..9).map(|i| mk(22_000.0 + 100.0 * i as f64)).collect();
        let g = gamma_density(&chain, f, f, Some(22_400.0), t, 0.0, 1.0);
        assert_eq!(g.atm_iv_source, AtmIvSource::Atm);
        assert_eq!(g.estimated_iv_legs, 0);
        assert!((g.atm_iv - 0.18).abs() < 1e-6);
        assert_eq!(g.peak_expiry_strike, Some(22_400.0));
        assert_eq!(g.peak_intraday_strike, Some(22_400.0));
        assert_eq!(g.rows[4].iv, Some(18.0));
        // 1-day sigma: 22400 * 0.18 * sqrt(1/365) = 211.0449..
        assert_eq!(g.intraday_band.sigma_move, 211.04);
        assert_eq!(g.intraday_band.one_sigma_low, 22_188.96);
        // to expiry (3 days) is sqrt(3) wider.
        assert_eq!(g.expiry_band.sigma_move, 365.54);
        // Intraday horizon is shorter, so ATM gamma is sharper.
        assert!(g.rows[4].density_intraday > g.rows[4].density_expiry);
    }

    /// TOOLS-15: the result says whether its IV came from the ATM strike,
    /// the median of other strikes, or the 15% assumption, and how many
    /// legs borrowed it. Expected bands worked by hand: spot 100 at 15%,
    /// one day = 100 * 0.15 * sqrt(1/365) = 0.7851; 30 days = 4.3004.
    #[test]
    fn gamma_density_says_where_its_iv_came_from() {
        let t = 30.0 / 365.0;
        let dead = |k: f64| DensityInput {
            strike: k,
            ce_oi: 10.0,
            pe_oi: 10.0,
            ce_ltp: 0.0,
            pe_ltp: 0.0,
        };
        let g = gamma_density(
            &[dead(95.0), dead(100.0)],
            100.0,
            100.0,
            Some(100.0),
            t,
            0.0,
            1.0,
        );
        assert_eq!(g.atm_iv_source, AtmIvSource::Assumed);
        assert_eq!(g.estimated_iv_legs, 4);
        assert_eq!(g.intraday_band.sigma_move, 0.79);
        assert_eq!(g.expiry_band.sigma_move, 4.3);
        assert_eq!(g.expiry_band.two_sigma_low, 91.4);

        // The ATM strike has no price; two others are priced at 20% and 30%.
        let priced = |k: f64, sigma: f64| DensityInput {
            strike: k,
            ce_oi: 10.0,
            pe_oi: 0.0,
            ce_ltp: b76::price(Flag::Call, 100.0, k, t, 0.0, sigma),
            pe_ltp: 0.0,
        };
        let g = gamma_density(
            &[priced(95.0, 0.20), dead(100.0), priced(105.0, 0.30)],
            100.0,
            100.0,
            Some(100.0),
            t,
            0.0,
            1.0,
        );
        assert_eq!(g.atm_iv_source, AtmIvSource::Median);
        // Upper median of [0.20, 0.30], as the web picks it.
        assert!((g.atm_iv - 0.30).abs() < 1e-6, "{}", g.atm_iv);
        // The ATM strike's two legs; the priced strikes' puts hold no OI.
        assert_eq!(g.estimated_iv_legs, 2);
        assert_eq!(serde_json::to_value(AtmIvSource::Median).unwrap(), "median");
    }

    #[test]
    fn gamma_density_falls_back_when_nothing_inverts() {
        let chain = [DensityInput {
            strike: 100.0,
            ce_oi: 10.0,
            pe_oi: 10.0,
            ce_ltp: 0.0,
            pe_ltp: 0.0,
        }];
        let g = gamma_density(&chain, 100.0, 100.0, Some(100.0), 0.0, 0.0, 1.0);
        assert_eq!(g.atm_iv_source, AtmIvSource::Assumed);
        assert_eq!(g.estimated_iv_legs, 2);
        assert_eq!(g.atm_iv, FALLBACK_IV);
        // Expired: the to-expiry gamma is zero, the intraday one is not.
        assert_eq!(g.rows[0].density_expiry, 0.0);
        assert!(g.rows[0].density_intraday > 0.0);
        assert_eq!(g.peak_expiry_strike, None);
        assert_eq!(g.rows[0].iv, None);
    }

    /// Web `_safe_iv` (openalgo#2773): a price at the forward and a stale
    /// price inside the last day read the not-reported IV (gamma 0); a price
    /// two days out at 600 percent is solved, where the old filter dropped
    /// anything above 500 and the strike took the ATM IV.
    #[test]
    fn unreported_ivs_price_no_gamma() {
        let hour = 1.0 / 24.0 / 365.0;
        assert_eq!(
            safe_iv(24_000.0, 24_000.0, 23_000.0, 0.0, hour, Flag::Call),
            Some(0.0)
        );
        let stale = b76::price(Flag::Call, 24_000.0, 24_000.0, hour, 0.0, 6.0);
        assert_eq!(
            safe_iv(stale, 24_000.0, 24_000.0, 0.0, hour, Flag::Call),
            Some(NOT_REPORTED_IV)
        );
        let t = 2.0 / 365.0;
        let far = b76::price(Flag::Call, 24_000.0, 26_400.0, t, 0.0, 6.0);
        let iv = safe_iv(far, 24_000.0, 26_400.0, 0.0, t, Flag::Call).unwrap();
        assert!((iv - 6.0).abs() < 1e-9, "{iv}");
        assert_eq!(safe_iv(0.0, 24_000.0, 24_000.0, 0.0, t, Flag::Call), None);
        // GOLDM open interest in lots, 10 price units a lot: ten times the
        // density of the same count in units.
        let input = DensityInput {
            strike: 100.0,
            ce_oi: 10.0,
            pe_oi: 0.0,
            ce_ltp: 0.0,
            pe_ltp: 0.0,
        };
        let one = gamma_density(&[input], 100.0, 100.0, Some(100.0), t, 0.0, 1.0);
        let ten = gamma_density(&[input], 100.0, 100.0, Some(100.0), t, 0.0, 10.0);
        let ratio = ten.rows[0].density_expiry / one.rows[0].density_expiry;
        assert!((ratio - 10.0).abs() < 1e-9, "{ratio}");
    }
}
