//! Master contract (web `database/master_contract_db.py`).
//!
//! Four authenticated CSV downloads, `GET /market/instruments?source=`
//! `equity`, `fno`, `index`, `mcx` (web `SEGMENTS`). Columns are read by
//! header name: `EXCH`, `SEGMENT`, `SECURITY_ID`, `INSTRUMENT_NAME`,
//! `TRADING_SYMBOL`, `LOT_UNITS`, `EXPIRY_DATE`, `STRIKE_PRICE`,
//! `OPTION_TYPE`, `TICK_SIZE`, `SERIES`, `SYMBOL_NAME`.
//!
//! * Venue: index file -> `NSE_INDEX`/`BSE_INDEX` with `EQ` (OpenAlgo has
//!   no INDEX type, QA MC-04); `SEGMENT` `E` -> NSE/BSE `EQ`; `D` or `FNO`
//!   -> NFO/BFO with `FUT`/`CE`/`PE`; `EXCH` `MCX` (or the mcx file) -> MCX
//!   with `FUT`/`CE`/`PE`.
//! * Symbol: equity `TRADING_SYMBOL`; futures `{base}{DDMMMYY}FUT`; options
//!   `{base}{DDMMMYY}{strike}{CE|PE}` where base is `TRADING_SYMBOL` before
//!   the first `-`, or on MCX (whose file spaces it, `CRUDEOIL 18 Dec Fut`)
//!   `SYMBOL_NAME`, else the first word; `name` is that base on a
//!   derivative. An index is its display name (the `SEGMENT` value of that
//!   file) made an OpenAlgo index symbol (`canonical_index_symbol`).
//! * NSE cash symbols are unique: where a share and a debt or warrant row
//!   share one, the row outside the equity series becomes `SYMBOL-SERIES`
//!   (`suffix_shared_nse_series`, QA MC-03).
//! * `TICK_SIZE` is in paise in every file; the master keeps rupees.
//! * `brsymbol` is `TRADING_SYMBOL` (index file: `SEGMENT`), `token` is
//!   `SECURITY_ID`, expiry `DD-MMM-YY`.
//!
//! The web drops a token repeated across files (`drop_duplicates(token)`,
//! first file wins). The desktop keeps every row: a token is unique only
//! per exchange, and with the mcx file last the web drops an MCX contract
//! whose `SECURITY_ID` equals an NSE or index token (a web defect).

use super::{token, Bucket, IndmoneyBroker};
use crate::brokers::common::http::DOWNLOAD_TIMEOUT;
use crate::brokers::common::master_contract::{
    format_expiry, format_strike, parse_broker_expiry, part_missing, split_csv_line, CsvHeader,
};
use crate::brokers::types::*;
use crate::error::Result;
use chrono::NaiveDate;
use std::collections::{HashMap, HashSet};

pub const SOURCES: &[&str] = &["equity", "fno", "index", "mcx"];

