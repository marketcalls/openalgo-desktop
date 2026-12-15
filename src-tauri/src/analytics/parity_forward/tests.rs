//! The shared cases of `tests/fixtures/parity_forward/vectors.json` (the
//! web's `test/fixtures/parity_forward`, every forward written out by hand
//! from parity) and the web's boundary tests (`test/test_parity_forward.py`).

use super::*;
use serde_json::Value;

const VECTORS: &str = include_str!("../../../tests/fixtures/parity_forward/vectors.json");

struct Vector {
    name: String,
    atm_strike: f64,
    underlying_ltp: f64,
    years_to_expiry: f64,
    pairs: Vec<StrikePair>,
    forward: Option<f64>,
    source: String,
}

fn vectors() -> Vec<Vector> {
    let doc: Value = serde_json::from_str(VECTORS).unwrap();
    let f = |v: &Value, k: &str| v[k].as_f64().unwrap();
    doc["vectors"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| Vector {
            name: v["name"].as_str().unwrap().to_string(),
            atm_strike: f(v, "atm_strike"),
            underlying_ltp: f(v, "underlying_ltp"),
            years_to_expiry: f(v, "years_to_expiry"),
            pairs: v["pairs"]
                .as_array()
                .unwrap()
                .iter()
                .map(|p| StrikePair {
                    strike: p[0].as_f64().unwrap(),
                    call: p[1].as_f64().unwrap(),
                    put: p[2].as_f64().unwrap(),
                })
                .collect(),
            forward: v["forward"].as_f64(),
            source: v["source"].as_str().unwrap().to_string(),
        })
        .collect()
}

fn named(name: &str) -> Vector {
    vectors()
        .into_iter()
        .find(|v| v.name == name)
        .unwrap_or_else(|| panic!("no case named {name:?}"))
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1e-6 * b.abs().max(1.0)
}

#[test]
fn the_shared_cases_are_all_read() {
    let v = vectors();
    assert_eq!(v.len(), 44);
    let mut sources: Vec<&str> = v.iter().map(|c| c.source.as_str()).collect();
    sources.sort_unstable();
    sources.dedup();
    assert_eq!(
        sources,
        [
            "atm_pair",
            "atm_pair_unconfirmed",
            "strikes_around_atm",
            "underlying"
        ]
    );
}

