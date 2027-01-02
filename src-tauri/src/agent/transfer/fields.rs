//! Reading one field of a file: its exact JSON type, its size, and a sentence
//! when it is wrong (the web's `transfer/fields.py`).
//!
//! Each reader names where the field sits (`bot bot-2 skills 3`), so a
//! refusal tells the trader which part of the file is at fault. A value of
//! another type is refused, never converted.
//!
//! SECURITY: the file is untrusted, and JSON grows when it is read: a list of
//! zeros takes sixteen times its size. [`json`] counts the values of a part
//! before one of them is made, and every list and text has its own limit
//! after that. A text is masked as it is read, and it is the text the trader
//! sees in the review: a character that goes unseen is taken out.

use super::mask::Masker;
use super::package::{Checked, Stop};
use crate::agent::redact::is_secret_key;
use crate::agent::reordering::{seen, visible};
use crate::agent::tools::numbers::grouped;
use chrono::{DateTime, NaiveDate, NaiveDateTime, NaiveTime, Utc};
use serde_json::{Map, Value};

/// The most values the parts of one file hold together. An export with the
/// most chats, messages and calls a file takes has about half as many.
pub const MAX_VALUES: usize = 3_000_000;
/// The longest name in a list of names.
const MAX_NAME_CHARS: usize = 120;
const MAX_TIME_CHARS: usize = 40;

pub fn refused(at: &str, what: &str) -> Stop {
    Stop::refused(format!(
        "The file's {} {}, so nothing was imported.",
        at, what
    ))
}

/// A count as the sentences write it: `20,000`.
pub fn count(n: usize) -> String {
    grouped(&n.to_string())
}

/// The JSON of one part of a file, `left` counting the values the file may
/// still hold.
pub fn json(raw: &[u8], at: &str, left: &mut usize) -> Checked<Value> {
    let raw = raw.strip_prefix(b"\xef\xbb\xbf").unwrap_or(raw);
    let values = values_in(raw);
    *left = left.checked_sub(values).ok_or_else(|| {
        Stop::refused(format!(
            "The file holds more than {} values, which is more than an import takes. Export again without the chats, or one bot at a time.",
            count(MAX_VALUES)
        ))
    })?;
    serde_json::from_slice(raw).map_err(|_| refused(at, "is not JSON"))
}

/// The most values the JSON in `raw` can hold: each one but the first stands
/// behind a comma, a colon or an opening bracket outside a text.
pub fn values_in(raw: &[u8]) -> usize {
    let (mut found, mut in_text, mut escaped) = (1usize, false, false);
    for byte in raw {
        match byte {
            _ if escaped => escaped = false,
            b'\\' if in_text => escaped = true,
            b'"' => in_text = !in_text,
            b',' | b':' | b'[' | b'{' if !in_text => found = found.saturating_add(1),
            _ => {}
        }
    }
    found
}

/// Parts of a field's name that mark a credential beside those of
/// [`is_secret_key`], as the web looks for them in a reply.
const ALSO_CREDENTIALS: [&str; 7] = [
    "bearer",
    "otp",
    "passw",
    "session_id",
    "session-id",
    "sessionid",
    "authorisation",
];

fn names_a_credential(name: &str) -> bool {
    let lower = name.to_lowercase();
    let is_pin = lower
        .split(|c: char| !c.is_alphanumeric() && c != '_')
        .any(|word| word.ends_with("pin"));
    is_pin || is_secret_key(&lower) || ALSO_CREDENTIALS.iter().any(|part| lower.contains(part))
}

/// The name of the first field of `value` that is named like a key or a
/// password, as a sentence shows it. `but` names the fields whose own fields
/// are names from elsewhere, such as the tools of a connector.
pub fn credential_field(value: &Value, but: &[&str]) -> Option<String> {
    match value {
        Value::Array(items) => items.iter().find_map(|item| credential_field(item, but)),
        Value::Object(fields) => fields.iter().find_map(|(name, inner)| {
            if names_a_credential(name) {
                return Some(visible(&name.chars().take(60).collect::<String>()));
            }
            match but.contains(&name.as_str()) {
                true => None,
                false => credential_field(inner, but),
            }
        }),
        _ => None,
    }
}

/// Refuse `value` when it has a [`credential_field`].
///
/// SECURITY: such a field may hold a key, and a file that carries one is not
/// one OpenAlgo wrote: it is refused whole, never read around.
pub fn no_credentials(value: &Value, but: &[&str]) -> Checked<()> {
    match credential_field(value, but) {
        None => Ok(()),
        Some(name) => Err(Stop::refused(format!(
            "The file holds a field named {}, which may be a key or a password. OpenAlgo never imports one. Delete it from the file, then import it again.",
            name
        ))),
    }
}

/// The named fields of one thing in the file.
pub struct Fields<'a> {
    map: Option<&'a Map<String, Value>>,
    at: String,
    masker: &'a Masker,
}