/// INDstocks index display names that do not fold to the OpenAlgo symbol
/// (web `INDEX_RENAMES`, docs/prompt/symbol-format.md); every other name is
/// folded by `canonical_index_symbol`.
const INDEX_RENAMES: &[(&str, &str)] = &[
    // NSE_INDEX
    ("NIFTY 50", "NIFTY"),
    ("Nifty Next 50", "NIFTYNXT50"),
    ("Nifty Financial", "FINNIFTY"),
    ("BANK NIFTY", "BANKNIFTY"),
    ("Nifty Midcap Sel", "MIDCPNIFTY"),
    ("India VIX", "INDIAVIX"),
    ("Nifty 100 Liquid 15", "NIFTY100LIQ15"),
    ("Nifty Consumer Durables", "NIFTYCONSRDURBL"),
    ("Nifty India Consumption", "NIFTYCONSUMPTION"),
    ("Nifty LargeMidcap 250", "NIFTYLARGEMID250"),
    ("Nifty MidSmallcap 400", "NIFTYMIDSML400"),
    ("Nifty Midcap Liquid 15", "NIFTYMIDLIQ15"),
    ("Nifty Private Bank", "NIFTYPVTBANK"),
    ("Nifty Services Sector", "NIFTYSERVSECTOR"),
    ("Nifty Small 100", "NIFTYSMLCAP100"),
    ("Nifty Smallcap 250", "NIFTYSMLCAP250"),
    ("Nifty Smallcap 50", "NIFTYSMLCAP50"),
    ("Nifty100 Eq Weig", "NIFTY100EQLWGT"),
    ("Nifty100 Low Volatility 30", "NIFTY100LOWVOL30"),
    ("Nifty100 Quality", "NIFTY100QUALTY30"),
    // BSE_INDEX
    ("S&P BSE SENSEX 50", "SENSEX50"),
    ("S&P BSE SEN. N50", "BSESENSEXNEXT50"),
    ("S&P BSE 100 LargeCap TMC", "BSE100LARGECAPTMCINDEX"),
    ("S&P BSE 150 MidCap", "BSE150MIDCAPINDEX"),
    ("S&P BSE 250 LargeMidCap", "BSE250LARGEMIDCAPINDEX"),
    ("S&P BSE 250 SmallCap", "BSE250SMALLCAPINDEX"),
    ("S&P BSE 400 MidSmallCap", "BSE400MIDSMALLCAPINDEX"),
    ("S&P BSE Bharat 22", "BSEBHARAT22INDEX"),
    ("S&P BSE MidCap Select", "BSEMIDCAPSELECTINDEX"),
    ("S&P BSE SmallCap Select", "BSESMALLCAPSELECTINDEX"),
    ("S&P BSE Fin. Ser", "BSEFINANCIALSERVICES"),
    ("S&P BSE Indus.", "BSEINDUSTRIALS"),
    ("S&P BSE Infra.", "BSEINDIAINFRASTRUCTUREINDEX"),
    ("BSE FMCG Sector", "BSEFASTMOVINGCONSUMERGOODS"),
    ("BSE IT Sector", "BSEINFORMATIONTECHNOLOGY"),
    ("BSE MFG", "BSEINDIAMANUFACTURING"),
    ("BSE Tech", "BSETECK"),
    (
        "DFRGRI Indices",
        "BSEDIVERSIFIEDFINANCIALSREVENUEGROWTHINDEX",
    ),
];

/// The OpenAlgo symbol of an INDstocks index display name (web
/// `canonical_index_symbol`): its `INDEX_RENAMES` entry, else the name
/// without an `S&P ` prefix, upper-cased, keeping letters, digits and `&`
/// (`Nifty Auto` -> `NIFTYAUTO`, `S&P BSE OIL & GAS` -> `BSEOIL&GAS`).
pub(crate) fn canonical_index_symbol(display_name: &str) -> String {
    let name = display_name.trim();
    if let Some((_, to)) = INDEX_RENAMES.iter().find(|(from, _)| *from == name) {
        return (*to).to_string();
    }
    let upper = name.to_uppercase();
    let folded = upper.strip_prefix("S&P ").unwrap_or(&upper);
    folded
        .chars()
        .filter(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || *c == '&')
        .collect()
}

/// NSE series in which a company's own shares (or a trust's units) trade
/// (web `NSE_EQUITY_SERIES`).
const NSE_EQUITY_SERIES: &[&str] = &["EQ", "BE", "BZ", "RR", "IV", "SM", "ST"];

