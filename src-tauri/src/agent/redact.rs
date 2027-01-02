//! Secrets out of anything the Agent shows, stores or logs (the web's
//! `services/agent/safety/audit.py:redact`).
//!
//! Walks a value, replacing the value of any key whose name looks like a
//! credential and any string that looks like a key, and caps depth, list
//! length and string length. Used on tool arguments and results before
//! they reach a frame, an audit row or the log. A text is read for what it
//! names a secret too ([`named`]).

pub(in crate::agent) mod named;
pub(in crate::agent) mod names;
pub(in crate::agent) mod written;

use regex::Regex;
use serde_json::{Map, Value};
use std::sync::LazyLock;

/// What a removed value reads as.
pub const REDACTED: &str = "[redacted]";

const MAX_STRING: usize = 2000;
const MAX_ITEMS: usize = 200;
const MAX_DEPTH: usize = 6;

/// Substrings of a lower-cased key that mark a credential.
const SECRET_KEY_MARKERS: &[&str] = &[
    "api_key",
    "apikey",
    "api-key",
    "secret",
    "token",
    "password",
    "passwd",
    "pwd",
    "credential",
    "authorization",
    "auth_token",
    "cookie",
    "pepper",
    "private",
    "passphrase",
    "passcode",
    "totp",
    "jkey",
    "mpin",
];

/// Names that contain a marker but are not secrets (token counts, an
/// instrument's token).
const SAFE_KEY_NAMES: &[&str] = &[
    "max_tokens",
    "min_tokens",
    "num_tokens",
    "n_tokens",
    "token_count",
    "total_tokens",
    "input_tokens",
    "output_tokens",
    "prompt_tokens",
    "completion_tokens",
    "reasoning_tokens",
    "cached_tokens",
    "tokens_used",
    "symboltoken",
    "symbol_token",
    "instrument_token",
    "exchange_token",
    "brtoken",
];

/// Value shapes that are secrets whatever they are called: a provider key,
/// a bearer token, a JWT (a broker's access token is often one), a long
/// pure-hex string (every generated key here), and the published prefixes of
/// the common services' keys, as the web lists them: AWS (`AKIA`, `ASIA`),
/// Slack (`xox?-`), Google (`AIza`), GitLab (`glpat-`), GitHub (`ghp_` and
/// kin, `github_pat_`), Stripe (`sk_live_`), with the tokens of a Telegram
/// bot, which its address carries, a Slack app (`xapp-`) and a Discord bot, and
/// the address of an automation (`oaar_`). A share is spared: `ASIANPAINT28MAR26FUT` has the
/// length and the letters of an `ASIA` key, so one starting `ASIANP` is not
/// read as a key (the web hides that symbol).
static SECRET_VALUES: LazyLock<Vec<Regex>> = LazyLock::new(|| {
    [
        r"\bsk-[A-Za-z0-9_\-]{16,}",
        r"(?i)\bBearer\s+[A-Za-z0-9._~+/\-]{16,}=*",
        r"\beyJ[A-Za-z0-9_\-]{4,}\.[A-Za-z0-9_\-]{4,}\.[A-Za-z0-9_\-]*",
        r"\b[A-Za-z0-9_\-]{16,}\.[A-Za-z0-9_\-]{16,}\.[A-Za-z0-9_\-]{16,}",
        r"(?i)\b[0-9a-f]{32,}\b",
        r"\bAKIA[0-9A-Z]{16}\b",
        r"\bASIA(?:[0-9A-MO-Z][0-9A-Z]|N[0-9A-OQ-Z])[0-9A-Z]{14}\b",
        r"\bxox[abposr]-[A-Za-z0-9\-]{10,}",
        r"\bxapp-[A-Za-z0-9\-]{10,}",
        r"\bsk_(?:live|test)_[A-Za-z0-9]{16,}",
        r"\bAIza[0-9A-Za-z_\-]{35}",
        r"\bglpat-[A-Za-z0-9_\-]{20,}",
        r"\bgh[pousr]_[A-Za-z0-9]{20,}",
        r"\bgithub_pat_[A-Za-z0-9_]{20,}",
        r"\boaar_[A-Za-z0-9_\-]{16,}",
        r"[0-9]{8,10}:[A-Za-z0-9_\-]{34,}",
        r"\b[A-Za-z0-9_\-]{23,28}\.[A-Za-z0-9_\-]{6,7}\.[A-Za-z0-9_\-]{27,40}",
    ]
    .iter()
    .filter_map(|p| Regex::new(p).ok())
    .collect()
});

