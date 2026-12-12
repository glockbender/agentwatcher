//! The match the waiting chats and the chat catalog filter by, against what Swift's
//! `localizedCaseInsensitiveContains` answered: `Fixtures/Search/contains.json`, recorded by
//! `SearchFixtureTests` on macOS 27.2 with English as the system language.

use std::path::PathBuf;

use agent_watch_core::text::contains_ignoring_case;
use serde_json::Value;

/// Pairs where the core answers otherwise than Swift: Swift finds `1` in `①` and a digit in its
/// keycap (though not `#` in `#️⃣`), and folds a lone iota subscript to `ι` though not one under a
/// letter.
const KNOWN: &[(&str, &str)] = &[
    ("①", "1"),
    ("1\u{FE0F}\u{20E3}", "1"),
    ("\u{345}", "ι"),
    ("ι", "\u{345}"),
    ("2\u{FE0F}\u{20E3}", "2"),
];

#[test]
fn every_match_is_as_in_swift() {
    let path =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../Fixtures/Search/contains.json");
    let recording: Value =
        serde_json::from_slice(&std::fs::read(&path).expect("the fixture")).expect("JSON");
    let cases = recording["cases"].as_array().expect("cases");
    assert_eq!(cases.len(), 136);
    let mut differences = Vec::new();
    for case in cases {
        let text = case["text"].as_str().expect("text");
        let needle = case["needle"].as_str().expect("needle");
        let swift = case["contains"].as_bool().expect("contains");
        if contains_ignoring_case(text, needle) != swift {
            differences.push((text, needle));
        }
    }
    assert_eq!(
        differences, KNOWN,
        "the pairs where the core and Swift differ"
    );
}