/// Keep NSE cash symbols unique where a share and a debt row share one
/// (web `suffix_shared_nse_series`, QA MC-03). INDstocks lists debentures
/// and warrants under the share's own `TRADING_SYMBOL`, told apart only by
/// `SERIES` (MOTHERSON is the share, EQ, and a debenture, D1): left alone,
/// the symbol resolved to whichever row came first. Where a symbol is held
/// by more than one token, the equity-series row keeps it and every other
/// row with a series becomes `SYMBOL-SERIES`; `brsymbol`, `token` and
/// `name` are unchanged. One token listed twice is not a clash. `series`
/// is each row's `SERIES` column. Returns the number of rows renamed.
pub(crate) fn suffix_shared_nse_series(rows: &mut [SymbolData], series: &[String]) -> usize {
    let cash = |r: &SymbolData| r.exchange == "NSE" && r.instrument_type == "EQ";
    let mut tokens: HashMap<&str, HashSet<&str>> = HashMap::new();
    for r in rows.iter().filter(|r| cash(r)) {
        tokens.entry(&r.symbol).or_default().insert(&r.token);
    }
    let shared: HashSet<String> = tokens
        .into_iter()
        .filter(|(_, t)| t.len() > 1)
        .map(|(s, _)| s.to_string())
        .collect();
    let mut renamed = 0;
    for (r, ser) in rows.iter_mut().zip(series) {
        let ser = ser.trim().to_uppercase();
        if cash(r)
            && shared.contains(&r.symbol)
            && !ser.is_empty()
            && !NSE_EQUITY_SERIES.contains(&ser.as_str())
        {
            r.symbol = format!("{}-{}", r.symbol, ser);
            renamed += 1;
        }
    }
    renamed
}

fn parse_expiry(s: &str) -> Option<NaiveDate> {
    let s = s.trim();
    if s.is_empty() || s == "-1" {
        return None;
    }
    parse_broker_expiry(s).or_else(|| {
        let head = s.split([' ', 'T']).next().unwrap_or(s);
        ["%d/%m/%Y", "%Y/%m/%d", "%d-%m-%Y", "%Y%m%d"]
            .iter()
            .find_map(|f| NaiveDate::parse_from_str(head, f).ok())
    })
}

/// `(exchange, brexchange, instrumenttype)` of a row of the `source` file
/// (web `assign_values`), `None` for rows the web files as `Unknown`.
pub fn assign(
    exch: &str,
    segment: &str,
    instrument: &str,
    option_type: &str,
    source: &str,
) -> Option<(&'static str, &'static str, String)> {
    let opt = if instrument.starts_with("FUT") {
        "FUT"
    } else {
        option_type
    };
    let deriv = || {
        if opt.is_empty() {
            "FUT".to_string()
        } else {
            opt.to_string()
        }
    };
    let is_index = instrument == "INDEX" || source == "index";
    match (exch, segment) {
        ("NSE", _) if is_index => Some(("NSE_INDEX", "NSE", "EQ".into())),
        ("BSE", _) if is_index => Some(("BSE_INDEX", "BSE", "EQ".into())),
        ("NSE", "E") => Some(("NSE", "NSE", "EQ".into())),
        ("BSE", "E") => Some(("BSE", "BSE", "EQ".into())),
        ("NSE", "D") | ("NSE", "FNO") => Some(("NFO", "NSE", deriv())),
        ("BSE", "D") | ("BSE", "FNO") => Some(("BFO", "BSE", deriv())),
        // Every row of the mcx file is an MCX contract, whatever its
        // SEGMENT code.
        _ if exch == "MCX" || source == "mcx" => Some(("MCX", "MCX", deriv())),
        _ => None,
    }
}

/// The underlying root of a derivative row (web `base_symbol`): the fno
/// file hyphenates `TRADING_SYMBOL` (`NIFTY-Dec2026-FUT`), so the part
/// before the first `-`; the mcx file spaces it (`CRUDEOIL 15 Jan 11850
/// PE`) and fills `SYMBOL_NAME` with the root, so MCX reads `SYMBOL_NAME`
/// upper-cased, else the first word.
fn base_symbol(exch: &str, symbol_name: &str, trading_symbol: &str) -> String {
    if exch.eq_ignore_ascii_case("MCX") {
        if !symbol_name.is_empty() {
            return symbol_name.to_uppercase();
        }
        return trading_symbol
            .split_whitespace()
            .next()
            .unwrap_or_default()
            .to_uppercase();
    }
    trading_symbol
        .split('-')
        .next()
        .unwrap_or(trading_symbol)
        .trim()
        .to_string()
}

