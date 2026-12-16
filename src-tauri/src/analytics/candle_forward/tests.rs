//! Web test/test_iv_chart_forward.py, on candles worked by hand: NIFTY
//! flat at 24000 and the 24000 strike, so a pair's ratio times the close
//! is its forward, `24000 + call - put`.

use super::*;
use chrono::TimeZone;
use chrono_tz::Asia::Kolkata;

const STRIKE: f64 = 24000.0;

fn ist(d: u32, h: u32, mi: u32) -> i64 {
    Kolkata
        .with_ymd_and_hms(2026, 10, d, h, mi, 0)
        .single()
        .map(|t| t.timestamp())
        .unwrap_or_default()
}

fn expiry() -> i64 {
    ist(29, 15, 30)
}

fn bar(time: i64, close: f64, volume: f64) -> Bar {
    Bar {
        time,
        close,
        oi: 0.0,
        volume,
    }
}

/// The call and put candles of a pair whose forward is `forward`.
fn pair(time: i64, forward: f64) -> (Bar, Bar) {
    let call = 200.0;
    (
        bar(time, call, 10.0),
        bar(time, call - (forward - STRIKE), 10.0),
    )
}

/// Candles in which neither leg traded: the last close repeated, no volume.
fn quiet(time: i64) -> (Bar, Bar) {
    (bar(time, 200.0, 0.0), bar(time, 140.0, 0.0))
}

fn forwards(candles: &[(Bar, Bar)]) -> BTreeMap<i64, CandleForward> {
    let ce: Vec<Bar> = candles.iter().map(|c| c.0).collect();
    let pe: Vec<Bar> = candles.iter().map(|c| c.1).collect();
    let closes = candles.iter().map(|c| (c.0.time, 24000.0)).collect();
    forwards_by_candle((&ce, &pe), &closes, STRIKE, expiry())
}

fn assert_forward(got: &CandleForward, price: f64, source: CandleForwardSource) {
    assert!(
        (got.price - price).abs() < 1e-6,
        "{} != {}",
        got.price,
        price
    );
    assert_eq!(got.source, source);
}

/// Monday: four pairs on 24090, then three on 24060. The median of all
/// seven is 24090; of the last five, 24060.
fn monday() -> Vec<(Bar, Bar)> {
    let mut candles = vec![quiet(ist(5, 9, 59))];
    for (i, f) in [
        24090.0, 24090.0, 24090.0, 24090.0, 24060.0, 24060.0, 24060.0,
    ]
    .into_iter()
    .enumerate()
    {
        candles.push(pair(ist(5, 10, i as u32), f));
    }
    candles.push(quiet(ist(5, 10, 7)));
    candles
}

#[test]
fn a_candle_whose_legs_both_traded_is_priced_off_its_own_pair() {
    let f = forwards(&monday());
    assert_forward(&f[&ist(5, 10, 0)], 24090.0, CandleForwardSource::AtmPair);
    assert_forward(&f[&ist(5, 10, 6)], 24060.0, CandleForwardSource::AtmPair);
}

#[test]
fn a_quiet_candle_carries_the_median_of_the_last_five_pairs_before_it() {
    let f = forwards(&monday());
    assert_forward(
        &f[&ist(5, 10, 7)],
        24060.0,
        CandleForwardSource::CarriedRatio,
    );
}

#[test]
fn a_session_that_opens_quiet_takes_the_first_pairs_it_sees() {
    let f = forwards(&monday());
    assert_forward(
        &f[&ist(5, 9, 59)],
        24090.0,
        CandleForwardSource::CarriedRatio,
    );
}

#[test]
fn a_session_with_fewer_than_three_pairs_borrows_the_session_before() {
    let mut candles = monday();
    candles.push(pair(ist(6, 10, 0), 24120.0));
    candles.push(pair(ist(6, 10, 1), 24120.0));
    candles.push(quiet(ist(6, 10, 2)));
    let f = forwards(&candles);
    assert_forward(&f[&ist(6, 10, 0)], 24120.0, CandleForwardSource::AtmPair);
    assert_forward(
        &f[&ist(6, 10, 2)],
        24060.0,
        CandleForwardSource::CarriedRatio,
    );
}

#[test]
fn a_first_session_with_no_pair_takes_the_first_pairs_of_the_session_after() {
    let mut candles = vec![quiet(ist(2, 10, 0))];
    candles.extend(monday());
    let f = forwards(&candles);
    assert_forward(
        &f[&ist(2, 10, 0)],
        24090.0,
        CandleForwardSource::CarriedRatio,
    );
}

#[test]
fn with_no_session_of_three_pairs_the_underlying_stands_in() {
    let f = forwards(&[pair(ist(5, 10, 0), 24090.0), quiet(ist(5, 10, 1))]);
    assert_forward(&f[&ist(5, 10, 0)], 24090.0, CandleForwardSource::AtmPair);
    assert_forward(&f[&ist(5, 10, 1)], 24000.0, CandleForwardSource::Underlying);
}

/// One freak put print 800 over puts the pair's forward 3.3% under the
/// index, which the underlying does not vouch for; a leg with no volume
/// held no trade; a leg missing from one side gives no pair.
#[test]
fn only_a_traded_pair_the_underlying_vouches_for_gives_a_forward() {
    let (call, put) = pair(ist(5, 10, 1), 24060.0);
    let candles = [
        pair(ist(5, 10, 0), 23200.0),
        (call, bar(put.time, put.close, 0.0)),
    ];
    let f = forwards(&candles);
    assert_forward(&f[&ist(5, 10, 0)], 24000.0, CandleForwardSource::Underlying);
    assert_forward(&f[&ist(5, 10, 1)], 24000.0, CandleForwardSource::Underlying);

    let ce = [call];
    let closes = [(call.time, 24000.0)].into();
    let f = forwards_by_candle((&ce, &[]), &closes, STRIKE, expiry());
    assert_forward(&f[&call.time], 24000.0, CandleForwardSource::Underlying);
}
