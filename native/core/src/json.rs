//! A JSON value as the socket carries it.
//!
//! The Swift app decodes every number as a double (`JSONValue.number(Double)`), so this type
//! holds one too: a payload has to mean the same thing on both sides, and an integer kept
//! exact here would compare unequal to the double the app makes of it.

use std::collections::BTreeMap;
use std::fmt;

use serde::de::{MapAccess, SeqAccess, Visitor};
use serde::ser::{Error as _, SerializeMap, SerializeSeq};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

#[derive(Debug, Clone, PartialEq)]
pub enum JsonValue {
    /// Sorted by key, so that the same value is always written as the same bytes.
    Object(BTreeMap<String, JsonValue>),
    Array(Vec<JsonValue>),
    String(String),
    Number(f64),
    Bool(bool),
    Null,
}

impl JsonValue {
    pub fn is_string(&self) -> bool {
        matches!(self, Self::String(_))
    }

    pub fn is_number(&self) -> bool {
        matches!(self, Self::Number(_))
    }

    pub fn is_bool(&self) -> bool {
        matches!(self, Self::Bool(_))
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::String(text) => Some(text),
            _ => None,
        }
    }

    pub fn as_object(&self) -> Option<&BTreeMap<String, JsonValue>> {
        match self {
            Self::Object(fields) => Some(fields),
            _ => None,
        }
    }

    /// An object from its fields, for the callers that build a payload rather than parse one.
    pub fn object<const N: usize>(fields: [(&str, JsonValue); N]) -> Self {
        Self::Object(
            fields
                .into_iter()
                .map(|(key, value)| (key.to_owned(), value))
                .collect(),
        )
    }

    pub fn string(text: &str) -> Self {
        Self::String(text.to_owned())
    }
}

/// The largest magnitude below which every whole double is also a whole number an `i64`
/// holds exactly: 2^53.
const LARGEST_EXACT_INTEGER: f64 = 9_007_199_254_740_992.0;

impl Serialize for JsonValue {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Object(fields) => {
                let mut map = serializer.serialize_map(Some(fields.len()))?;
                for (key, value) in fields {
                    map.serialize_entry(key, value)?;
                }
                map.end()
            }
            Self::Array(items) => {
                let mut sequence = serializer.serialize_seq(Some(items.len()))?;
                for item in items {
                    sequence.serialize_element(item)?;
                }
                sequence.end()
            }
            Self::String(text) => serializer.serialize_str(text),
            // Refused rather than written as `null`, which is what Swift's encoder does too:
            // a number that is not one must not arrive as the absence of a value.
            Self::Number(number) if !number.is_finite() => {
                Err(S::Error::custom("a number that is not finite"))
            }
            // A whole number is written without a fraction, as Swift's encoder writes it.
            // Either spelling reads back as the same double; this one keeps a recorded
            // message comparable by eye with one the Swift sender made.
            #[expect(
                clippy::cast_possible_truncation,
                reason = "a whole number no larger than a double holds exactly"
            )]
            Self::Number(number)
                if number.fract() == 0.0 && number.abs() <= LARGEST_EXACT_INTEGER =>
            {
                serializer.serialize_i64(*number as i64)
            }
            Self::Number(number) => serializer.serialize_f64(*number),
            Self::Bool(flag) => serializer.serialize_bool(*flag),
            Self::Null => serializer.serialize_unit(),
        }
    }
}

impl<'de> Deserialize<'de> for JsonValue {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_any(JsonValueVisitor)
    }
}

struct JsonValueVisitor;

// Every number becomes a double, whatever it was written as: that is what the app holds.
#[expect(
    clippy::cast_precision_loss,
    reason = "the app holds every number as a double, and so does this"
)]
impl<'de> Visitor<'de> for JsonValueVisitor {
    type Value = JsonValue;

    fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str("a JSON value")
    }

    fn visit_bool<E>(self, flag: bool) -> Result<JsonValue, E> {
        Ok(JsonValue::Bool(flag))
    }

    fn visit_i64<E>(self, number: i64) -> Result<JsonValue, E> {
        Ok(JsonValue::Number(number as f64))
    }

    fn visit_u64<E>(self, number: u64) -> Result<JsonValue, E> {
        Ok(JsonValue::Number(number as f64))
    }

    fn visit_f64<E>(self, number: f64) -> Result<JsonValue, E> {
        Ok(JsonValue::Number(number))
    }

    fn visit_str<E>(self, text: &str) -> Result<JsonValue, E> {
        Ok(JsonValue::String(text.to_owned()))
    }

    fn visit_string<E>(self, text: String) -> Result<JsonValue, E> {
        Ok(JsonValue::String(text))
    }

    fn visit_unit<E>(self) -> Result<JsonValue, E> {
        Ok(JsonValue::Null)
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut sequence: A) -> Result<JsonValue, A::Error> {
        let mut items = Vec::with_capacity(sequence.size_hint().unwrap_or(0).min(1024));
        while let Some(item) = sequence.next_element()? {
            items.push(item);
        }
        Ok(JsonValue::Array(items))
    }

    /// Measured on macOS 27.2: Swift's decoder keeps the first value of a key written twice, and
    /// so does this one.
    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<JsonValue, A::Error> {
        let mut fields = BTreeMap::new();
        while let Some((key, value)) = map.next_entry::<String, JsonValue>()? {
            fields.entry(key).or_insert(value);
        }
        Ok(JsonValue::Object(fields))
    }
}
