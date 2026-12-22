//! How Swift's `JSONDecoder` reads unusual numbers in a Codex quota record, against the core's
//! `codex_quota`: `Fixtures/CodexQuota/decoding.json`, probed on a Mac.

mod support;

use agent_watch_core::codex_quota::latest_in_tail;
use serde_json::Value;

#[test]
fn every_record_is_kept_or_dropped_as_in_swift() {
    let path = support::fixture("CodexQuota/decoding.json");
    let fixture: Value =
        serde_json::from_slice(&std::fs::read(path).expect("the fixture")).expect("JSON");
    let cases = fixture["cases"].as_array().expect("cases");
    assert_eq!(cases.len(), 12);
    for case in cases {
        let line = case["line"].as_str().expect("line");
        let kept = case["kept"].as_bool().expect("kept");
        let reading = latest_in_tail(line.as_bytes(), "label");
        assert_eq!(reading.is_some(), kept, "{}", case["note"]);
        assert_eq!(
            reading.and_then(|reading| reading.chat_tokens),
            case["tokens"].as_i64(),
            "{}",
            case["note"]
        );
    }
}
