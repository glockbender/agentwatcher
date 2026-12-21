//! `agent-watch-feed-key verify`, which the Mac's release probe runs on a published feed: it takes
//! the feed its own `sign` signed and refuses a changed one, another key's, or none.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// RFC 8032's first test key, as the unit tests of `update_feed` use it.
const SEED: &str = "nWGxne/9WmC6hEr0kuwsxERJxWl7MmkZcDusAxyuf2A=";
const PUBLIC: &str = "11qYAYKxCrfVS/7TyWQHOg7hcvPapiMlrwIaaPcHURo=";

fn tool(arguments: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_agent-watch-feed-key"))
        .args(arguments)
        .output()
        .unwrap()
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).trim().to_owned()
}

/// A folder of its own for each test, holding the key and a feed that `sign` has signed.
fn signed_feed(name: &str) -> (PathBuf, PathBuf) {
    let folder = std::env::temp_dir().join(format!(
        "agent-watch-feed-key-{name}-{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&folder);
    fs::create_dir_all(&folder).unwrap();
    let key = folder.join("key");
    fs::write(&key, SEED).unwrap();
    let feed = folder.join("releases.win.json");
    fs::write(&feed, br#"{"Assets":[]}"#).unwrap();
    let signed = tool(&["sign", path(&key), path(&feed)]);
    assert!(signed.status.success(), "{}", text(&signed.stderr));
    (folder, feed)
}

fn path(file: &Path) -> &str {
    file.to_str().unwrap()
}

#[test]
fn a_feed_signed_by_the_key_is_verified() {
    let (folder, feed) = signed_feed("verified");
    let answer = tool(&["verify", PUBLIC, path(&feed)]);
    assert_eq!(answer.status.code(), Some(0));
    assert_eq!(text(&answer.stdout), "verified");
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn a_changed_feed_or_another_key_is_refused_in_the_update_windows_words() {
    let (folder, feed) = signed_feed("refused");
    let other_key = folder.join("other key");
    fs::write(&other_key, "BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc=").unwrap();
    let other_public = text(&tool(&["public", path(&other_key)]).stdout);
    let other = tool(&["verify", &other_public, path(&feed)]);
    assert_eq!(other.status.code(), Some(1));
    assert_eq!(
        text(&other.stderr),
        "The update feed is not signed by Agent Watch's key, so it was not used."
    );
    fs::write(&feed, br#"{"Assets":[ ]}"#).unwrap();
    let changed = tool(&["verify", PUBLIC, path(&feed)]);
    assert_eq!(changed.status.code(), Some(1));
    assert!(changed.stdout.is_empty());
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn a_feed_without_its_signature_file_or_a_broken_key_is_refused() {
    let (folder, feed) = signed_feed("missing");
    fs::remove_file(folder.join("releases.win.json.sig")).unwrap();
    let unsigned = tool(&["verify", PUBLIC, path(&feed)]);
    assert_eq!(unsigned.status.code(), Some(1));
    assert!(text(&unsigned.stderr).contains("releases.win.json.sig"));
    let broken = tool(&["verify", "Zm9v", path(&feed)]);
    assert_eq!(broken.status.code(), Some(1));
    fs::remove_dir_all(folder).unwrap();
}