#[test]
fn checked_forward_answers_every_shared_case() {
    let mut wrong = Vec::new();
    for v in vectors() {
        let got = checked_forward(&v.pairs, v.atm_strike, v.underlying_ltp, v.years_to_expiry);
        let ok = match (v.forward, got) {
            (None, None) => true,
            (Some(want), Some(c)) => close(c.price, want) && c.source.as_str() == v.source,
            _ => false,
        };
        if !ok {
            wrong.push(format!(
                "{}: want {:?} {}, got {:?}",
                v.name, v.forward, v.source, got
            ));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn a_chain_is_priced_off_the_checked_forward_or_the_underlying() {
    for v in vectors() {
        let want = v.forward.unwrap_or(v.underlying_ltp);
        let got = chain_forward(&v.pairs, v.atm_strike, v.underlying_ltp, v.years_to_expiry);
        assert!(close(got.price, want), "{}: {:?}", v.name, got);
        assert_eq!(got.source.as_str(), v.source, "{}", v.name);
    }
    assert_eq!(
        chain_forward(&[], 24000.0, 24000.0, 0.0),
        CheckedForward {
            price: 24000.0,
            source: ForwardSource::Underlying
        }
    );
}

#[test]
fn with_no_time_left_no_carry_is_allowed() {
    // A year out 25320 over 24000 is carry; with no time to go by it is
    // 5.5% unexplained.
    let v = named("a year of carry on a lone ATM pair is not an error");
    let none = chain_forward(&v.pairs, 24000.0, 24000.0, 0.0);
    assert_eq!(
        (none.price, none.source),
        (25320.0, ForwardSource::AtmPairUnconfirmed)
    );
    let year = chain_forward(&v.pairs, 24000.0, 24000.0, 1.0);
    assert_eq!((year.price, year.source), (25320.0, ForwardSource::AtmPair));
    // Three stale strikes on 24687 around an ATM pair on 25320: carry a
    // year out, outvoted with none.
    let v = named("stale strikes do not outvote an ATM pair a year of carry explains");
    assert_eq!(
        chain_forward(&v.pairs, 24000.0, 24000.0, 1.0).price,
        25320.0
    );
    assert_eq!(
        chain_forward(&v.pairs, 24000.0, 24000.0, 0.0).price,
        24687.0
    );
}

fn lone_pair(forward: f64) -> StrikePair {
    StrikePair {
        strike: 20000.0,
        call: forward - 20000.0 + 2000.0,
        put: 2000.0,
    }
}

fn answer(pairs: &[StrikePair], years: f64) -> Option<(f64, &'static str)> {
    checked_forward(pairs, 20000.0, 20000.0, years).map(|c| (c.price, c.source.as_str()))
}

/// 2% of 20000 is 400 points either side, and half a year of carry at
/// 10% is 1000 more above the underlying, none below it.
#[test]
fn the_underlying_vouches_for_2_percent_either_side_and_for_carry_above_it_only() {
    for (years, forward, source) in [
        (0.0, 20390.0, "atm_pair"),
        (0.0, 19610.0, "atm_pair"),
        (0.0, 20410.0, "atm_pair_unconfirmed"),
        (0.0, 19590.0, "atm_pair_unconfirmed"),
        (0.5, 21390.0, "atm_pair"),
        (0.5, 21410.0, "atm_pair_unconfirmed"),
        (0.5, 19610.0, "atm_pair"),
        (0.5, 19590.0, "atm_pair_unconfirmed"),
        (0.5, 18610.0, "atm_pair_unconfirmed"),
        // A time left below zero allows no carry, and takes nothing off the 2%.
        (-1.0, 20390.0, "atm_pair"),
        (-1.0, 19610.0, "atm_pair"),
    ] {
        assert_eq!(
            answer(&[lone_pair(forward)], years),
            Some((forward, source)),
            "{years} {forward}"
        );
    }
}

/// The ATM pair says 21000, 5% over the underlying. 2% of 21000 is 420
/// points.
#[test]
fn a_strike_within_2_percent_of_the_atm_forward_agrees_with_it() {
    for (neighbour, source) in [
        (20590.0, "atm_pair"),
        (21410.0, "atm_pair"),
        (20570.0, "atm_pair_unconfirmed"),
        (21430.0, "atm_pair_unconfirmed"),
    ] {
        let rows = [
            lone_pair(21000.0),
            StrikePair {
                strike: 20100.0,
                call: neighbour - 20100.0 + 300.0,
                put: 300.0,
            },
        ];
        assert_eq!(answer(&rows, 0.0), Some((21000.0, source)), "{neighbour}");
    }
}

/// Two strikes vote against an ATM pair on 21000. The lower says 20000,
/// and 2% of that is 400 points: a second within it makes a majority of
/// the three priced pairs, one outside it does not.
#[test]
fn strikes_outvote_the_atm_pair_only_when_within_2_percent_of_each_other() {
    for (second, forward, source) in [
        (20390.0, 20195.0, "strikes_around_atm"),
        (20410.0, 21000.0, "atm_pair_unconfirmed"),
    ] {
        let rows = [
            StrikePair {
                strike: 19900.0,
                call: 400.0,
                put: 300.0,
            },
            lone_pair(21000.0),
            StrikePair {
                strike: 20100.0,
                call: second - 20100.0 + 300.0,
                put: 300.0,
            },
        ];
        assert_eq!(answer(&rows, 0.0), Some((forward, source)), "{second}");
    }
}

fn unpriced_atm_between(lower: f64, upper: f64) -> [StrikePair; 3] {
    [
        StrikePair {
            strike: 19900.0,
            call: lower - 19900.0 + 1000.0,
            put: 1000.0,
        },
        StrikePair {
            strike: 20000.0,
            call: 250.0,
            put: 0.0,
        },
        StrikePair {
            strike: 20100.0,
            call: upper - 20100.0 + 1000.0,
            put: 1000.0,
        },
    ]
}

#[test]
fn strikes_stand_in_for_an_unpriced_atm_pair_only_when_within_2_percent_of_each_other() {
    assert_eq!(
        answer(&unpriced_atm_between(20000.0, 20390.0), 0.0),
        Some((20195.0, "strikes_around_atm"))
    );
    assert_eq!(answer(&unpriced_atm_between(20000.0, 20410.0), 0.0), None);
}

/// Two strikes that agree may both be old: 2% of 20000 either side, carry
/// above it only.
#[test]
fn strikes_standing_in_for_an_unpriced_atm_pair_are_held_to_the_underlying_as_an_atm_pair_is() {
    for (years, both_say, stands_in) in [
        (0.0, 20390.0, true),
        (0.0, 19610.0, true),
        (0.0, 20410.0, false),
        (0.0, 19590.0, false),
        (0.5, 21390.0, true),
        (0.5, 21410.0, false),
        (0.5, 19610.0, true),
        (0.5, 19590.0, false),
        (-1.0, 20390.0, true),
        (-1.0, 19610.0, true),
    ] {
        let want = stands_in.then_some((both_say, "strikes_around_atm"));
        assert_eq!(
            answer(&unpriced_atm_between(both_say, both_say), years),
            want,
            "{years} {both_say}"
        );
    }
}

/// 19750 is 1.25% under the ATM strike of 20000 and 2.7% under an
/// underlying of 20300.
#[test]
fn the_allowance_is_measured_from_the_underlying_not_from_the_atm_strike() {
    let lone = checked_forward(&[lone_pair(19750.0)], 20000.0, 20300.0, 0.0);
    assert_eq!(
        lone.map(|c| (c.price, c.source)),
        Some((19750.0, ForwardSource::AtmPairUnconfirmed))
    );
    assert_eq!(
        checked_forward(
            &unpriced_atm_between(19750.0, 19750.0),
            20000.0,
            20300.0,
            0.0
        ),
        None
    );
}

#[test]
fn a_missing_or_unusable_price_is_unpriced() {
    assert_eq!(StrikePair::new(100.0, Some(5.0), None).forward(), None);
    assert_eq!(
        StrikePair::new(100.0, Some(5.0), Some(-1.0)).forward(),
        None
    );
    assert_eq!(
        StrikePair::new(100.0, Some(f64::NAN), Some(2.0)).forward(),
        None
    );
    assert_eq!(
        StrikePair::new(100.0, Some(5.0), Some(2.0)).forward(),
        Some(103.0)
    );
    assert_eq!(median(&[3.0, 1.0, 2.0]), 2.0);
    assert_eq!(median(&[4.0, 1.0, 2.0, 3.0]), 2.5);
}

#[test]
fn the_source_serialises_as_the_web_spells_it() {
    for s in [
        ForwardSource::AtmPair,
        ForwardSource::AtmPairUnconfirmed,
        ForwardSource::StrikesAroundAtm,
        ForwardSource::Underlying,
    ] {
        assert_eq!(serde_json::to_value(s).unwrap(), s.as_str());
    }
}
