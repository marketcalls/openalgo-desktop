//! The name rules the /trading routes share, written once (web
//! `blueprints/custom_indicators.py`, `blueprints/openscript.py`,
//! `services/openscript_run_config.py`, `services/openscript_deployment.py`).
//!
//! Every name a route accepts off the wire is held to one of these before it
//! touches the disk or the database. None of them can hold a path separator or
//! a dot segment, which is what keeps every file route inside its folder; the
//! file stores check the entry itself as a second layer.

/// `^[A-Za-z0-9][A-Za-z0-9_.-]{0,63}<suffix>$`: the shape of a stored file
/// name (an indicator module or an OpenScript source).
fn file_name(name: &str, suffix: &str) -> bool {
    let Some(stem) = name.strip_suffix(suffix) else {
        return false;
    };
    let bytes = stem.as_bytes();
    if bytes.is_empty() || bytes.len() > 64 || !bytes[0].is_ascii_alphanumeric() {
        return false;
    }
    bytes
        .iter()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-'))
}

/// A custom indicator module: `name.js`.
pub fn is_indicator_name(name: &str) -> bool {
    file_name(name, ".js")
}

/// An OpenScript source: `name.oscript`.
pub fn is_script_name(name: &str) -> bool {
    file_name(name, ".oscript")
}

/// An instrument, an exchange or an interval a run can be started on
/// (web `_RUN_FIELD`: `^[A-Za-z0-9][A-Za-z0-9_.:-]{0,63}$`).
pub fn is_run_field(value: &str) -> bool {
    let b = value.as_bytes();
    !b.is_empty()
        && b.len() <= 64
        && b[0].is_ascii_alphanumeric()
        && b.iter()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'.' | b':' | b'-'))
}

/// An exchange code for `/openscript/instrument` (`^[A-Z][A-Z0-9_]{0,19}$`).
pub fn is_exchange_code(value: &str) -> bool {
    let b = value.as_bytes();
    !b.is_empty()
        && b.len() <= 20
        && b[0].is_ascii_uppercase()
        && b.iter()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || *c == b'_')
}

/// The prefix every deployment id carries.
pub const DEPLOYMENT_PREFIX: &str = "openscript";

/// Whether this could be a deployment id (shape only; whether one by that
/// name exists is the settings store's answer).
pub fn is_deployment_id(value: &str) -> bool {
    let b = value.as_bytes();
    value.starts_with("openscript_")
        && b.len() <= 120
        && b.iter()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'.' | b'-'))
}

/// A script or a deployment of one: what the runner routes accept.
pub fn names_something(value: &str) -> bool {
    is_script_name(value) || is_deployment_id(value)
}

/// The name of a parameter a script can declare (`^[A-Za-z_][A-Za-z0-9_.]{0,63}$`).
pub fn is_input_key(value: &str) -> bool {
    let b = value.as_bytes();
    !b.is_empty()
        && b.len() <= 64
        && (b[0].is_ascii_alphabetic() || b[0] == b'_')
        && b.iter()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'.'))
}

/// Python's `repr()` of a name, for the refusal sentence the web writes
/// (`Invalid script name 'x'`).
pub fn py_repr(text: &str) -> String {
    crate::services::schema::py_repr_str(text)
}

/// The one refusal every OpenScript route answers a bad name with.
pub fn script_name_refusal(given: &str) -> String {
    format!(
        "Invalid script name {}. A name is letters, digits, dot, dash or underscore, and ends in .oscript",
        py_repr(given)
    )
}

/// A name that is not a script name, in the settings store's words.
pub fn not_a_script_name(given: &str) -> String {
    format!(
        "{} is not a script name. A name is letters, digits, dot, dash or underscore, and ends in .oscript",
        py_repr(given)
    )
}

/// The longest symbol an instrument read takes (web `_MAX_SYMBOL_LENGTH`).
pub(crate) const MAX_SYMBOL_LENGTH: usize = 64;

/// Why an instrument read's `?symbol=&exchange=` was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum InstrumentQueryRefusal {
    Symbol,
    Exchange,
}

impl InstrumentQueryRefusal {
    /// The sentence the trader reads (the web's).
    pub(crate) fn message(self) -> &'static str {
        match self {
            Self::Symbol => "Pick a symbol from the search to read its details.",
            Self::Exchange => {
                "Pick the symbol again from the search, so its exchange comes with it."
            }
        }
    }
}

/// The symbol and exchange of an instrument read, held to the one rule
/// `/openscript/instrument` and a device's `/chart-sync/api/instrument`
/// share (web `blueprints/openscript.py`, which `blueprints/chart_sync.py`
/// copies and pins equal): the symbol trimmed, 1 to 64 characters, each
/// printable; the exchange trimmed and upper-cased, an exchange code.
pub(crate) fn instrument_query(
    symbol: Option<&str>,
    exchange: Option<&str>,
) -> Result<(String, String), InstrumentQueryRefusal> {
    let symbol = symbol.unwrap_or("").trim();
    if symbol.is_empty()
        || symbol.chars().count() > MAX_SYMBOL_LENGTH
        || !symbol.chars().all(is_printable)
    {
        return Err(InstrumentQueryRefusal::Symbol);
    }
    let exchange = exchange.unwrap_or("").trim().to_ascii_uppercase();
    if !is_exchange_code(&exchange) {
        return Err(InstrumentQueryRefusal::Exchange);
    }
    Ok((symbol.to_string(), exchange))
}

