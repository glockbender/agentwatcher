//! A JSON value as the socket carries it, and the two rules every JSON this crate reads is
//! read by: a key written twice keeps its first value, and a whole number may be written with
//! a fraction.
//!
//! The Swift app decodes every number as a double (`JSONValue.number(Double)`), so this type
//! holds one too: a payload has to mean the same thing on both sides, and an integer kept
//! exact here would compare unequal to the double the app makes of it.

use std::collections::BTreeMap;
use std::fmt;

use serde::de::{self, MapAccess, SeqAccess, Visitor};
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
    pub(crate) fn is_string(&self) -> bool {
        matches!(self, Self::String(_))
    }

    pub(crate) fn is_number(&self) -> bool {
        matches!(self, Self::Number(_))
    }

    pub(crate) fn is_bool(&self) -> bool {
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

    /// The object these bytes spell, a byte order mark before them passed over as Swift's
    /// `JSONDecoder` does, or `None` for anything that is not a JSON object: how a hook's payload
    /// is read.
    pub fn object_from_bytes(bytes: &[u8]) -> Option<Self> {
        serde_json::from_slice::<Self>(without_byte_order_mark(bytes))
            .ok()
            .filter(|value| value.as_object().is_some())
    }
}

/// 2^53: up to it every whole double is also a whole number an `i64` holds exactly.
const TWO_TO_THE_53: f64 = 9_007_199_254_740_992.0;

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
            // Minus zero is not: Swift writes it `-0` (measured on macOS 27.2).
            Self::Number(number)
                if number.fract() == 0.0
                    && number.abs() <= TWO_TO_THE_53
                    && !(*number == 0.0 && number.is_sign_negative()) =>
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
        FirstValueWins::deserialize(deserializer).map(|FirstValueWins(value)| Self::held(value))
    }
}

impl JsonValue {
    /// What was read, as the app holds it: every number a double, whatever it was written as.
    fn held(value: serde_json::Value) -> Self {
        match value {
            serde_json::Value::Object(fields) => Self::Object(
                fields
                    .into_iter()
                    .map(|(key, value)| (key, Self::held(value)))
                    .collect(),
            ),
            serde_json::Value::Array(items) => {
                Self::Array(items.into_iter().map(Self::held).collect())
            }
            serde_json::Value::String(text) => Self::String(text),
            // A number is always one a double can stand for: this crate reads JSON without
            // arbitrary precision.
            serde_json::Value::Number(number) => number.as_f64().map_or(Self::Null, Self::Number),
            serde_json::Value::Bool(flag) => Self::Bool(flag),
            serde_json::Value::Null => Self::Null,
        }
    }
}

/// `bytes` without the UTF-8 byte order mark before them, which every reader here passes over, as
/// Swift's decoders do.
pub(crate) fn without_byte_order_mark(bytes: &[u8]) -> &[u8] {
    bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes)
}

/// A message's JSON as the Swift decoder holds it before it reads a request out of it.
/// Measured on macOS 27.2: a key written twice keeps its first value, at any depth. Integers
/// stay as they were written, unlike in `JsonValue`, because an integer field reads them exactly.
pub(crate) struct FirstValueWins(pub(crate) serde_json::Value);

impl<'de> Deserialize<'de> for FirstValueWins {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer
            .deserialize_any(FirstValueWinsVisitor)
            .map(Self)
    }
}

struct FirstValueWinsVisitor;

impl<'de> Visitor<'de> for FirstValueWinsVisitor {
    type Value = serde_json::Value;

    fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str("a JSON value")
    }

    fn visit_bool<E>(self, flag: bool) -> Result<Self::Value, E> {
        Ok(flag.into())
    }

    fn visit_i64<E>(self, number: i64) -> Result<Self::Value, E> {
        Ok(number.into())
    }

    fn visit_u64<E>(self, number: u64) -> Result<Self::Value, E> {
        Ok(number.into())
    }

    fn visit_f64<E: de::Error>(self, number: f64) -> Result<Self::Value, E> {
        serde_json::Number::from_f64(number)
            .map(serde_json::Value::Number)
            .ok_or_else(|| E::custom("a number that is not finite"))
    }

    fn visit_str<E>(self, text: &str) -> Result<Self::Value, E> {
        Ok(text.into())
    }

    fn visit_string<E>(self, text: String) -> Result<Self::Value, E> {
        Ok(text.into())
    }

    fn visit_unit<E>(self) -> Result<Self::Value, E> {
        Ok(serde_json::Value::Null)
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut sequence: A) -> Result<Self::Value, A::Error> {
        let mut items = Vec::new();
        while let Some(FirstValueWins(item)) = sequence.next_element()? {
            items.push(item);
        }
        Ok(serde_json::Value::Array(items))
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
        let mut fields = serde_json::Map::new();
        while let Some((key, FirstValueWins(value))) = map.next_entry::<String, FirstValueWins>()? {
            fields.entry(key).or_insert(value);
        }
        Ok(serde_json::Value::Object(fields))
    }
}