/// The columns of an instruments CSV row the OpenAlgo symbol is made from.
#[derive(Clone, Copy)]
struct SymbolParts<'a> {
    exch: &'a str,
    instrument: &'a str,
    option_type: &'a str,
    symbol_name: &'a str,
    trading_symbol: &'a str,
    segment: &'a str,
    expiry: &'a str,
    strike: f64,
    /// The row is from the index file.
    index_file: bool,
}

/// web `reformat_symbol`.
fn reformat_symbol(parts: SymbolParts<'_>) -> String {
    let SymbolParts {
        exch,
        instrument,
        option_type,
        symbol_name,
        trading_symbol,
        segment,
        expiry,
        strike,
        index_file,
    } = parts;
    let exp = expiry.replace('-', "").to_ascii_uppercase();
    if instrument == "EQUITY" {
        trading_symbol.to_string()
    } else if instrument == "INDEX" || index_file {
        if index_file && !segment.is_empty() {
            segment.to_string()
        } else if !symbol_name.is_empty() {
            symbol_name.to_string()
        } else {
            trading_symbol.to_string()
        }
    } else if matches!(instrument, "FUTSTK" | "FUTIDX" | "FUTCOM")
        || (instrument.starts_with("FUT") && option_type.is_empty())
    {
        format!(
            "{}{}FUT",
            base_symbol(exch, symbol_name, trading_symbol),
            exp
        )
    } else if matches!(instrument, "OPTSTK" | "OPTIDX" | "OPTFUT")
        || matches!(option_type, "CE" | "PE")
    {
        let k = if strike > 0.0 {
            format_strike(strike)
        } else {
            String::new()
        };
        let base = base_symbol(exch, symbol_name, trading_symbol);
        format!("{}{}{}{}", base, exp, k, option_type)
    } else {
        trading_symbol.to_string()
    }
}

/// Where each column the master reads sits in an instruments CSV, read
/// once from its header.
struct Columns {
    exch: Option<usize>,
    segment: Option<usize>,
    security_id: Option<usize>,
    instrument: Option<usize>,
    trading_symbol: Option<usize>,
    lot_units: Option<usize>,
    expiry: Option<usize>,
    strike: Option<usize>,
    option_type: Option<usize>,
    tick_size: Option<usize>,
    series: Option<usize>,
    symbol_name: Option<usize>,
}

impl Columns {
    fn of(head: &str) -> Self {
        let h = CsvHeader::parse(head);
        Self {
            exch: h.index("EXCH"),
            segment: h.index("SEGMENT"),
            security_id: h.index("SECURITY_ID"),
            instrument: h.index("INSTRUMENT_NAME"),
            trading_symbol: h.index("TRADING_SYMBOL"),
            lot_units: h.index("LOT_UNITS"),
            expiry: h.index("EXPIRY_DATE"),
            strike: h.index("STRIKE_PRICE"),
            option_type: h.index("OPTION_TYPE"),
            tick_size: h.index("TICK_SIZE"),
            series: h.index("SERIES"),
            symbol_name: h.index("SYMBOL_NAME"),
        }
    }
}

/// Parse one instruments CSV (`source` is one of `SOURCES`).
pub fn parse_csv(source: &str, text: &str) -> Vec<SymbolData> {
    let mut lines = text.lines().filter(|l| !l.trim().is_empty());
    let Some(head) = lines.next() else {
        return Vec::new();
    };
    let cols = Columns::of(head);
    let (mut rows, series): (Vec<SymbolData>, Vec<String>) = lines
        .filter_map(|line| parse_row(&cols, &split_csv_line(line), source))
        .unzip();
    let renamed = suffix_shared_nse_series(&mut rows, &series);
    if renamed > 0 {
        tracing::info!(
            "NSE series suffix added to {} rows sharing a share's symbol",
            renamed
        );
    }
    rows
}

