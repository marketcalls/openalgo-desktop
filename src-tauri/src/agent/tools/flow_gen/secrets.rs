//! Passwords, keys and tokens written out in a workflow (web
//! `flow_gen.py:literal_secret`, openalgo#2743).
//!
//! A saved workflow is stored and shown in Flow as plain text, so it carries
//! a credential only as a `{{placeholder}}` the trader fills in there. What
//! counts as one written out:
//!
//! - a value under a credential's name ([`names`]), the value a node gives a
//!   variable of such a name, or one inside an object of such a name;
//! - a value shaped like a key, wherever it is;
//! - either of those inside text: JSON written as a string, as an
//!   httpRequest's `headers` and `body` are, `api_key=...` in an address,
//!   or a password before the `@` of one.
//!
//! A placeholder excuses only itself: what is written beside it is judged
//! like any other value, and so is what stands between the braces when it is
//! no name, such as `{{"password": "..."}}`, or is a key itself. A node's own id and its connections are left alone:
//! the editor makes long ones, and they are names, not values.

use crate::agent::redact::{holds_known_key, holds_random_run, is_random_name, REDACTED};
use names::Named;
use regex::{Captures, Regex};
use serde_json::{Map, Value};
use std::borrow::Cow;
use std::sync::LazyLock;

mod json;
mod names;
#[cfg(test)]
mod tests;

/// A node's and a connection's own names in the graph.
const WIRING: &[&str] = &[
    "id",
    "type",
    "source",
    "target",
    "sourceHandle",
    "targetHandle",
];

/// What names a `value` it stands beside, a variable node's first.
const NAMED_BY: &[&str] = &["variableName", "name", "key"];

/// Where an address names a gist, a file's version or a commit by a hex
/// number, and how long those numbers are.
const CODE_HOSTS: &[&str] = &[
    "github.com",
    "gist.github.com",
    "gist.githubusercontent.com",
    "raw.githubusercontent.com",
    "gitlab.com",
    "bitbucket.org",
];
const CODE_ID_CHARS: [usize; 2] = [32, 40];

/// How many layers of JSON written as text are read inside one another.
const MAX_TEXT_LAYERS: usize = 4;

/// The longest value read after a name in text, in bytes.
const MAX_VALUE_BYTES: usize = 4096;

/// Stands for a whole placeholder in text being searched.
const FILLED_IN: char = '\u{FFFC}';

type Pattern = LazyLock<Option<Regex>>;

/// A complete placeholder: a name between doubled braces. Flow looks up
/// anything written there, but only a name says that nothing else is.
static PLACEHOLDER: Pattern = LazyLock::new(|| Regex::new(r"\{\{[\w .\-\[\]]+\}\}").ok());

/// How each part of a JWT that holds JSON opens. Inside a word the letters
/// are a name's: `apiKeyJson`.
static JWT_OPENS: Pattern = LazyLock::new(|| Regex::new(r"\beyJ").ok());

/// The words before the value of an `Authorization`.
static SCHEME: Pattern =
    LazyLock::new(|| Regex::new(r"(?i)^(?:\s*(?:basic|bearer|digest|token)\b[\s:]*)+").ok());

