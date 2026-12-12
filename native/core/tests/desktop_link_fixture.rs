//! A desktop client's link to its own session, against what the Swift app's
//! `DesktopSessionLink` builds: `Fixtures/DesktopLink/links.json`, recorded by
//! `DesktopLinkFixtureTests`.

use std::path::PathBuf;

use agent_watch_core::desktop_session_link::{claude, codex};
use serde_json::Value;

fn fixture() -> Value {
    let path =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../Fixtures/DesktopLink/links.json");
    serde_json::from_slice(&std::fs::read(path).expect("the fixture")).expect("JSON")
}

fn cases<'a>(fixture: &'a Value, key: &str) -> &'a Vec<Value> {
    fixture[key].as_array().expect("cases")
}

#[test]
fn every_claude_app_link_is_as_in_swift() {
    let fixture = fixture();
    let claude_cases = cases(&fixture, "claude");
    assert_eq!(claude_cases.len(), 17);
    for case in claude_cases {
        let id = case["desktopSessionID"].as_str().expect("id");
        assert_eq!(claude(id).as_deref(), case["link"].as_str(), "{id:?}");
    }
}

/// Swift reads a thread's identifier with `Character.isHexDigit`, which takes fullwidth digits
/// and letters too, and then percent-encodes them into the address; the core takes ASCII hex
/// digits alone. Swift counts the last 36 characters, the core the last 36 bytes, so a prepended
/// character that joins the thread's first digit into one character hides it from Swift alone.
/// Codex names its files in ASCII.
const KNOWN: &[&str] = &[
    "rollout-０１９a２b３c-４d５e-７f６０-８a９b-０c１d２e３f４a５b",
    "rollout-019\u{FF41}2b3c-4d5e-7f60-8\u{FF41}9b-0c1d2e3f4\u{FF41}5b",
    "rollout-\u{0600}019a2b3c-4d5e-7f60-8a9b-0c1d2e3f4a5b",
];

#[test]
fn every_chatgpt_link_is_as_in_swift() {
    let fixture = fixture();
    let codex_cases = cases(&fixture, "codex");
    assert_eq!(codex_cases.len(), 15);
    let mut differences = Vec::new();
    for case in codex_cases {
        let stem = case["stem"].as_str().expect("stem");
        let label = case["sessionLabel"].as_str().expect("label");
        if codex(stem, label).as_deref() != case["link"].as_str() {
            differences.push(stem);
        }
    }
    assert_eq!(differences, KNOWN);
}