/// The named fields of an object, each keeping its first value, and nothing of the others: they
/// are passed over without being built, so one nested deeper than this crate reads
/// (`foreign_json`) costs only itself.
pub(crate) struct NamedFields<'n>(pub(crate) &'n [&'n str]);

impl<'de> de::DeserializeSeed<'de> for NamedFields<'_> {
    type Value = serde_json::Map<String, serde_json::Value>;

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Self::Value, D::Error> {
        deserializer.deserialize_map(self)
    }
}

impl<'de> Visitor<'de> for NamedFields<'_> {
    type Value = serde_json::Map<String, serde_json::Value>;

    fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str("a JSON object")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
        let mut fields = serde_json::Map::new();
        while let Some(key) = map.next_key::<String>()? {
            if self.0.contains(&key.as_str()) && !fields.contains_key(&key) {
                let FirstValueWins(value) = map.next_value()?;
                fields.insert(key, value);
            } else {
                map.next_value::<de::IgnoredAny>()?;
            }
        }
        Ok(fields)
    }
}

/// An integer field as the Swift decoder reads one. Measured on macOS 27.2: it takes an integer
/// the field can hold and, below 2^53, a whole number written with a fraction or an exponent,
/// so `42.0` and `4.2e1` are 42; not `42.5`, not `"42"`.
pub(crate) mod whole_number {
    use std::fmt;
    use std::marker::PhantomData;

    use serde::de::{Error, Unexpected, Visitor};
    use serde::{Deserialize, Deserializer};

    pub fn required<'de, D, T>(deserializer: D) -> Result<T, D::Error>
    where
        D: Deserializer<'de>,
        T: TryFrom<i64> + TryFrom<u64>,
    {
        deserializer.deserialize_any(WholeNumber(PhantomData))
    }

    pub fn optional<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
    where
        D: Deserializer<'de>,
        T: TryFrom<i64> + TryFrom<u64>,
    {
        Ok(Option::<Whole<T>>::deserialize(deserializer)?.map(|Whole(number)| number))
    }

    struct Whole<T>(T);

    impl<'de, T: TryFrom<i64> + TryFrom<u64>> Deserialize<'de> for Whole<T> {
        fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
            required(deserializer).map(Whole)
        }
    }

    struct WholeNumber<T>(PhantomData<T>);

    impl<T: TryFrom<i64> + TryFrom<u64>> Visitor<'_> for WholeNumber<T> {
        type Value = T;

        fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
            formatter.write_str("a whole number the field can hold")
        }

        fn visit_i64<E: Error>(self, number: i64) -> Result<T, E> {
            <T as TryFrom<i64>>::try_from(number)
                .map_err(|_| E::invalid_value(Unexpected::Signed(number), &self))
        }

        fn visit_u64<E: Error>(self, number: u64) -> Result<T, E> {
            <T as TryFrom<u64>>::try_from(number)
                .map_err(|_| E::invalid_value(Unexpected::Unsigned(number), &self))
        }

        // Below 2^53 the double the parser made of a whole number is that number, and it fits
        // an `i64` exactly. From there on a double may stand for a neighbour: Swift read
        // `9007199254740993.0` as itself, which no double holds, so a number written with a
        // fraction or an exponent is refused there rather than read as another one.
        #[expect(
            clippy::cast_possible_truncation,
            reason = "a whole number below where a double stops being exact"
        )]
        fn visit_f64<E: Error>(self, number: f64) -> Result<T, E> {
            if number.fract() == 0.0 && number.abs() < super::TWO_TO_THE_53 {
                self.visit_i64(number as i64)
            } else {
                Err(E::invalid_value(Unexpected::Float(number), &self))
            }
        }
    }
}