impl<'a> Fields<'a> {
    pub fn of(value: &'a Value, at: impl Into<String>, masker: &'a Masker) -> Checked<Self> {
        let at = at.into();
        match value {
            Value::Object(map) => Ok(Fields {
                map: Some(map),
                at,
                masker,
            }),
            _ => Err(refused(&at, "is not a set of named fields")),
        }
    }

    /// The same for a part a file may leave out.
    pub fn of_optional(
        value: Option<&'a Value>,
        at: impl Into<String>,
        masker: &'a Masker,
    ) -> Checked<Self> {
        match value {
            None | Some(Value::Null) => Ok(Fields {
                map: None,
                at: at.into(),
                masker,
            }),
            Some(value) => Fields::of(value, at, masker),
        }
    }

    pub fn get(&self, name: &str) -> Option<&'a Value> {
        self.map?.get(name).filter(|value| !value.is_null())
    }

    /// The refusal of its field that a sentence calls `label`.
    pub fn refused(&self, label: &str, what: &str) -> Stop {
        refused(&format!("{} {}", self.at, label), what)
    }

    /// The refusal of all of it, for a rule of OpenAlgo's that it breaks.
    pub fn broken(&self, why: &str) -> Stop {
        refused(&self.at, &format!("breaks a rule: {}", why))
    }

    /// A list of at most `most` items, each with where it stands; none is an
    /// empty list.
    pub fn items(&self, name: &str, label: &str, most: usize) -> Checked<Vec<(String, &'a Value)>> {
        items(self.get(name), &format!("{} {}", self.at, label), most)
    }

    pub fn masker(&self) -> &'a Masker {
        self.masker
    }

    /// `text` as it is imported.
    pub fn taken(&self, text: &str) -> String {
        self.masker.text(&seen(text))
    }

    /// Text of at most `most` characters, masked; none when it is not there.
    pub fn optional(&self, name: &str, label: &str, most: usize) -> Checked<Option<String>> {
        let text = self.raw_text(name, label, most)?;
        Ok(text.map(|text| self.taken(text)))
    }

    /// [`Fields::optional`] as the file has it, for a text that is read on.
    pub fn raw_text(&self, name: &str, label: &str, most: usize) -> Checked<Option<&'a str>> {
        let Some(value) = self.get(name) else {
            return Ok(None);
        };
        let Value::String(text) = value else {
            return Err(self.refused(label, "is not text"));
        };
        if longer_than(text, most) {
            let what = format!("is longer than {} characters", count(most));
            return Err(self.refused(label, &what));
        }
        Ok(Some(text))
    }

    pub fn text(&self, name: &str, label: &str, most: usize) -> Checked<String> {
        Ok(self.optional(name, label, most)?.unwrap_or_default())
    }

    /// [`Fields::text`] that has to say something.
    pub fn required(&self, name: &str, label: &str, most: usize) -> Checked<String> {
        let text = self.text(name, label, most)?;
        match text.trim().is_empty() {
            true => Err(self.refused(label, "is empty")),
            false => Ok(text),
        }
    }

    pub fn flag(&self, name: &str, label: &str) -> Checked<Option<bool>> {
        match self.get(name) {
            None => Ok(None),
            Some(Value::Bool(flag)) => Ok(Some(*flag)),
            Some(_) => Err(self.refused(label, "is not true or false")),
        }
    }

    /// A list of names; none is how a file says all of them.
    pub fn names(&self, name: &str, label: &str, most: usize) -> Checked<Option<Vec<String>>> {
        if self.get(name).is_none() {
            return Ok(None);
        }
        let listed = self.items(name, label, most)?;
        let names = listed.into_iter().map(|(_, value)| {
            value
                .as_str()
                .filter(|name| !name.is_empty() && !longer_than(name, MAX_NAME_CHARS))
                .map(|name| self.taken(name))
                .ok_or_else(|| self.refused(label, "is not a list of names"))
        });
        names.collect::<Checked<_>>().map(Some)
    }

    /// An ISO time; one with no zone is UTC.
    pub fn moment(&self, name: &str, label: &str) -> Checked<DateTime<Utc>> {
        let text = self.get(name).and_then(Value::as_str);
        text.filter(|text| text.len() <= MAX_TIME_CHARS)
            .and_then(moment)
            .ok_or_else(|| self.refused(label, "is not a time"))
    }
}

/// A list of at most `most` items, each with where it stands.
pub fn items<'a>(
    value: Option<&'a Value>,
    at: &str,
    most: usize,
) -> Checked<Vec<(String, &'a Value)>> {
    let listed = match value {
        None | Some(Value::Null) => return Ok(Vec::new()),
        Some(Value::Array(listed)) => listed,
        Some(_) => return Err(refused(at, "is not a list")),
    };
    if listed.len() > most {
        let what = format!(
            "holds {} items, and at most {} are allowed",
            count(listed.len()),
            count(most)
        );
        return Err(refused(at, &what));
    }
    let numbered = listed.iter().enumerate();
    Ok(numbered
        .map(|(i, value)| (format!("{} {}", at, i + 1), value))
        .collect())
}

