//! What a value's name says about it (web
//! `safety/audit.py:secret_name_kind`).
//!
//! A name is read by its parts (`access_key`, `X-Api-Key`, `appKey`), so
//! `tokenCount` and `instrument_token` are data where `access_token` is not.

use regex::Regex;
use std::sync::LazyLock;

/// What a name makes of the value under it, the surest last.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Named {
    /// Nothing: only the value's own shape can tell.
    #[default]
    Data,
    /// `token`, `nifty_token`: a credential, unless the value is an
    /// instrument's.
    Token,
    /// `app_key`, `pass`: a credential, unless the value is as short as a
    /// flag or a count.
    Key,
    /// `password`, `api_key`, `Authorization`: a credential, whatever the
    /// value.
    Credential,
}

/// The shortest value read as a credential where the name leaves room for
/// doubt; a shorter one is a flag, a count or a word (web
/// `_MIN_NAMED_VALUE`).
pub const SHORTEST: usize = 6;

/// Words that make a name a credential's, also run together with others
/// (`userpassword`). Read in the name without its joints.
const CREDENTIAL_WORDS: &[&str] = &[
    "password",
    "passwd",
    "passphrase",
    "passcode",
    "secret",
    "apikey",
    "credential",
    "authorization",
    "cookie",
];

/// Words that do so only as a whole part: `totpnl` and `damping` hold two
/// of them by chance. The web's `pepper` is left out: it is a commodity
/// here, and OpenAlgo's own is an `api_key_pepper`.
const CREDENTIAL_PARTS: &[&str] = &["pwd", "bearer", "totp", "mpin", "jkey"];

/// What comes before `key` in a credential's name; a `primary_key` and an
/// `instrument_key` are data.
const KEY_KINDS: &[&str] = &[
    "app",
    "private",
    "access",
    "encryption",
    "encry",
    "signing",
    "master",
    "client",
    "session",
    "auth",
    "consumer",
    "license",
    "subscription",
    "totp",
    "feed",
    "hsm",
    "socket",
    "fin",
    "id",
];

/// What comes before `token` when it is data: an instrument, a page of
/// results, a count.
const DATA_TOKENS: &[&str] = &[
    "instrument",
    "symbol",
    "sym",
    "exchange",
    "exc",
    "exch",
    "fy",
    "br",
    "source",
    "underlying",
    "scrip",
    "input",
    "page",
    "next",
    "prev",
    "previous",
    "cursor",
    "continuation",
    "pagination",
    "sync",
    "max",
    "min",
    "num",
    "n",
    "total",
    "output",
    "prompt",
    "completion",
    "reasoning",
    "cached",
];

/// What comes before `token` when it can only be a credential: no
/// instrument is called an `access_token`.
const CREDENTIAL_TOKENS: &[&str] = &[
    "access", "auth", "refresh", "bearer", "api", "session", "jwt",
];

/// The last part of a name that is about a credential rather than one:
/// `token_expiry`, `cookie_name`.
const ABOUT: &[&str] = &[
    "name", "names", "file", "path", "dir", "url", "type", "expiry", "expires", "length", "count",
    "found",
];

/// What stands beside a credential in an object named after it: who it
/// belongs to and where it is used.
const BESIDE: &[&str] = &[
    "user",
    "username",
    "login",
    "email",
    "id",
    "client",
    "clientcode",
    "scheme",
    "realm",
    "domain",
    "host",
    "port",
];

/// The parts of a name, in lower case: at `_`, `-`, `.`, a space and a
/// capital after a small letter.
pub(super) fn parts(name: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut part = String::new();
    let mut before = ' ';
    for c in name.chars() {
        let joint = matches!(c, '_' | '-' | '.') || c.is_whitespace();
        let hump =
            c.is_ascii_uppercase() && (before.is_ascii_lowercase() || before.is_ascii_digit());
        if joint || hump {
            parts.push(std::mem::take(&mut part));
        }
        if !joint {
            part.extend(c.to_lowercase());
        }
        before = c;
    }
    parts.push(part);
    parts.retain(|p| !p.is_empty());
    parts
}

/// What `name` makes of the value under it.
pub fn kind(name: &str) -> Named {
    let parts = parts(name);
    let Some(last) = parts.last().map(String::as_str) else {
        return Named::Data;
    };
    if ABOUT.contains(&last) {
        return Named::Data;
    }
    let whole = parts.concat();
    if CREDENTIAL_WORDS.iter().any(|w| whole.contains(w))
        || CREDENTIAL_PARTS.contains(&whole.as_str())
        || parts
            .iter()
            .any(|p| CREDENTIAL_PARTS.contains(&p.as_str()) || p.ends_with("pwd"))
    {
        return Named::Credential;
    }
    if last == "pass" || holds_a_key(name, &parts) || holds_a_sure_token(&parts) {
        return Named::Key;
    }
    // A token's id names it: `tokenId=bitcoin`.
    if last != "id" && holds_a_token(&parts) {
        return Named::Token;
    }
    Named::Data
}

