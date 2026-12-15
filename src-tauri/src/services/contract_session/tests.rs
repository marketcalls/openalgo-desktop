//! Web test/test_contract_session.py: an NFO or BFO index future or option
//! ends at 15:30 on its own expiry day; later expiries, stock contracts and
//! other exchanges keep the calendar's session.

use super::*;
use crate::brokers::common::symbols::tests::row;
use crate::db::sqlite::market_calendar::parse_hhmm;

/// Tuesday 15 December 2026, a NIFTY weekly expiry under the 15:45 close.
fn expiry_day() -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 12, 15).unwrap()
}

fn next_week() -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 12, 22).unwrap()
}

/// The calendar's window from `open` to `close` (`HH:MM`) on the expiry day.
fn calendar(open: &str, close: &str, is_special: bool) -> Option<SessionWindow> {
    let midnight = ist_midnight_ms(expiry_day());
    Some(SessionWindow {
        start_ms: midnight + parse_hhmm(open).unwrap(),
        end_ms: midnight + parse_hhmm(close).unwrap(),
        is_special,
    })
}

fn fo_day() -> Option<SessionWindow> {
    calendar("09:15", "15:45", false)
}

fn terms(underlying: &str, code: &str, expiry: NaiveDate) -> ContractTerms {
    ContractTerms {
        underlying: underlying.into(),
        instrument_type: code.into(),
        expiry: Some(expiry),
    }
}

fn session(exchange: &str, t: &ContractTerms) -> Option<SessionWindow> {
    terms_session_window(fo_day(), exchange, Some(t), expiry_day())
}

#[test]
fn the_expiring_index_option_stops_at_1530_and_is_special() {
    for t in [
        terms("NIFTY", "CE", expiry_day()),
        terms("BANKNIFTY", "PE", expiry_day()),
        terms("NIFTY", "FUT", expiry_day()),
    ] {
        assert_eq!(
            session("NFO", &t),
            calendar("09:15", "15:30", true),
            "{t:?}"
        );
    }
    assert_eq!(
        session("BFO", &terms("SENSEX", "CE", expiry_day())),
        calendar("09:15", "15:30", true)
    );
    // The exchange code is read in any case, as the web's is.
    assert_eq!(
        session("nfo", &terms("NIFTY", "CE", expiry_day())),
        calendar("09:15", "15:30", true)
    );
}

#[test]
fn a_later_expiry_and_a_stock_contract_run_to_the_fo_close() {
    assert_eq!(session("NFO", &terms("NIFTY", "CE", next_week())), fo_day());
    assert_eq!(
        session("NFO", &terms("RELIANCE", "CE", expiry_day())),
        fo_day()
    );
    assert_eq!(
        session("NFO", &terms("RELIANCE", "FUT", expiry_day())),
        fo_day()
    );
    assert_eq!(
        session("BFO", &terms("SENSEX", "PE", next_week())),
        fo_day()
    );
}

#[test]
fn every_index_the_web_lists_is_an_index() {
    for underlying in INDEX_DERIVATIVE_UNDERLYINGS {
        assert!(terms(underlying, "CE", expiry_day()).is_index_derivative());
    }
    // The identity is exact: a stock or an unlisted index is not one.
    for underlying in ["NIFTYIT", "RELIANCE", "M&M", "", "NIFTY50"] {
        assert!(
            !terms(underlying, "CE", expiry_day()).is_index_derivative(),
            "{underlying}"
        );
    }
    assert!(terms(" nifty ", "ce", expiry_day()).is_index_derivative());
}

/// A broker that keeps the exchange's own codes decides by the code.
#[test]
fn the_brokers_own_code_decides_before_the_underlying() {
    assert!(terms("NIFTYIT", "OPTIDX", expiry_day()).is_index_derivative());
    assert!(terms("NIFTYIT", "futidx", expiry_day()).is_index_derivative());
    assert!(!terms("NIFTY", "OPTSTK", expiry_day()).is_index_derivative());
    assert!(!terms("NIFTY", "FUTSTK", expiry_day()).is_index_derivative());
    assert_eq!(
        session("NFO", &terms("NIFTYIT", "OPTIDX", expiry_day())),
        calendar("09:15", "15:30", true)
    );
}

#[test]
fn other_exchanges_keep_the_calendars_session() {
    for exchange in ["MCX", "CDS", "NSE", "BSE", "NCO"] {
        assert_eq!(
            session(exchange, &terms("NIFTY", "FUT", expiry_day())),
            fo_day(),
            "{exchange}"
        );
    }
}

#[test]
fn unknown_terms_answer_with_the_exchanges_session() {
    assert_eq!(
        terms_session_window(fo_day(), "NFO", None, expiry_day()),
        fo_day()
    );
    let no_expiry = ContractTerms {
        underlying: "NIFTY".into(),
        instrument_type: "CE".into(),
        expiry: None,
    };
    assert_eq!(session("NFO", &no_expiry), fo_day());
}

#[test]
fn a_shut_exchange_stays_shut() {
    assert_eq!(
        terms_session_window(
            None,
            "NFO",
            Some(&terms("NIFTY", "CE", expiry_day())),
            expiry_day()
        ),
        None
    );
}

/// The cut-off never lengthens a day: a session already ending earlier keeps
/// its own close (and its own special mark); one that starts at or after
/// 15:30 has nothing left for an expiring index contract.
#[test]
fn the_cutoff_only_shortens_a_session() {
    let nifty = terms("NIFTY", "CE", expiry_day());
    let half_day = calendar("09:15", "14:00", true);
    assert_eq!(
        terms_session_window(half_day, "NFO", Some(&nifty), expiry_day()),
        half_day
    );
    let regular_short = calendar("09:15", "15:00", false);
    assert_eq!(
        terms_session_window(regular_short, "NFO", Some(&nifty), expiry_day()),
        regular_short
    );
    let evening = calendar("18:00", "19:15", true);
    assert_eq!(
        terms_session_window(evening, "NFO", Some(&nifty), expiry_day()),
        None
    );
    let from_1530 = calendar("15:30", "15:45", true);
    assert_eq!(
        terms_session_window(from_1530, "NFO", Some(&nifty), expiry_day()),
        None
    );
}

/// The underlying comes from the canonical symbol, not the `name` column a
/// broker such as Fyers fills with a description.
#[test]
fn terms_are_read_from_the_master_row() {
    let mut r = row("NIFTY15DEC2625000CE", "NIFTY2612225000CE", "NFO", "1");
    r.name = "NIFTY 15 Dec 26 25000 CE".into();
    r.expiry = "15-DEC-26".into();
    r.instrument_type = "OPTIDX".into();
    let t = ContractTerms::from_row(&r);
    assert_eq!(t.underlying, "NIFTY");
    assert_eq!(t.instrument_type, "OPTIDX");
    assert_eq!(t.expiry, Some(expiry_day()));
    assert!(t.is_index_derivative());

    let mut stock = row("RELIANCE29DEC261400CE", "RELIANCE26DEC1400CE", "NFO", "2");
    stock.name = "RELIANCE".into();
    stock.expiry = "29-DEC-26".into();
    stock.instrument_type = "CE".into();
    let t = ContractTerms::from_row(&stock);
    assert_eq!(t.underlying, "RELIANCE");
    assert!(!t.is_index_derivative());

    let mut undated = r.clone();
    undated.expiry = String::new();
    assert_eq!(ContractTerms::from_row(&undated).expiry, None);
}