/// The fewest characters a run needs to be read as a key.
const LONG_RUN_CHARS: usize = 40;

/// A run of base64 or base64url characters long enough to be a key.
static LONG_RUN: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"[A-Za-z0-9+/_\-]{40,}={0,2}").ok());

/// A long run that mixes upper case, lower case and digits is random key
/// material, not a word, a symbol or a number.
fn looks_random(run: &str) -> bool {
    run.chars().any(|c| c.is_ascii_uppercase())
        && run.chars().any(|c| c.is_ascii_lowercase())
        && run.chars().any(|c| c.is_ascii_digit())
}

/// Whether a key's value must not be shown or stored. A bare `token` is
/// judged by its value ([`redact_token`]): it names an instrument as often
/// as a credential.
pub fn is_secret_key(key: &str) -> bool {
    let lowered = key.trim().to_lowercase();
    if SAFE_KEY_NAMES.contains(&lowered.as_str()) {
        return false;
    }
    SECRET_KEY_MARKERS.iter().any(|m| lowered.contains(m))
}

/// The longest instrument token kept under a bare `token` key.
const MAX_INSTRUMENT_TOKEN_DIGITS: usize = 12;

/// A run of digits short enough for an instrument token.
fn is_short_digits(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= MAX_INSTRUMENT_TOKEN_DIGITS
        && text.chars().all(|c| c.is_ascii_digit())
}

/// A bare `token` or `tokens` field: kept only when it is an instrument's
/// (`is_instruments`, or a short whole number); anything else is treated as
/// the credential it may be (security review, 2026-10-27: the web safelisted
/// the name and let a broker auth token through).
fn redact_token(value: &Value, is_instruments: &dyn Fn(&str) -> bool) -> Value {
    match value {
        Value::Number(n) if n.is_u64() && is_short_digits(&n.to_string()) => value.clone(),
        Value::String(s) if is_instruments(s.trim()) => value.clone(),
        Value::Array(items) => {
            let items = items.iter().take(MAX_ITEMS);
            Value::Array(items.map(|v| redact_token(v, is_instruments)).collect())
        }
        Value::Null => Value::Null,
        _ => Value::String(REDACTED.into()),
    }
}

/// Whether a `token` field's text is an instrument's (the web's
/// `_hidden_token`): a long number or a symbol only beside the instrument's
/// own symbol or exchange.
fn is_instrument_token(text: &str, fields: &Map<String, Value>) -> bool {
    (is_short_digits(text) && text.len() < names::SHORTEST)
        || named::is_an_instruments(text, || {
            fields.keys().any(|k| named::names_an_instrument(k))
        })
}

/// The fewest separate numbers in a name that make it a random key: of
/// random keys of 43 letters and digits nine in ten have as many, and a name
/// as long, `BankNiftyStraddlePremiumAt0920Hours`, seldom more than two.
const NUMBERS_IN_A_RANDOM_NAME: usize = 4;

/// The fewest characters of a key between two of its `-` and `_`.
const UNBROKEN_CHARS: usize = 16;

