//! Every key out of a text of an agent file, whichever way the file goes.
//!
//! SECURITY: two things are hidden. What looks like a key, as everywhere in
//! the Agent (`memory::text::mask`), and **every value this OpenAlgo has
//! saved**, whatever it looks like: a broker's key may be six letters and two
//! digits. The list of saved values is the one chart sync searches for
//! (`chart_sync::credentials`), which is read strictly and fails closed: a
//! saved value that cannot be read, or an app that is locked, means no file
//! is written and none is read.

use crate::agent::bots::memory::text::mask;
use crate::agent::redact::REDACTED;
use crate::state::AppState;
use crate::trading::chart_sync::credentials::{self, Held};
use regex::{NoExpand, Regex, RegexBuilder};
use serde_json::{Map, Value};
use std::collections::BTreeSet;

/// Room for the compiled list of saved values. A few hundred values of a few
/// thousand characters fit; more refuses the file.
const MAX_COMPILED_BYTES: usize = 64 << 20;

/// What the trader is told when the saved values cannot be read.
pub const UNREADABLE: &str = "OpenAlgo could not read its saved keys, so it cannot make sure that none of them is in the file. Nothing was exported or imported. Restart OpenAlgo and try again.";

/// What stands for a key in the head of a `SKILL.md`. The head is YAML, where
/// a value that starts with `[` is a list and no text.
const REDACTED_IN_A_HEAD: &str = "(redacted)";

/// Hides every key in a text.
pub struct Masker {
    /// The saved values, and how each is written inside JSON or an address.
    saved: Option<Regex>,
}

impl Masker {
    /// With the values saved now. None when they cannot all be read.
    pub fn read(app: &AppState) -> Option<Masker> {
        Masker::of(&credentials::held(app).ok()?)
    }

    fn of(held: &Held) -> Option<Masker> {
        let mut written: BTreeSet<String> = BTreeSet::new();
        for value in held.values() {
            let json = serde_json::to_string(value).ok()?;
            let inside = json.trim_start_matches('"');
            written.insert(inside.strip_suffix('"').unwrap_or(inside).to_string());
            written.insert(url::form_urlencoded::byte_serialize(value.as_bytes()).collect());
            written.insert(value.to_string());
        }
        if written.is_empty() {
            return Some(Masker { saved: None });
        }
        // Longest first, so a value that starts another never leaves its end.
        let mut longest: Vec<String> = written.iter().map(|v| regex::escape(v)).collect();
        longest.sort_by_key(|value| std::cmp::Reverse(value.len()));
        RegexBuilder::new(&longest.join("|"))
            .size_limit(MAX_COMPILED_BYTES)
            .build()
            .ok()
            .map(|saved| Masker { saved: Some(saved) })
    }

    /// `text` without a key. Masking a masked text changes nothing.
    pub fn text(&self, text: &str) -> String {
        match &self.saved {
            Some(saved) => mask(&saved.replace_all(text, NoExpand(REDACTED))),
            None => mask(text),
        }
    }

    /// A page of a skill without a key. Its head can be read again, also when
    /// all that describes the skill was a key.
    pub fn page(&self, text: &str) -> String {
        let masked = self.text(text);
        let after = masked.strip_prefix("---");
        let Some(end) = after.and_then(|rest| rest.find("\n---")) else {
            return masked;
        };
        let (head, rest) = masked.split_at("---".len() + end);
        format!("{}{}", head.replace(REDACTED, REDACTED_IN_A_HEAD), rest)
    }

    pub fn optional(&self, text: Option<&str>) -> Option<String> {
        text.map(|t| self.text(t))
    }

    /// Whether `text` holds a key.
    pub fn hides(&self, text: &str) -> bool {
        self.text(text) != text
    }

    /// `value` with every text in it masked, the names of its fields too.
    pub fn json(&self, value: &Value) -> Value {
        match value {
            Value::String(text) => Value::String(self.text(text)),
            Value::Array(items) => items.iter().map(|item| self.json(item)).collect(),
            Value::Object(fields) => {
                let masked = fields.iter().map(|(k, v)| (self.text(k), self.json(v)));
                Value::Object(masked.collect::<Map<String, Value>>())
            }
            Value::Number(number) if self.hides(&number.to_string()) => REDACTED.into(),
            other => other.clone(),
        }
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::trading::chart_sync::credentials::Kind;
    use serde_json::json;

    /// A masker that knows `values`.
    pub fn knowing(values: &[&str]) -> Masker {
        let pairs: Vec<(Kind, &str)> = values.iter().map(|v| (Kind::BrokerKey, *v)).collect();
        Masker::of(&Held::of(&pairs)).unwrap()
    }

    #[test]
    fn a_saved_value_is_hidden_whatever_it_looks_like() {
        let masker = knowing(&["quiet-river", "quiet-river-long", "a\"b\\c d+e"]);
        for (text, kept) in [
            ("use quiet-river now", "use [redacted] now"),
            ("quiet-river-long", "[redacted]"),
            (r#"{"k": "a\"b\\c d+e"}"#, r#"{"k": "[redacted]"}"#),
            (
                "https://x.test/?k=a%22b%5Cc+d%2Be",
                "https://x.test/?k=[redacted]",
            ),
            ("a\"b\\c d+e", "[redacted]"),
            ("NIFTY expiry day", "NIFTY expiry day"),
        ] {
            assert_eq!(masker.text(text), kept);
            assert_eq!(masker.text(kept), kept, "masked twice");
        }
        assert!(masker.hides("my quiet-river"));
        assert!(!masker.hides("my river"));
    }

    #[test]
    fn a_shape_is_hidden_with_no_value_saved() {
        let key = ["sk-", "abcdefghijklmnop0123"].concat();
        assert_eq!(knowing(&[]).text(&key), "[redacted]");
    }

    #[test]
    fn the_head_of_a_skill_stays_one_that_can_be_read() {
        let masker = knowing(&["quiet-river"]);
        let page = |key: &str, said: &str| {
            format!(
                "---\nname: plan\ndescription: {}\n---\n\nUse {}.\n",
                key, said
            )
        };
        let kept = masker.page(&page("quiet-river", "quiet-river"));
        assert_eq!(kept, page("(redacted)", "[redacted]"));
        assert_eq!(masker.page(&kept), kept, "masked twice");
        assert_eq!(masker.page("Use quiet-river."), "Use [redacted].");
    }

    #[test]
    fn json_is_masked_in_its_names_texts_and_numbers() {
        let masker = knowing(&["quiet-river", "12345678"]);
        assert_eq!(
            masker.json(&json!({"quiet-river": [{"a": "quiet-river"}, 12345678, 5, null, true]})),
            json!({"[redacted]": [{"a": "[redacted]"}, "[redacted]", 5, null, true]})
        );
    }
}