/// `<kind>_key` or `<kind>key`, or a name in capitals that ends in `_KEY`,
/// as an environment variable is named.
fn holds_a_key(name: &str, parts: &[String]) -> bool {
    let of_a_kind = parts.iter().enumerate().any(|(i, part)| {
        let kind = match part.strip_suffix("key") {
            Some("") if i > 0 => parts[i - 1].as_str(),
            Some(kind) => kind,
            None => return false,
        };
        KEY_KINDS.contains(&kind)
    });
    let in_capitals = parts.len() > 1
        && parts.last().is_some_and(|p| p == "key")
        && !name.contains(|c: char| c.is_ascii_lowercase());
    of_a_kind || in_capitals
}

/// Whether `name` is one no instrument, flag or word goes by.
pub fn is_a_logins(name: &str) -> bool {
    holds_a_sure_token(&parts(name))
}

/// `access_token`, `X-Auth-Token` or `jwtToken`, and not `api_token_id`.
fn holds_a_sure_token(parts: &[String]) -> bool {
    let ends_in = |part: &String| {
        CREDENTIAL_TOKENS
            .iter()
            .any(|kind| part.strip_suffix("token") == Some(kind))
    };
    parts.last().is_some_and(ends_in)
        || matches!(parts, [.., kind, token] if token == "token" && CREDENTIAL_TOKENS.contains(&kind.as_str()))
}

/// A token of a kind that is not known to be data.
fn holds_a_token(parts: &[String]) -> bool {
    parts.iter().enumerate().any(|(i, part)| {
        let Some(kind) = part
            .strip_suffix("tokens")
            .or_else(|| part.strip_suffix("token"))
        else {
            return false;
        };
        if kind.is_empty() {
            return i == 0 || !DATA_TOKENS.contains(&parts[i - 1].as_str());
        }
        // Run together with more (`nextpagetoken`), a kind of three letters
        // is as likely the end of another word (`admintoken`).
        !DATA_TOKENS
            .iter()
            .any(|data| kind == *data || (data.len() > 3 && kind.ends_with(data)))
    })
}

/// Whether a field called `name`, in an object under a credential's name,
/// is about that credential rather than a part of it.
pub fn describes(name: &str) -> bool {
    parts(name)
        .last()
        .is_some_and(|last| ABOUT.contains(&last.as_str()) || BESIDE.contains(&last.as_str()))
}

/// An instrument's number, its exchange and id, an index by its name, its
/// symbol, or its contract: `256265`, `NSE_EQ|INE002A01018`,
/// `NSE_INDEX|Nifty 50`, `M&M`, `NIFTY28MAR2420800CE`.
static INSTRUMENT: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(
        r"(?x)^(?:
            [0-9]{1,12} (?: \.[0-9]+ )?
          | [A-Z]{2,6} (?: _[A-Z]+ )? [|:] [A-Z0-9_&-]+
          | [A-Z]{2,6} _INDEX [|:] [A-Za-z0-9&-]{1,20} (?: \ [A-Za-z0-9&-]{1,20} ){0,5}
          | [0-9]{0,3} [A-Z][A-Z_&-]{0,24} [0-9]{0,3}
          | [A-Z][A-Z0-9&-]{3,28} (?: [0-9](?:CE|PE) | FUT )
        )$",
    )
    .ok()
});

/// Whether `value` is one instrument or a list of them.
pub(super) fn instruments(value: &str) -> bool {
    INSTRUMENT.as_ref().is_some_and(|p| {
        value
            .split([',', '[', ']', '"'])
            .all(|one| p.is_match(one.trim()) || one.split_whitespace().all(|w| p.is_match(w)))
    })
}

/// What stands for a credential the trader has yet to enter:
/// `YOUR_API_KEY`, `${APP_KEY}`, `<your key>` (web `_PLACEHOLDER`).
static STAND_IN: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(r"^(?:[A-Z]+(?:_[A-Z]+)+|\$[A-Z][A-Z_]*|\$\{[A-Za-z_][A-Za-z0-9_]*\}|<[^<>]*>)$")
        .ok()
});

/// Whether `value` only stands for a credential.
pub(super) fn is_stand_in(value: &str) -> bool {
    STAND_IN.as_ref().is_some_and(|p| p.is_match(value))
}

impl Named {
    /// Whether `value`, whole and in full under a name of this kind, is a
    /// credential.
    pub fn is_credential(self, value: &str) -> bool {
        let long = value.chars().count() >= SHORTEST;
        let credential = match self {
            Named::Data => false,
            Named::Token => long && !instruments(value),
            Named::Key => long,
            Named::Credential => !value.is_empty(),
        };
        credential && !is_stand_in(value)
    }
}