/// Whether `text` holds a key of a shape that is known, such as a service's
/// own prefix. Narrower than [`redact_secrets`], as [`holds_random_run`] is,
/// because a workflow that holds one is not saved: dotted names are not keys.
pub fn holds_known_key(text: &str) -> bool {
    let has_digit = |t: &str| t.contains(|c: char| c.is_ascii_digit());
    SECRET_VALUES.iter().any(|p| {
        p.find_iter(text)
            .any(|key| !key.as_str().contains('.') || has_digit(key.as_str()))
    })
}

/// Whether `text` holds a long run of random characters. Words joined into a
/// long name (`ORB_Nifty_Breakout_15min_v2_2026`) and an address's path are
/// none.
pub fn holds_random_run(text: &str) -> bool {
    holds_random_run_of(text, 1)
}

/// [`holds_random_run`] for what stands where a name should, as between the
/// braces of a placeholder: a long name in mixed letters holds a number too.
pub fn is_random_name(name: &str) -> bool {
    holds_random_run_of(name, NUMBERS_IN_A_RANDOM_NAME)
}

/// Whether `text` holds a long random run of at least `numbers` numbers.
fn holds_random_run_of(text: &str, numbers: usize) -> bool {
    let separate_numbers = |run: &str| {
        run.split(|c: char| !c.is_ascii_digit())
            .filter(|digits| !digits.is_empty())
            .count()
    };
    let random = |run: &str| {
        run.len() >= LONG_RUN_CHARS
            && separate_numbers(run) >= numbers
            && run.chars().filter(char::is_ascii_digit).count() >= 3
            && run
                .split(['-', '_'])
                .any(|part| part.len() >= UNBROKEN_CHARS && looks_random(part))
    };
    text.split_whitespace().any(|word| {
        // A slash is base64's too, but parts an address's path.
        let slash = !word.contains("://");
        word.split(|c: char| {
            !(c.is_ascii_alphanumeric() || matches!(c, '+' | '_' | '-') || (slash && c == '/'))
        })
        .any(random)
    })
}

/// Remove secret-shaped substrings and cap the length.
pub fn redact_text(value: &str) -> String {
    let text = redact_secrets(value);
    let chars = text.chars().count();
    if chars > MAX_STRING {
        let head: String = text.chars().take(MAX_STRING).collect();
        return format!("{}... [truncated, {} characters]", head, chars);
    }
    text
}

/// Remove secret-shaped substrings, the whole text kept (the external data
/// taint boundary reads every word of the trader's message).
pub fn redact_secrets(value: &str) -> String {
    let mut text = value.to_string();
    for pattern in SECRET_VALUES.iter() {
        text = pattern.replace_all(&text, REDACTED).into_owned();
    }
    text = named::hide(&text);
    if let Some(re) = LONG_RUN.as_ref() {
        text = re
            .replace_all(&text, |c: &regex::Captures<'_>| {
                let run = c.get(0).map(|m| m.as_str()).unwrap_or("");
                if looks_random(run) {
                    REDACTED.to_string()
                } else {
                    run.to_string()
                }
            })
            .into_owned();
    }
    text
}

/// A copy of `value` with every secret removed and every size bounded.
pub fn redact(value: &Value) -> Value {
    walk(value, 0, Sizes::Bounded)
}

/// [`redact`] for an argument mapping.
pub fn redact_map(args: &Map<String, Value>) -> Map<String, Value> {
    match walk(&Value::Object(args.clone()), 0, Sizes::Bounded) {
        Value::Object(m) => m,
        _ => Map::new(),
    }
}

/// A copy of `value` with every secret removed and nothing else left out, for
/// a program that reads it whole: what a connector's own page in the chat is
/// given ([`crate::agent::apps`]). Its caller bounds it.
pub fn mask(value: &Value) -> Value {
    walk(value, 0, Sizes::AsTheyAre)
}

/// Whether what is left of a value is cut to a size for reading.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Sizes {
    Bounded,
    AsTheyAre,
}

