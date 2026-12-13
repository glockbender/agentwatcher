//! A hook's payload read as the Swift sender's `JSONDecoder` reads it: a byte order mark passed
//! over, a key written twice keeping its first value, and anything but an object refused.

use agent_watch_core::json::JsonValue;

#[test]
fn a_payload_is_an_object_with_or_without_a_byte_order_mark() {
    let plain = JsonValue::object_from_bytes(br#"{"a":1,"a":2}"#).expect("an object");
    assert_eq!(
        plain.as_object().and_then(|fields| fields.get("a")),
        Some(&JsonValue::Number(1.0))
    );
    assert_eq!(
        JsonValue::object_from_bytes(b"\xEF\xBB\xBF{\"a\":1}"),
        JsonValue::object_from_bytes(br#"{"a":1}"#)
    );
    for refused in [&b"[1]"[..], b"\"text\"", b"1", b"", b"{", b"\xEF\xBB\xBF"] {
        assert_eq!(JsonValue::object_from_bytes(refused), None);
    }
}