/// One instruments row as a master row with its `SERIES`, `None` for a row
/// without a security id or on a venue the web files as `Unknown`.
fn parse_row(cols: &Columns, f: &[String], source: &str) -> Option<(SymbolData, String)> {
    let get = |c: Option<usize>| {
        c.and_then(|i| f.get(i))
            .map(|s| s.trim().to_string())
            .unwrap_or_default()
    };
    let token = {
        let t = get(cols.security_id);
        // pandas reads an integer column; a float-looking id keeps its
        // integer text.
        t.strip_suffix(".0").map(str::to_string).unwrap_or(t)
    };
    if token.is_empty() {
        return None;
    }
    let index_file = source == "index";
    let exch = get(cols.exch);
    let segment = get(cols.segment);
    let instrument = get(cols.instrument);
    let option_type = get(cols.option_type);
    let (exchange, brexchange, itype) = assign(&exch, &segment, &instrument, &option_type, source)?;
    let expiry = parse_expiry(&get(cols.expiry))
        .map(format_expiry)
        .unwrap_or_default();
    let strike: f64 = get(cols.strike).parse().unwrap_or(0.0);
    let strike = if strike.is_finite() { strike } else { 0.0 };
    let trading_symbol = get(cols.trading_symbol);
    let symbol_name = get(cols.symbol_name);
    let mut symbol = reformat_symbol(SymbolParts {
        exch: &exch,
        instrument: &instrument,
        option_type: &option_type,
        symbol_name: &symbol_name,
        trading_symbol: &trading_symbol,
        segment: &segment,
        expiry: &expiry,
        strike,
        index_file,
    });
    if matches!(exchange, "NSE_INDEX" | "BSE_INDEX") {
        symbol = canonical_index_symbol(&symbol);
    }
    // Web `derive_name`: a derivative's underlying root, else the symbol.
    let base = base_symbol(&exch, &symbol_name, &trading_symbol);
    let name = if matches!(itype.as_str(), "CE" | "PE" | "FUT") && !base.is_empty() {
        base
    } else {
        symbol.clone()
    };
    let lot: f64 = get(cols.lot_units).parse().unwrap_or(1.0);
    // Paise in every file (SBIN 5, NIFTY futures 10, CRUDEOIL 100).
    let tick = get(cols.tick_size)
        .parse::<f64>()
        .ok()
        .filter(|t| t.is_finite())
        .map_or(0.05, |t| t / 100.0);
    let row = SymbolData {
        brsymbol: if index_file { segment } else { trading_symbol },
        symbol,
        name,
        exchange: exchange.into(),
        brexchange: brexchange.into(),
        token,
        expiry,
        strike,
        lot_size: if lot.is_finite() { lot as i32 } else { 1 },
        instrument_type: itype,
        tick_size: tick,
    };
    Some((row, get(cols.series)))
}

/// Every source, all or nothing (MC-02, a hardening over the web, which
/// keeps the sources it got): a source that fails or yields no instruments
/// fails the download, naming it, so the stored master is kept rather than
/// replaced by a partial one.
pub async fn download(b: &IndmoneyBroker, auth: &AuthToken) -> Result<Vec<SymbolData>> {
    let tok = token(auth)?;
    let mut rows = Vec::new();
    for src in SOURCES {
        b.pace(Bucket::Data).await?;
        let resp = b
            .http
            .get(b.url("/market/instruments"))
            .query(&[("source", *src)])
            .header("Authorization", tok)
            .timeout(DOWNLOAD_TIMEOUT)
            .send()
            .await;
        let resp = match resp {
            Ok(r) => r,
            Err(e) => {
                tracing::error!(
                    "INDmoney {} instruments download failed: {}",
                    src,
                    if e.is_timeout() {
                        "timed out"
                    } else {
                        "network error"
                    }
                );
                return Err(part_missing("INDmoney", src));
            }
        };
        let status = resp.status().as_u16();
        if status == 401 || status == 403 {
            return Err(super::session_expired());
        }
        if status != 200 {
            tracing::error!(status, "INDmoney {} instruments download refused", src);
            return Err(part_missing("INDmoney", src));
        }
        let text = resp.text().await?;
        let parsed = parse_csv(src, &text);
        tracing::info!("INDmoney {} instruments: {} rows", src, parsed.len());
        if parsed.is_empty() {
            return Err(part_missing("INDmoney", src));
        }
        rows.extend(parsed);
    }
    Ok(rows)
}
