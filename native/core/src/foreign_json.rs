//! JSON another product wrote, read without trusting its shape.
//!
//! A transcript line and Claude Code's record of a process are files of other products:
//! undocumented, and changed before. Every value is therefore asked for by the type the rule
//! needs, and anything else is simply not there. The whole of that asking is in this file, so
//! that a correction to how one kind of value is read lands in one place.
//!
//! The Swift app reads these files with a parser that hands numbers and booleans back as one
//! kind of value, and the casts below follow what it does: a number that is exactly 0 or 1
//! answers as a boolean, and a boolean answers as the number 1 or 0. A key written twice
//! keeps its first value, and a byte order mark before the text is passed over.
//!
//! One thing differs. The Swift parser reads a value nested 512 levels deep and this one 127:
//! a deeper line is not read at all, and whatever it said is lost with it.

use serde::de::DeserializeSeed;
use serde_json::Value;

use crate::json::{FirstValueWins, NamedFields, without_byte_order_mark};

pub(crate) type Object = serde_json::Map<String, Value>;

/// The value these bytes spell, or `None` when they are not JSON. Measured on macOS 27.2: the
/// Swift app's parser passes over a byte order mark, keeps the first value of a key written
/// twice at any depth, and reads a value nested 512 levels deep.
pub(crate) fn value(bytes: &[u8]) -> Option<Value> {
    serde_json::from_slice(without_byte_order_mark(bytes))
        .ok()
        .map(|FirstValueWins(value)| value)
}

/// The object these bytes spell, or `None` when they spell anything else.
pub(crate) fn object(bytes: &[u8]) -> Option<Object> {
    match value(bytes)? {
        Value::Object(object) => Some(object),
        _ => None,
    }
}

/// The named fields of the object these bytes spell, or `None` when they spell anything else. For
/// a file that holds much besides: what lies in the other fields, however deep, is passed over.
pub(crate) fn fields(bytes: &[u8], names: &[&str]) -> Option<Object> {
    let mut reader = serde_json::Deserializer::from_slice(without_byte_order_mark(bytes));
    let fields = NamedFields(names).deserialize(&mut reader).ok()?;
    reader.end().ok()?;
    Some(fields)
}

pub(crate) fn as_object(value: Option<&Value>) -> Option<&Object> {
    value?.as_object()
}

pub(crate) fn as_str(value: Option<&Value>) -> Option<&str> {
    value?.as_str()
}

pub(crate) fn as_array(value: Option<&Value>) -> Option<&[Value]> {
    value?.as_array().map(Vec::as_slice)
}

/// A list of objects, and only when every item in it is one: a list with anything else among
/// its items is not such a list. Measured on macOS 27.2: the Swift app's cast to a list of
/// objects refuses such a list whole.
pub(crate) fn as_objects(value: Option<&Value>) -> Option<Vec<&Object>> {
    as_array(value)?.iter().map(Value::as_object).collect()
}

/// A boolean, or a number that is exactly 0 or 1. Measured on macOS 27.2: the Swift app's cast
/// to a boolean takes exactly these.
pub(crate) fn as_bool(value: Option<&Value>) -> Option<bool> {
    match value? {
        Value::Bool(flag) => Some(*flag),
        Value::Number(number) => {
            let number = number.as_f64()?;
            #[expect(clippy::float_cmp, reason = "exactly one, not nearly one")]
            if number == 0.0 {
                Some(false)
            } else if number == 1.0 {
                Some(true)
            } else {
                None
            }
        }
        _ => None,
    }
}

/// A number, or a boolean as 1 or 0. Measured on macOS 27.2: the Swift app's cast to a number
/// takes exactly these.
pub(crate) fn as_number(value: Option<&Value>) -> Option<f64> {
    match value? {
        Value::Number(number) => number.as_f64(),
        Value::Bool(flag) => Some(if *flag { 1.0 } else { 0.0 }),
        _ => None,
    }
}