/// A name and what joins it to its value: `name=`, `name: `, `"name": `, or
/// the last with its quotes escaped, inside another string.
static NAME: Pattern = LazyLock::new(|| {
    Regex::new(r#"(?i)([a-z_][a-z0-9_.\-]{0,63})(?:\\*["'])?[ \t]*[=:][ \t]*"#).ok()
});

/// The value after a name: quoted, or one word with a known scheme before it.
static VALUE: Pattern =
    LazyLock::new(|| value_after(r#"(?:(?:basic|bearer|digest|token)[ \t]+)?[^\s"'&,;]+"#));

/// The value of an `Authorization`, which opens with any scheme.
static AUTHORIZATION: Pattern = LazyLock::new(|| value_after(r#"(?:[a-z\-]+[ \t]+)?[^\s"'&,;]+"#));

/// The value of a `Cookie`: the rest of the line.
static COOKIE: Pattern = LazyLock::new(|| value_after(r"[^\r\n]+"));

/// A password in an address: `scheme://user:password@host`.
static ADDRESS_PASSWORD: Pattern = LazyLock::new(|| Regex::new(r"://[^/\s:@]*:([^/\s@]+)@").ok());

/// An address's host, and its path.
static ADDRESS_PATH: Pattern =
    LazyLock::new(|| Regex::new(r#"://([^/\s"'<>?#]*)(/[^\s"'<>?#]*)"#).ok());

/// A value where the text starts: quoted, or `bare`.
fn value_after(bare: &str) -> Option<Regex> {
    Regex::new(&format!(
        r#"(?i)^(?:\\*"([^"\n]*)|\\*'([^'\n]*)|({}))"#,
        bare
    ))
    .ok()
}

/// Replace every credential written out in a workflow with `[redacted]`.
/// Answers where each one was, such as `nodes[1].data.headers.Authorization`.
pub fn take_out(workflow: &mut Map<String, Value>) -> Vec<String> {
    let mut search = Search::default();
    search.keys(workflow, "workflow");
    for (part, value) in workflow {
        match value {
            Value::Array(items) if part == "nodes" || part == "edges" => {
                for (i, item) in items.iter_mut().enumerate() {
                    search.item(item, &format!("{}[{}]", part, i));
                }
            }
            other => search.walk(other, part, names::kind(part)),
        }
    }
    search.found
}

/// Whether text that is not JSON holds one.
pub fn in_text(text: &str) -> bool {
    let filled_in = replaced(&PLACEHOLDER, text, |_| FILLED_IN.to_string());
    let address = ADDRESS_PASSWORD.as_ref().is_some_and(|p| {
        p.captures_iter(&filled_in)
            .any(|c| written_out(Named::Credential, &c[1]))
    });
    address
        || beside_its_name(&filled_in)
        // A key is one between braces too; a long name there is not.
        || holds_known_key(&paths_parted(&without_code_ids(text)))
        || holds_random_run(&without_code_ids(&filled_in))
        || PLACEHOLDER
            .as_ref()
            .is_some_and(|p| p.find_iter(text).any(|name| is_random_name(name.as_str())))
}

/// `text` with the path in each placeholder parted at its dots: three long
/// names in a row, `{{sizing_response_v2.calculated_position.last_quantity}}`,
/// have the shape of a key. A JWT stays whole.
fn paths_parted(text: &str) -> Cow<'_, str> {
    replaced(&PLACEHOLDER, text, |c| {
        if JWT_OPENS.as_ref().is_none_or(|p| p.is_match(&c[0])) {
            c[0].to_string()
        } else {
            c[0].replace('.', " ")
        }
    })
}

/// `text` with each match of `pattern` replaced.
fn replaced<'t>(
    pattern: &Pattern,
    text: &'t str,
    with: impl Fn(&Captures<'_>) -> String,
) -> Cow<'t, str> {
    match pattern.as_ref() {
        Some(p) => p.replace_all(text, |c: &Captures<'_>| with(c)),
        None => Cow::Borrowed(text),
    }
}

/// Whether text gives a credential's name a value: `app_key=...`. A value
/// that is let through is read again for names: `url: https://x?app_key=...`.
fn beside_its_name(text: &str) -> bool {
    let Some(pattern) = NAME.as_ref() else {
        return false;
    };
    let mut from = 0;
    // Where the last cookie's line ends: a cookie inside it is judged.
    let mut cookies_until = 0;
    while let Some(found) = pattern.captures_at(text, from) {
        from = found.get(0).map_or(text.len(), |whole| whole.end());
        let name = found[1].to_ascii_lowercase();
        let named = names::kind(&found[1]);
        let is_cookie = name.contains("cookie");
        if named == Named::Data || (is_cookie && from < cookies_until) {
            continue;
        }
        let shape = if is_cookie {
            &COOKIE
        } else if name.contains("authorization") {
            &AUTHORIZATION
        } else {
            &VALUE
        };
        let value = value_at(shape, &text[from..]);
        if is_long(value) && written_out(named, value) {
            return true;
        }
        if is_cookie {
            cookies_until = from + value.len();
        }
    }
    false
}

/// The value `text` starts with.
fn value_at<'t>(shape: &Pattern, text: &'t str) -> &'t str {
    shape
        .as_ref()
        .and_then(|p| p.captures(opening(text)))
        .and_then(|c| c.get(1).or(c.get(2)).or(c.get(3)))
        .map_or("", |value| value.as_str().trim_end_matches('\\'))
}

/// `text` without the numbers that name a gist or a commit in an address of
/// a code host. In any other address a long hex part may be a webhook's key.
fn without_code_ids(text: &str) -> Cow<'_, str> {
    let is_id = |part: &str| {
        CODE_ID_CHARS.contains(&part.len()) && part.chars().all(|c| c.is_ascii_hexdigit())
    };
    replaced(&ADDRESS_PATH, text, |c| {
        if !CODE_HOSTS.contains(&c[1].to_ascii_lowercase().as_str()) {
            return c[0].to_string();
        }
        let named: Vec<&str> = c[2].split('/').filter(|part| !is_id(part)).collect();
        format!("://{}{}", &c[1], named.join("/"))
    })
}

/// The first [`MAX_VALUE_BYTES`] of `text`.
fn opening(text: &str) -> &str {
    let mut end = text.len().min(MAX_VALUE_BYTES);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

fn is_long(value: &str) -> bool {
    value.chars().count() >= names::SHORTEST
}

/// Letters and spaces only, such as `failed` or `not found`.
fn is_plain_words(value: &str) -> bool {
    value
        .chars()
        .all(|c| c.is_ascii_alphabetic() || c.is_whitespace())
}

/// A price, a time or a date, such as `24500.55` or `2026-12-27`.
fn is_figure(value: &str) -> bool {
    value.contains(|c: char| c.is_ascii_digit())
        && value.contains(['.', ':', '-', '/'])
        && value
            .chars()
            .all(|c| c.is_ascii_digit() || matches!(c, '.' | ':' | '-' | '/' | ' '))
}

/// Whether `value` under a name of this kind is a credential in full, not a
/// placeholder for one.
fn written_out(named: Named, value: &str) -> bool {
    let value = replaced(&PLACEHOLDER, value, |_| FILLED_IN.to_string());
    let value = after_scheme(&value).trim();
    if value.contains(FILLED_IN) {
        beside_a_placeholder(named, value)
    } else {
        named.is_credential(value)
    }
}

/// `value` without the scheme it opens with: a known one, or any one word
/// before a placeholder (`ApiKey {{key}}`).
fn after_scheme(value: &str) -> &str {
    if let Some(scheme) = SCHEME.as_ref().and_then(|p| p.find(value)) {
        return &value[scheme.end()..];
    }
    match value.trim_start().split_once(char::is_whitespace) {
        Some((word, rest)) if is_plain_words(word) && rest.trim_start().starts_with(FILLED_IN) => {
            rest
        }
        _ => value,
    }
}

/// Whether what is written beside a placeholder is a credential: each piece
/// on its own, a cookie's by its value (`theme=dark; session={{session}}`).
fn beside_a_placeholder(named: Named, value: &str) -> bool {
    let between = |c: char| c == FILLED_IN || c.is_whitespace() || matches!(c, ';' | ',' | '&');
    value
        .split(between)
        .any(|piece| match piece.split_once('=') {
            Some((_, value)) if value != "=" => {
                is_long(value) && !is_plain_words(value) && named.is_credential(value)
            }
            _ => is_long(piece) && named.is_credential(piece),
        })
}

/// What traders write in a variable beside words and figures: a date with a
/// time, or a condition such as `RSI > 60`.
static NOTED: Pattern = LazyLock::new(|| {
    Regex::new(
        r"(?x)^(?:
            [0-9]{4}-[0-9]{2}-[0-9]{2} [T\ ] [0-9]{2}:[0-9]{2} [0-9:.]* (?: Z | [+-][0-9:]{4,5} )?
          | [A-Za-z][A-Za-z0-9_\ ]* (?: [<>]=? | == ) \ * -?[0-9.]+
        )$",
    )
    .ok()
});

/// An instrument as a trader writes it, where the brokers' own way does not
/// already pass: `nse_cm|26000`, `Nifty 50`, `USDINR28MAR2685.5CE`.
static AN_INSTRUMENT: Pattern = LazyLock::new(|| {
    Regex::new(
        r"(?x)^(?:
            [a-z]{2,6} (?: _[a-z]{2,3} )? [|:] [0-9]{1,12}
          | [A-Za-z]{2,20} (?: \ [A-Za-z]{2,20} ){0,3} \ [0-9]{1,5}
          | [A-Z][A-Z0-9&-]{3,28} [0-9]\.[0-9]{1,2} (?: CE | PE )
        )$",
    )
    .ok()
});

/// What a variable's name makes of its value. The trader names a variable in
/// their own words, so plain words and figures under a doubtful name are
/// data: `rsi_pass = failed`. So is an instrument under a token's. An
/// `access_token` is not doubtful: `ABCDEFGHIJ` under it is one.
fn variable_kind(name: &str, value: &Value) -> Named {
    let reads_as =
        |pattern: &Pattern, text: &str| pattern.as_ref().is_some_and(|p| p.is_match(text));
    let plain = |text: &str| is_plain_words(text) || is_figure(text) || reads_as(&NOTED, text);
    let named = names::kind(name);
    let is_data = value.as_str().is_some_and(|text| match named {
        Named::Token => plain(text) || reads_as(&AN_INSTRUMENT, text),
        Named::Key => plain(text) && !names::is_a_logins(name),
        Named::Data | Named::Credential => false,
    });
    if is_data {
        Named::Data
    } else {
        named
    }
}

#[derive(Default)]
struct Search {
    found: Vec<String>,
    /// Layers of JSON text the walk is inside.
    layers: usize,
}

impl Search {
    /// One node or connection.
    fn item(&mut self, item: &mut Value, path: &str) {
        let Value::Object(fields) = item else {
            return self.walk(item, path, Named::Data);
        };
        self.keys(fields, path);
        for (field, value) in fields {
            if !WIRING.contains(&field.as_str()) {
                self.walk(value, &format!("{}.{}", path, field), names::kind(field));
            }
        }
    }

    /// Look through `value`, whose name is of the kind `named`.
    fn walk(&mut self, value: &mut Value, path: &str, named: Named) {
        let written = match value {
            Value::Object(fields) => return self.fields(fields, path, named),
            Value::Array(items) => {
                for (i, item) in items.iter_mut().enumerate() {
                    self.walk(item, &format!("{}[{}]", path, i), named);
                }
                return;
            }
            // A number under a token's name is a count or an instrument's, and
            // a decimal under a key's a setting: `highPass: 0.0125`.
            Value::Number(n) => match named {
                Named::Data | Named::Token => false,
                Named::Key => !n.is_f64() && named.is_credential(&n.to_string()),
                Named::Credential => true,
            },
            Value::String(text) => {
                if let Some(holds_one) = self.json_text(text, path, named) {
                    // Already named, by its place inside the text.
                    if holds_one {
                        *value = Value::String(REDACTED.into());
                    }
                    return;
                }
                written_out(named, text) || in_text(text)
            }
            Value::Null | Value::Bool(_) => false,
        };
        if written {
            self.found.push(path.to_string());
            *value = Value::String(REDACTED.into());
        }
    }

    /// Take out each key that is a credential itself. The place given is the
    /// object's: the key's own would repeat it.
    fn keys(&mut self, fields: &mut Map<String, Value>, path: &str) {
        let written: Vec<String> = fields.keys().filter(|key| in_text(key)).cloned().collect();
        for key in written {
            fields.remove(&key);
            fields.insert(REDACTED.into(), Value::Null);
            self.found.push(path.to_string());
        }
    }

    /// Look through an object. One under a credential's name hands that name
    /// down to its fields: `{"password": {"value": "..."}}`.
    fn fields(&mut self, fields: &mut Map<String, Value>, path: &str, under: Named) {
        self.keys(fields, path);
        let variable = NAMED_BY.iter().copied().find_map(|label| {
            let value = fields.get("value")?;
            // A list holds each name a repeated key was given.
            let names = match fields.get(label)? {
                Value::Array(names) => names.as_slice(),
                name => std::slice::from_ref(name),
            };
            let kinds = names.iter().filter_map(Value::as_str);
            Some((label, kinds.map(|name| variable_kind(name, value)).max()?))
        });
        for (field, item) in fields {
            let named = match variable {
                Some((label, _)) if field == label => Named::Data,
                Some((_, kind)) if field == "value" && kind != Named::Data => kind,
                _ => match names::kind(field) {
                    Named::Data if !names::describes(field) => under,
                    own => own,
                },
            };
            self.walk(item, &format!("{}.{}", path, field), named);
        }
    }

    /// Look through JSON written as text: whether it holds a credential,
    /// named by its place inside the text. `None` when it is not JSON.
    fn json_text(&mut self, text: &str, path: &str, named: Named) -> Option<bool> {
        if self.layers >= MAX_TEXT_LAYERS {
            return None;
        }
        let mut inner = json::read(text)?;
        let before = self.found.len();
        self.layers += 1;
        self.walk(&mut inner, path, named);
        self.layers -= 1;
        Some(self.found.len() > before)
    }
}