/// Whether `text` has more than `most` characters.
pub fn longer_than(text: &str, most: usize) -> bool {
    text.len() > most && text.chars().nth(most).is_some()
}

fn moment(text: &str) -> Option<DateTime<Utc>> {
    let found = DateTime::parse_from_rfc3339(text)
        .map(|at| at.with_timezone(&Utc))
        .ok()
        .or_else(|| {
            let text = text.replacen(' ', "T", 1);
            NaiveDateTime::parse_from_str(&text, "%Y-%m-%dT%H:%M:%S%.f")
                .ok()
                .or_else(|| {
                    let day = NaiveDate::parse_from_str(&text, "%Y-%m-%d").ok()?;
                    Some(day.and_time(NaiveTime::MIN))
                })
                .map(|at| at.and_utc())
        })?;
    // The tables sort times as text, which holds for years of four digits.
    (1970..=9999)
        .contains(&chrono::Datelike::year(&found))
        .then_some(found)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::transfer::mask::tests::knowing;
    use serde_json::json;

    fn sentence<T>(result: Checked<T>) -> String {
        match result {
            Err(Stop::Refused(why)) => why,
            Err(Stop::Failed(error)) => panic!("{}", error),
            Ok(_) => panic!("not refused"),
        }
    }

    #[test]
    fn a_value_of_another_type_is_refused_and_named() {
        let masker = knowing(&[]);
        let value = json!({"n": 5, "t": "abcd", "l": {}, "f": "true", "at": "soon", "w": [1]});
        let f = Fields::of(&value, "bot 2", &masker).unwrap();
        assert_eq!(
            sentence(f.text("n", "name", 9)),
            "The file's bot 2 name is not text, so nothing was imported."
        );
        assert_eq!(
            sentence(f.text("t", "name", 3)),
            "The file's bot 2 name is longer than 3 characters, so nothing was imported."
        );
        assert_eq!(f.text("t", "name", 4).unwrap(), "abcd");
        assert!(sentence(f.items("l", "skills", 3)).contains("bot 2 skills is not a list"));
        let hidden = json!({"t": "Buy\u{202e} 5"});
        let hidden = Fields::of(&hidden, "bot 2", &masker).unwrap();
        assert_eq!(hidden.text("t", "name", 9).unwrap(), "Buy 5");
        assert!(sentence(f.flag("f", "switch")).contains("is not true or false"));
        assert!(sentence(f.moment("at", "time")).contains("is not a time"));
        assert!(sentence(f.names("w", "tools", 3)).contains("is not a list of names"));
        assert!(sentence(f.required("none", "symbol", 3)).contains("is empty"));
        assert!(sentence(items(Some(&json!([1, 2, 3])), "calls", 2))
            .contains("calls holds 3 items, and at most 2 are allowed"));
    }

    #[test]
    fn a_time_is_read_with_and_without_its_zone() {
        for (text, read) in [
            ("2026-12-03T04:05:06+00:00", "2026-12-03 04:05:06"),
            (
                "2026-12-03T04:05:06.250000+05:30",
                "2026-12-02 22:35:06.250",
            ),
            ("2026-12-03T04:05:06Z", "2026-12-03 04:05:06"),
            ("2026-12-03T04:05:06", "2026-12-03 04:05:06"),
            ("2026-12-03 04:05:06", "2026-12-03 04:05:06"),
            ("2026-12-03", "2026-12-03 00:00:00"),
        ] {
            assert_eq!(moment(text).unwrap().naive_utc().to_string(), read);
        }
        for no in ["", "12/03/2026", "+12026-12-03T04:05:06Z", "0001-01-01"] {
            assert!(moment(no).is_none(), "{}", no);
        }
    }

    #[test]
    fn the_values_are_counted_before_they_are_made() {
        assert_eq!(
            values_in(br#"{"a": [1, 2, {"b": "x,y:[{\","}], "c": null}"#),
            10
        );
        let mut left = 4;
        let refusal = sentence(json(b"[0,0,0,0,0]", "list", &mut left));
        assert!(
            refusal.contains("more than 3,000,000 values"),
            "{}",
            refusal
        );
        assert_eq!(left, 4);
        assert!(json(b"\xef\xbb\xbf[0]", "list", &mut left).is_ok());
        assert!(sentence(json(b"[0", "list", &mut left)).contains("list is not JSON"));
    }

    #[test]
    fn a_field_named_like_a_key_refuses_the_file() {
        for name in [
            "api_key",
            "Authorization",
            "broker_password",
            "totp",
            "MPIN",
            "session_id",
        ] {
            let value = json!({"bots": [{"profile": {name: "x"}}]});
            let why = sentence(no_credentials(&value, &[]));
            assert!(why.contains(name), "{}", why);
        }
        let plain = json!({"opinion": 1, "description": 2, "may_trade": 3, "spinner": 4});
        no_credentials(&plain, &[]).unwrap();
        let tools = json!({"tool_permissions": {"get_token_info": "ask"}, "name": "x"});
        no_credentials(&tools, &["tool_permissions"]).unwrap();
        assert!(no_credentials(&tools, &[]).is_err());
    }
}
