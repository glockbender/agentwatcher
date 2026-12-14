//! The file style's words against the table a Mac printed (`Fixtures/ByteCount`).

use agent_watch_core::byte_count::file_text;

#[test]
fn every_size_reads_as_byte_count_formatter_printed_it() {
    let text = std::fs::read_to_string("../../Fixtures/ByteCount/file-style.json").unwrap();
    let table: serde_json::Value = serde_json::from_str(&text).unwrap();
    let cases = table["cases"].as_array().unwrap();
    assert!(cases.len() > 30);
    for case in cases {
        let bytes = case["bytes"].as_i64().unwrap();
        assert_eq!(file_text(bytes), case["text"].as_str().unwrap(), "{bytes}");
    }
    assert_eq!(file_text(i64::MIN), "-9.22 EB");
}
