//! JSON written as text, read with nothing left out.

use super::{replaced, Pattern};
use regex::Regex;
use serde::de::{Deserialize, Deserializer, MapAccess, SeqAccess, Visitor};
use serde_json::{Map, Value};
use std::fmt;
use std::sync::LazyLock;

/// A quoted string of JSON, or doubled braces outside one, with whatever
/// Flow looks up between them and the rest of the value they are part of:
/// `-{{qty}}`, `{{lots}}{{lot_size}}`, `{{ltp}} * 1.05`.
static QUOTED_OR_PLACEHOLDER: Pattern = LazyLock::new(|| {
    Regex::new(
        r#"(?x)
        " (?: [^"\\] | \\. )* "
      | [^",:{}\[\]]* (?: \{\{ [^{}]* \}\} [^",:{}\[\]]* )+
        "#,
    )
    .ok()
});

/// `text` as JSON, or `None` when it is not an object or a list. A
/// placeholder where a value would stand, as in `{"quantity": {{quantity}}}`,
/// is read as text with what is beside it, so what stands between its braces
/// is judged too. A
/// repeated key keeps every value it was given, as a list:
/// `serde_json` alone keeps the last, and the text that is saved has them
/// all.
pub fn read(text: &str) -> Option<Value> {
    if !text.trim_start().starts_with(['{', '[']) {
        return None;
    }
    let whole = |text: &str| serde_json::from_str(text).ok().map(|Whole(value)| value);
    whole(text)
        .or_else(|| {
            whole(&replaced(&QUOTED_OR_PLACEHOLDER, text, |c| match &c[0] {
                quoted if quoted.starts_with('"') => quoted.to_string(),
                value => Value::from(value.trim()).to_string(),
            }))
        })
        // A placeholder alone is no JSON.
        .filter(|value| !value.is_string())
}

struct Whole(Value);

impl<'de> Deserialize<'de> for Whole {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        from.deserialize_any(Reader)
    }
}

struct Reader;

impl<'de> Visitor<'de> for Reader {
    type Value = Whole;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a JSON value")
    }

    fn visit_unit<E>(self) -> Result<Whole, E> {
        Ok(Whole(Value::Null))
    }

    fn visit_bool<E>(self, value: bool) -> Result<Whole, E> {
        Ok(Whole(value.into()))
    }

    fn visit_i64<E>(self, value: i64) -> Result<Whole, E> {
        Ok(Whole(value.into()))
    }

    fn visit_u64<E>(self, value: u64) -> Result<Whole, E> {
        Ok(Whole(value.into()))
    }

    fn visit_f64<E>(self, value: f64) -> Result<Whole, E> {
        Ok(Whole(value.into()))
    }

    fn visit_str<E>(self, value: &str) -> Result<Whole, E> {
        Ok(Whole(value.into()))
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut from: A) -> Result<Whole, A::Error> {
        let mut items = Vec::new();
        while let Some(Whole(item)) = from.next_element()? {
            items.push(item);
        }
        Ok(Whole(Value::Array(items)))
    }

    fn visit_map<A: MapAccess<'de>>(self, mut from: A) -> Result<Whole, A::Error> {
        let mut fields = Map::new();
        while let Some((key, Whole(value))) = from.next_entry::<String, Whole>()? {
            match fields.get_mut(&key) {
                Some(Value::Array(values)) => values.push(value),
                Some(first) => *first = Value::Array(vec![first.take(), value]),
                None => {
                    fields.insert(key, value);
                }
            }
        }
        Ok(Whole(Value::Object(fields)))
    }
}
