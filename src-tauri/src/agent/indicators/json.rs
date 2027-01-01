//! A JSON value that keeps its keys in the order they were written.
//!
//! The web builds every indicator result as a Python dict and dumps it, so
//! the model reads `indicator`, `category`, `description`, `params_used`, ...
//! in that order. `serde_json::Value` sorts object keys (the crate is built
//! without `preserve_order`, which the `/api/v1` contract relies on), so the
//! results are built as this type and serialised from it directly
//! (`ToolOutcome::json_ordered`).

use serde::de::{Deserialize, Deserializer, MapAccess, SeqAccess, Visitor};
use serde::ser::{Serialize, SerializeMap, SerializeSeq, Serializer};

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Json {
    Null,
    Bool(bool),
    Int(i64),
    /// A float; NaN and the infinities serialise as `null`, as the web's
    /// `json_safe` renders them.
    Num(f64),
    Str(String),
    Arr(Vec<Json>),
    Obj(Vec<(String, Json)>),
}

impl Json {
    pub(crate) fn str(text: impl Into<String>) -> Self {
        Json::Str(text.into())
    }

    /// An object from `(key, value)` pairs, in the order given.
    pub(crate) fn obj<K: Into<String>>(pairs: impl IntoIterator<Item = (K, Json)>) -> Self {
        Json::Obj(pairs.into_iter().map(|(k, v)| (k.into(), v)).collect())
    }

    /// A `serde_json::Value` as this type, keys in the value's own order.
    pub(crate) fn from_value(value: &serde_json::Value) -> Self {
        use serde_json::Value;
        match value {
            Value::Null => Json::Null,
            Value::Bool(b) => Json::Bool(*b),
            Value::Number(n) => match n.as_i64() {
                Some(i) => Json::Int(i),
                None => Json::Num(n.as_f64().unwrap_or(f64::NAN)),
            },
            Value::String(s) => Json::Str(s.clone()),
            Value::Array(items) => Json::Arr(items.iter().map(Json::from_value).collect()),
            Value::Object(map) => {
                Json::obj(map.iter().map(|(k, v)| (k.clone(), Json::from_value(v))))
            }
        }
    }

    /// Set `key`, in place when it is already present (a Python dict
    /// assignment), at the end otherwise.
    pub(crate) fn set(&mut self, key: &str, value: Json) {
        if let Json::Obj(pairs) = self {
            match pairs.iter_mut().find(|(k, _)| k == key) {
                Some(slot) => slot.1 = value,
                None => pairs.push((key.to_string(), value)),
            }
        }
    }

    /// The value under `key` in an object.
    pub(crate) fn get(&self, key: &str) -> Option<&Json> {
        match self {
            Json::Obj(pairs) => pairs.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }
}

impl Serialize for Json {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Json::Null => serializer.serialize_unit(),
            Json::Bool(b) => serializer.serialize_bool(*b),
            Json::Int(v) => serializer.serialize_i64(*v),
            Json::Num(v) if v.is_finite() => serializer.serialize_f64(*v),
            Json::Num(_) => serializer.serialize_unit(),
            Json::Str(s) => serializer.serialize_str(s),
            Json::Arr(items) => {
                let mut seq = serializer.serialize_seq(Some(items.len()))?;
                for item in items {
                    seq.serialize_element(item)?;
                }
                seq.end()
            }
            Json::Obj(pairs) => {
                let mut map = serializer.serialize_map(Some(pairs.len()))?;
                for (k, v) in pairs {
                    map.serialize_entry(k, v)?;
                }
                map.end()
            }
        }
    }
}

/// Read from text with every object's keys in the order they stand there.
impl<'de> Deserialize<'de> for Json {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_any(ReadJson)
    }
}

struct ReadJson;

impl<'de> Visitor<'de> for ReadJson {
    type Value = Json;

    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("a JSON value")
    }

    fn visit_unit<E>(self) -> Result<Json, E> {
        Ok(Json::Null)
    }

    fn visit_bool<E>(self, v: bool) -> Result<Json, E> {
        Ok(Json::Bool(v))
    }

    fn visit_i64<E>(self, v: i64) -> Result<Json, E> {
        Ok(Json::Int(v))
    }

    fn visit_u64<E>(self, v: u64) -> Result<Json, E> {
        Ok(i64::try_from(v).map_or(Json::Num(v as f64), Json::Int))
    }

    fn visit_f64<E>(self, v: f64) -> Result<Json, E> {
        Ok(Json::Num(v))
    }

    fn visit_str<E>(self, v: &str) -> Result<Json, E> {
        Ok(Json::str(v))
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Json, A::Error> {
        let mut items = Vec::new();
        while let Some(item) = seq.next_element()? {
            items.push(item);
        }
        Ok(Json::Arr(items))
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Json, A::Error> {
        let mut pairs = Vec::new();
        while let Some(pair) = map.next_entry()? {
            pairs.push(pair);
        }
        Ok(Json::Obj(pairs))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_keep_their_order_and_set_replaces_in_place() {
        let mut j = Json::obj([("b", Json::Int(1)), ("a", Json::Num(f64::NAN))]);
        j.set("b", Json::Bool(true));
        j.set("c", Json::str("x"));
        assert_eq!(
            serde_json::to_string(&j).expect("serialises"),
            r#"{"b":true,"a":null,"c":"x"}"#
        );
        assert_eq!(j.get("c"), Some(&Json::str("x")));
    }

    #[test]
    fn text_is_read_with_its_keys_in_their_own_order() {
        let text = r#"{"z":[1,2.5,null,true],"a":{"k":"v","b":18446744073709551615}}"#;
        let read: Json = serde_json::from_str(text).expect("JSON");
        assert_eq!(
            serde_json::to_string(&read).expect("serialises"),
            r#"{"z":[1,2.5,null,true],"a":{"k":"v","b":1.8446744073709552e+19}}"#
        );
        assert!(serde_json::from_str::<Json>("{\"a\":").is_err());
    }
}
