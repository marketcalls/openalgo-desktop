//! Web `test/test_fyers_hsm_index_first_answer.py` (openalgo#2932, first
//! seen live in #2357: a frame of 24 first answers with India VIX fourth
//! lost the 20 after it): Fyers answers a subscribe with one first answer
//! per symbol and packs several into one message. An index's ends with the
//! same part as every other one (two unused bytes, the multiplier, the
//! precision, three strings), so the symbols after an index in the message
//! are read from the right place, and their later updates are not dropped.

use super::*;

const NIFTY: &str = "if|nse_cm|Nifty 50";
const BANKNIFTY: &str = "if|nse_cm|Nifty Bank";
const SBIN: &str = "sf|nse_cm|3045";

fn subscribed() -> HsmFeed {
    let mut f = feed();
    f.subscribe_frames(&[
        sub("NIFTY", "NSE_INDEX", FeedMode::Quote),
        sub("BANKNIFTY", "NSE_INDEX", FeedMode::Quote),
        sub("SBIN", "NSE", FeedMode::Quote),
    ]);
    f
}

/// INDEX_FIELDS: ltp, prev close, feed time, high, low, open.
fn index(id: u16, name: &str, ltp: i32) -> Vec<u8> {
    let fields = [ltp, 2_500_000, NA, 2_520_000, 2_495_050, NA, NA, NA];
    snapshot(id, name, &fields, Some((1, 2)))
}

fn scrip() -> Vec<u8> {
    snapshot(3, SBIN, &[80_150, 7_500], Some((1, 2)))
}

fn prices(f: &mut HsmFeed, records: &[Vec<u8>]) -> Vec<(String, f64)> {
    f.parse(&Message::Binary(data_frame(records)))
        .into_iter()
        .map(|e| match e {
            FeedEvent::Tick(t) => (t.symbol, t.ltp),
            other => panic!("unexpected {:?}", other),
        })
        .collect()
}

fn quote(symbol: &str, ltp: f64) -> (String, f64) {
    (symbol.to_string(), ltp)
}

#[test]
fn the_symbols_after_an_index_in_one_message_get_their_first_prices() {
    let mut f = subscribed();
    let sent = [
        index(1, NIFTY, 2_512_345),
        index(2, BANKNIFTY, 5_400_010),
        scrip(),
    ];
    assert_eq!(
        prices(&mut f, &sent),
        [
            quote("NIFTY", 25123.45),
            quote("BANKNIFTY", 54000.1),
            quote("SBIN", 801.5)
        ]
    );
}

#[test]
fn a_later_update_of_a_symbol_after_an_index_is_published() {
    let mut f = subscribed();
    prices(&mut f, &[index(1, NIFTY, 2_512_345), scrip()]);
    assert_eq!(
        prices(&mut f, &[update(3, &[80_225, 7_575])]),
        [quote("SBIN", 802.25)]
    );
}

/// The exchange token an index's first answer names goes with that price and
/// with every later one, as the web's frames name it since openalgo#2932.
#[test]
fn an_index_keeps_the_exchange_token_its_first_answer_named() {
    let mut f = subscribed();
    let mut token = |record: Vec<u8>| {
        let events = f.parse(&Message::Binary(data_frame(&[record])));
        match events.as_slice() {
            [FeedEvent::Tick(t)] => t.extras.index_token,
            other => panic!("unexpected {:?}", other),
        }
    };
    let whole = index(1, NIFTY, 2_512_345);
    assert_eq!(token(whole.clone()), Some(3045));
    assert_eq!(token(update(1, &[2_512_400])), Some(3045));
    // An answer cut short before it names none, and nothing is made up.
    let cut = whole.len() - "SBIN-EQ".len() - "3045".len() - 2;
    assert_eq!(token(whole[..cut].to_vec()), None);
}

/// A message that ends inside the index's last part still gives its price,
/// and so do the symbols before it.
#[test]
fn an_index_cut_short_after_its_prices_keeps_its_price() {
    let whole = index(1, NIFTY, 2_512_345);
    let prices_end = 4 + NIFTY.len() + 1 + INDEX_FIELDS.len() * 4;
    for kept in prices_end..whole.len() {
        let mut f = subscribed();
        assert_eq!(
            prices(&mut f, &[scrip(), whole[..kept].to_vec()]),
            [quote("SBIN", 801.5), quote("NIFTY", 25123.45)],
            "cut to {} of {} bytes",
            kept,
            whole.len()
        );
    }
}
