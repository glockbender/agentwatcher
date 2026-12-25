//! A desktop client's link to its own session, against `Fixtures/DesktopLink/links.json`, which
//! `DesktopLinkFixtureTests` records over the bridge.

mod support;

use agent_watch_core::desktop_session_link::{claude, codex};
use serde_json::Value;

fn fixture() -> Value {
    let path = support::fixture("DesktopLink/links.json");
    serde_json::from_slice(&std::fs::read(path).expect("the fixture")).expect("JSON")
}

fn cases<'a>(fixture: &'a Value, key: &str) -> &'a Vec<Value> {
    fixture[key].as_array().expect("cases")
}

#[test]
fn every_claude_app_link_is_as_recorded() {
    let fixture = fixture();
    let claude_cases = cases(&fixture, "claude");
    assert_eq!(claude_cases.len(), 17);
    for case in claude_cases {
        let id = case["desktopSessionID"].as_str().expect("id");
        assert_eq!(claude(id).as_deref(), case["link"].as_str(), "{id:?}");
    }
}

#[test]
fn every_chatgpt_link_is_as_recorded() {
    let fixture = fixture();
    let codex_cases = cases(&fixture, "codex");
    assert_eq!(codex_cases.len(), 15);
    for case in codex_cases {
        let stem = case["stem"].as_str().expect("stem");
        let label = case["sessionLabel"].as_str().expect("label");
        assert_eq!(
            codex(stem, label).as_deref(),
            case["link"].as_str(),
            "{stem:?}"
        );
    }
}