/// Python's `str.isprintable` for one character, without Unicode's
/// tables: control and format characters, every separator but the ASCII
/// space (the no-break space, the line and paragraph separators),
/// private-use characters and noncharacters are not printable (design
/// review m13). Unassigned code points, which Python refuses too, pass
/// here: a recorded deviation, and such a symbol matches no instrument.
fn is_printable(c: char) -> bool {
    c == ' ' || !(c.is_control() || c.is_whitespace() || is_format(c) || is_private_use(c))
}

/// Unicode's format characters (general category Cf).
fn is_format(c: char) -> bool {
    matches!(
        c as u32,
        0x00AD
            | 0x0600..=0x0605
            | 0x061C
            | 0x06DD
            | 0x070F
            | 0x0890..=0x0891
            | 0x08E2
            | 0x180E
            | 0x200B..=0x200F
            | 0x202A..=0x202E
            | 0x2060..=0x2064
            | 0x2066..=0x206F
            | 0xFEFF
            | 0xFFF9..=0xFFFB
            | 0x110BD
            | 0x110CD
            | 0x13430..=0x1343F
            | 0x1BCA0..=0x1BCA3
            | 0x1D173..=0x1D17A
            | 0xE0001
            | 0xE0020..=0xE007F
    )
}

/// Private-use characters (Co) and noncharacters.
fn is_private_use(c: char) -> bool {
    let n = c as u32;
    matches!(
        n,
        0xE000..=0xF8FF | 0xF0000..=0xFFFFD | 0x100000..=0x10FFFD | 0xFDD0..=0xFDEF
    ) || n & 0xFFFE == 0xFFFE
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Web test/test_chart_sync_instrument_route.py::test_the_exchange_is_read_in_capitals_and_the_symbol_trimmed,
    /// ::test_a_bad_symbol_or_exchange_is_a_json_400 and design review m13
    /// (Python's `isprintable`, which the desktop's `is_control` was short of).
    #[test]
    fn an_instrument_query_is_trimmed_and_held_to_the_webs_rule() {
        let q = |s: Option<&str>, e: Option<&str>| instrument_query(s, e);
        assert_eq!(
            q(Some(" INFY "), Some(" nse ")),
            Ok(("INFY".into(), "NSE".into()))
        );
        assert!(q(Some("M&M"), Some("NSE")).is_ok());
        assert!(q(Some("NIFTY 50"), Some("NSE_INDEX")).is_ok());
        assert!(q(Some("\u{00c9}LAN"), Some("NSE")).is_ok());
        assert!(q(Some(&"X".repeat(64)), Some("NSE")).is_ok());
        for symbol in [
            None,
            Some(""),
            Some("   "),
            Some(&"X".repeat(65)[..]),
            Some("IN\u{0007}FY"),
            Some("IN\u{00a0}FY"),
            Some("IN\u{2028}FY"),
            Some("IN\u{200b}FY"),
            Some("IN\u{202e}FY"),
            Some("IN\u{e000}FY"),
            Some("IN\u{fffe}FY"),
        ] {
            assert_eq!(
                q(symbol, Some("NSE")),
                Err(InstrumentQueryRefusal::Symbol),
                "{:?}",
                symbol
            );
        }
        for exchange in [
            None,
            Some(""),
            Some("nse!"),
            Some("1NSE"),
            Some(&"N".repeat(21)[..]),
        ] {
            assert_eq!(
                q(Some("INFY"), exchange),
                Err(InstrumentQueryRefusal::Exchange),
                "{:?}",
                exchange
            );
        }
        assert_eq!(
            InstrumentQueryRefusal::Symbol.message(),
            "Pick a symbol from the search to read its details."
        );
    }

    #[test]
    fn file_names_are_plain_and_bounded() {
        assert!(is_indicator_name("ema-ribbon.js"));
        assert!(is_indicator_name("a.b_c-d.js"));
        assert!(!is_indicator_name(".hidden.js"));
        assert!(!is_indicator_name("../x.js"));
        assert!(!is_indicator_name("a/b.js"));
        assert!(!is_indicator_name("a\\b.js"));
        assert!(!is_indicator_name("x.mjs"));
        assert!(!is_indicator_name(".js"));
        assert!(is_indicator_name(&format!("{}.js", "a".repeat(64))));
        assert!(!is_indicator_name(&format!("{}.js", "a".repeat(65))));
        assert!(is_script_name("trend.oscript"));
        assert!(!is_script_name("trend.oscript.bak"));
        assert!(!is_script_name("trend.oscript.program.json"));
        assert!(!is_script_name("runner"));
    }

    #[test]
    fn deployment_ids_are_told_from_scripts() {
        assert!(is_deployment_id("openscript_trend_SBIN_NSE_5m_ab12cd"));
        assert!(!is_deployment_id("openscript"));
        assert!(!is_deployment_id("openscript_a/b"));
        assert!(!is_deployment_id("trend.oscript"));
        assert!(names_something("trend.oscript"));
        assert!(names_something("openscript_trend"));
        assert!(!names_something("status"));
    }

    #[test]
    fn run_fields_and_exchanges() {
        assert!(is_run_field("NIFTY24DEC24000CE"));
        assert!(is_run_field("BTC-USD:PERP"));
        assert!(!is_run_field(""));
        assert!(!is_run_field("SBIN NSE"));
        assert!(is_exchange_code("NSE_INDEX"));
        assert!(!is_exchange_code("nse"));
        assert!(!is_exchange_code("1NSE"));
        assert!(is_input_key("fast.length"));
        assert!(!is_input_key("1fast"));
    }

    #[test]
    fn refusal_reads_like_the_web() {
        assert_eq!(
            script_name_refusal("../x"),
            "Invalid script name '../x'. A name is letters, digits, dot, dash or underscore, and ends in .oscript"
        );
    }
}