/// Whether the key is missing or holds `null`.
pub(crate) fn is_absent(value: Option<&Value>) -> bool {
    matches!(value, None | Some(Value::Null))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn field(text: &str) -> Value {
        serde_json::from_str(text).expect("a JSON value")
    }

    #[test]
    fn only_an_object_is_read() {
        assert!(object(br#"{"a":1}"#).is_some());
        assert!(object(br"[1]").is_none());
        assert!(object(br#""text""#).is_none());
        assert!(object(b"").is_none());
        assert!(object(br#"{"a":"#).is_none());
    }

    #[test]
    fn a_key_written_twice_keeps_its_first_value() {
        let read = object(br#"{"a":1,"a":2,"m":{"b":"first","b":"second"}}"#).expect("an object");
        assert_eq!(as_number(read.get("a")), Some(1.0));
        assert_eq!(
            as_str(as_object(read.get("m")).and_then(|inner| inner.get("b"))),
            Some("first")
        );
    }

    #[test]
    fn a_byte_order_mark_is_passed_over_and_a_number_no_double_holds_is_not_read() {
        assert!(object(&[&[0xEF, 0xBB, 0xBF], br#"{"a":1}"#.as_slice()].concat()).is_some());
        assert!(object(b"{\"a\":1}\r").is_some());
        assert!(object(br#"{"a":1e999}"#).is_none());
        assert!(object(br#"{"a":NaN}"#).is_none());
    }

    #[test]
    fn a_named_field_is_read_whatever_the_others_hold() {
        let deep = format!("{}{}", "[".repeat(5_000), "]".repeat(5_000));
        let text = format!(r#"{{"other":{deep},"a":{{"b":1,"b":2}},"a":3}}"#);
        assert!(object(text.as_bytes()).is_none());
        let read = fields(text.as_bytes(), &["a", "missing"]).expect("an object");
        assert_eq!(read.len(), 1);
        assert_eq!(
            as_number(as_object(read.get("a")).and_then(|inner| inner.get("b"))),
            Some(1.0)
        );
        assert!(fields(format!(r#"{{"a":{deep}}}"#).as_bytes(), &["a"]).is_none());
        assert!(fields(br#"{"a":1"#, &["a"]).is_none());
        assert!(fields(br#"{"a":1} {"#, &["a"]).is_none());
        assert!(fields(b"[1]", &["a"]).is_none());
    }

    #[test]
    fn a_line_is_read_only_so_deep() {
        let nested = |depth: usize| format!("{}1{}", "{\"a\":".repeat(depth), "}".repeat(depth));
        assert!(object(nested(127).as_bytes()).is_some());
        assert!(object(nested(128).as_bytes()).is_none());
    }

    #[test]
    fn a_list_of_objects_holds_nothing_else() {
        assert_eq!(
            as_objects(Some(&field(r#"[{"a":1},{}]"#))).map(|list| list.len()),
            Some(2)
        );
        assert_eq!(as_objects(Some(&field(r#"[{"a":1},2]"#))), None);
        assert_eq!(as_objects(Some(&field("[]"))), Some(Vec::new()));
        assert_eq!(as_objects(Some(&field("{}"))), None);
        assert_eq!(as_objects(None), None);
    }

    #[test]
    fn numbers_and_booleans_answer_for_each_other_only_at_zero_and_one() {
        assert_eq!(as_bool(Some(&field("true"))), Some(true));
        assert_eq!(as_bool(Some(&field("1"))), Some(true));
        assert_eq!(as_bool(Some(&field("0.0"))), Some(false));
        assert_eq!(as_bool(Some(&field("2"))), None);
        assert_eq!(as_bool(Some(&field(r#""true""#))), None);
        assert_eq!(as_number(Some(&field("true"))), Some(1.0));
        assert_eq!(as_number(Some(&field("false"))), Some(0.0));
        assert_eq!(as_number(Some(&field("2.5"))), Some(2.5));
        assert_eq!(as_number(Some(&field(r#""2""#))), None);
        assert!(is_absent(None));
        assert!(is_absent(Some(&field("null"))));
        assert!(!is_absent(Some(&field("0"))));
    }
}