fn walk(value: &Value, depth: usize, sizes: Sizes) -> Value {
    let bounded = sizes == Sizes::Bounded;
    if bounded && depth > MAX_DEPTH {
        return Value::String("[nested too deeply]".into());
    }
    match value {
        Value::Null | Value::Bool(_) | Value::Number(_) => value.clone(),
        Value::String(s) if bounded => Value::String(redact_text(s)),
        Value::String(s) => Value::String(redact_secrets(s)),
        Value::Object(map) => Value::Object(
            map.iter()
                .map(|(k, v)| {
                    let bare = k.trim().to_lowercase();
                    let v = if bare == "token" {
                        redact_token(v, &|text| is_instrument_token(text, map))
                    } else if bare == "tokens" {
                        redact_token(v, &is_short_digits)
                    } else if is_secret_key(k) {
                        Value::String(REDACTED.into())
                    } else {
                        walk(v, depth + 1, sizes)
                    };
                    (k.clone(), v)
                })
                .collect(),
        ),
        Value::Array(items) => {
            let most = if bounded { MAX_ITEMS } else { items.len() };
            let mut out: Vec<Value> = items
                .iter()
                .take(most)
                .map(|v| walk(v, depth + 1, sizes))
                .collect();
            if items.len() > most {
                out.push(Value::String(format!(
                    "... [{} more items]",
                    items.len() - most
                )));
            }
            Value::Array(out)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn credential_keys_and_shapes_are_removed() {
        let v = json!({
            "apikey": "abc",
            "X-API-KEY": "abc",
            "broker_secret": "s",
            "max_tokens": 5,
            "symboltoken": "3045",
            "note": "use sk-ABCDEFGHIJKLMNOPQRST now",
            "auth": "Bearer abcdefghijklmnopqrstu",
            "hex": "0123456789abcdef0123456789abcdef",
        });
        let r = redact(&v);
        assert_eq!(r["apikey"], REDACTED);
        assert_eq!(r["X-API-KEY"], REDACTED);
        assert_eq!(r["broker_secret"], REDACTED);
        assert_eq!(r["max_tokens"], 5);
        assert_eq!(r["symboltoken"], "3045");
        assert_eq!(r["note"], "use [redacted] now");
        assert_eq!(r["auth"], REDACTED);
        assert_eq!(r["hex"], REDACTED);
    }

    /// A page of a connector's reads all of it: only the secrets go.
    #[test]
    fn a_mask_hides_the_same_secrets_and_cuts_nothing() {
        let mut deep = json!({"apikey": "abc", "last": 1});
        for _ in 0..MAX_DEPTH + 4 {
            deep = json!({ "in": deep });
        }
        let long = "word ".repeat(MAX_STRING);
        let many: Vec<usize> = (0..MAX_ITEMS + 50).collect();
        let value = json!({
            "deep": deep, "long": long, "many": many,
            "note": "use sk-ABCDEFGHIJKLMNOPQRST now", "token": "x-auth-123",
        });
        let masked = mask(&value);
        assert_eq!(masked["long"], value["long"]);
        assert_eq!(masked["many"], value["many"]);
        let (mut was, mut is) = (&value["deep"], &masked["deep"]);
        while let Some(inner) = was.get("in") {
            (was, is) = (inner, &is["in"]);
        }
        assert_eq!(is, &json!({"apikey": REDACTED, "last": 1}));
        assert_eq!(masked["note"], "use [redacted] now");
        assert_eq!(masked["token"], REDACTED);
    }

    /// Security review, 2026-10-27: the web safelisted a bare `token`, so a
    /// broker's auth token in a field of that name went to the model and
    /// the audit unmasked.
    #[test]
    fn a_bare_token_is_kept_only_when_it_is_an_instrument_token() {
        // Assembled here so the secret scan does not read the source as a key.
        let auth = ["a1b2c3", "d4e5f6"].concat();
        let r = redact(&json!({
            "token": auth,
            "tokens": ["2885", "x-auth-123"],
            "Token": 2885,
            "symboltoken": "3045",
            "instrument_token": 408065,
        }));
        assert_eq!(r["token"], REDACTED);
        assert_eq!(r["tokens"], json!(["2885", REDACTED]));
        assert_eq!(r["Token"], 2885);
        assert_eq!(r["symboltoken"], "3045");
        assert_eq!(r["instrument_token"], 408065);
        assert_eq!(redact(&json!({"token": "2885"}))["token"], "2885");
    }

    /// The web's `test_a_bare_token_field_is_hidden_unless_it_is_an_instrument_s`
    /// and `test_a_tool_result_keeps_its_instrument_ids`.
    #[test]
    fn a_long_token_is_an_instruments_beside_its_symbol() {
        for alone in ["99926000", "BANKNIFTY"] {
            assert_eq!(redact(&json!({"token": alone}))["token"], REDACTED);
        }
        for kept in [
            json!({"token": "99926000", "exchange": "NSE", "tradingsymbol": "NIFTY"}),
            json!({"token": 99926000}),
            json!({
                "token": "NSE_EQ|INE002A01018",
                "note": "exchange_token=NSE_EQ|INE002A01018",
                "quote": r#"{"instrument_token": "NSE_EQ|INE848E01016", "ltp": 2450.5}"#,
            }),
        ] {
            assert_eq!(redact(&kept), kept);
        }
    }

    /// A text is cut after its secrets are hidden, so none is cut in half.
    #[test]
    fn what_a_text_names_a_secret_is_removed_before_it_is_cut() {
        let secret = ["Zq81", "Lx0pRt"].concat();
        let text = format!(
            "{} api_key={} {}",
            "x".repeat(MAX_STRING - 12),
            secret,
            "y".repeat(50)
        );
        let shown = redact_text(&text);
        assert!(
            !shown.contains("Zq81") && shown.contains("truncated"),
            "{shown}"
        );
        // A key with base64's signs in it, and one of two parts, go whole.
        let start = ["abcdefgh", "ijklmnop"].concat();
        let hex = "0123456789abcdef".repeat(2);
        for (said, shown) in [
            (format!("Bearer {start}+q/r== INFY"), "[redacted] INFY"),
            (
                format!("Authorization: Bearer {start}+q/r== INFY"),
                "Authorization: [redacted] INFY",
            ),
            (
                format!("Authorization: {hex}:abc123"),
                "Authorization: [redacted]",
            ),
            (
                format!("Authorization: token {hex}:abc123"),
                "Authorization: [redacted]",
            ),
        ] {
            assert_eq!(redact_secrets(&said), shown);
            assert_eq!(redact_secrets(shown), shown);
        }
        let fields = redact(&json!({"mpin": 1234, "jKey": "a", "note": "MPIN: 1234"}));
        assert_eq!(
            fields,
            json!({"mpin": REDACTED, "jKey": REDACTED, "note": "MPIN: [redacted]"})
        );
    }

    #[test]
    fn a_jwt_or_long_random_key_is_removed_from_any_field() {
        // Assembled here so the secret scan does not read the source as a key.
        let jwt = [
            "eyJhbGciOiJIUzI1NiJ9",
            "eyJzdWIiOiJBQjEyMzQifQ",
            "c2lnbmF0dXJlLXZhbHVl",
        ]
        .join(".");
        let run = ["Zm9vYmFyQmF6UXV4", "MTIzNDU2Nzg5MEFC", "Q0RFRkdISUpLTE1O"].concat();
        let r = redact(&json!({
            "message": format!("session {} expired", jwt),
            "data": {"note": format!("key={} done", run)},
            "hex": "id 0123456789abcdef0123456789abcdef end",
            "symbol": "NIFTY28MAR2420800CE",
            "path": "/agent/api/conversations/12/messages/40",
        }));
        assert_eq!(r["message"], "session [redacted] expired");
        assert_eq!(r["data"]["note"], "key=[redacted] done");
        assert_eq!(r["hex"], "id [redacted] end");
        assert_eq!(r["symbol"], "NIFTY28MAR2420800CE");
        assert_eq!(r["path"], "/agent/api/conversations/12/messages/40");
    }

    /// The published prefixes the web hides (openalgo#2743), one by one.
    #[test]
    fn a_services_key_is_removed_by_its_published_prefix() {
        // Assembled here so the secret scan does not read the source as a key.
        for (prefix, rest) in [
            ("AKIA", "IOSFODNN7EXAMPLE"),
            ("ASIA", "IOSFODNN7EXAMPLE"),
            ("xoxb", "-1234567890-abcdefghij"),
            ("xapp", "-1-A0123456789-abcdef"),
            ("sk", "_live_abcdefghij1234567890"),
            (
                "MTIzNDU2Nzg5MDEyMzQ1Njc4",
                ".Gh4x2z.abcdefghijklmnopqrstuvwxyz01",
            ),
            ("AIza", "SyA1234567890abcdefghijklmnopqrstuv"),
            ("glpat", "-abcdefghij1234567890"),
            ("ghp", "_abcdefghij1234567890"),
            ("github", "_pat_abcdefghij1234567890"),
            ("123456789", ":AAHdqTcvCH1vGWJxfSeofSAs0K5PALDsaw"),
        ] {
            let key = [prefix, rest].concat();
            assert!(holds_known_key(&key), "{}", prefix);
            assert_eq!(
                redact_text(&format!("use {} now", key)),
                "use [redacted] now",
                "{}",
                prefix
            );
        }
        for text in [
            // In two parts, or Trivy's secret scan takes it for an AWS key.
            concat!("ASIAN", "PAINT28MAR26FUT"),
            "ASIAN PAINTS",
            "AKIA",
            "xox-y",
            "github_path_of_the_file",
        ] {
            assert!(!holds_known_key(text), "{}", text);
            assert_eq!(redact_text(text), text);
        }
    }

    /// Names a trader or a model gives a node run long and hold digits.
    #[test]
    fn a_long_name_has_no_key_shape() {
        for name in [
            "ORB_Nifty_Opening_Range_Breakout_15min_v2_2026",
            "Strategy-BankNifty-Straddle-0920-Exit-1515-SL-30pct",
            "https://example.com/NiftyBreakoutAlert-2026-15min-strategy-v2-live",
            "https://example.com/Nifty50/weekly/report/2026/12/expiry/list",
            "Run-550e8400-e29b-41d4-a716-446655440000",
            "services_flow_executor.execute_place_order.validate_quantity",
        ] {
            assert!(
                !holds_known_key(name) && !holds_random_run(name),
                "{}",
                name
            );
        }
        // Assembled here so the secret scan does not read the source as a key.
        for key in [
            ["aB3dE5gH7jK9mN1pQ3r-", "S5tU7vW9xY1zA2bC_4dE6fG8h"].concat(),
            ["aB3dE5gH/7jK9mN1pQ3r", "S5tU7v+W9xY1zA2/bC4dE6"].concat(),
        ] {
            assert!(holds_random_run(&key), "{}", key);
        }
    }

    #[test]
    fn sizes_are_bounded_as_the_web_bounds_them() {
        let long = "x".repeat(2500);
        assert_eq!(
            redact_text(&long),
            format!("{}... [truncated, 2500 characters]", "x".repeat(2000))
        );
        let many: Vec<Value> = (0..205).map(Value::from).collect();
        let r = redact(&Value::Array(many));
        assert_eq!(r.as_array().unwrap().len(), 201);
        assert_eq!(r[200], "... [5 more items]");
        let mut deep = json!(1);
        for _ in 0..8 {
            deep = json!([deep]);
        }
        assert!(serde_json::to_string(&redact(&deep))
            .unwrap()
            .contains("[nested too deeply]"));
    }
}
