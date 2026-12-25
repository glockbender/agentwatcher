//! The part of the changelog the update window shows.

use agent_watch_core::changelog::{logical_lines, unseen};

const FILE: &str = "# Changelog

What changed for somebody updating Agent Watch.

## [Unreleased]

### Changed

- Something not released yet.

## [0.5.0] - 2026-11-01

### Added

- Five.

## [0.4.0] - 2026-10-12

### Fixed

- Four.

## [0.3.0] - 2026-10-08

- Three.

## [0.1.0] - 2026-09-11

First public build.";

#[test]
fn one_version_behind_sees_only_the_offered_section() {
    assert_eq!(
        unseen(FILE, "0.4.0", "0.5.0").as_deref(),
        Some("## [0.5.0] - 2026-11-01\n\n### Added\n\n- Five.")
    );
}

#[test]
fn a_skipped_release_is_shown_under_the_offered_one_newest_first() {
    let unseen = unseen(FILE, "0.3.0", "0.5.0").unwrap_or_default();
    assert!(unseen.starts_with("## [0.5.0]"));
    assert!(unseen.contains("## [0.4.0]"));
    assert!(
        !unseen.contains("0.3.0"),
        "the running version is already known"
    );
    assert!(unseen.find("Five") < unseen.find("Four"));
}

#[test]
fn nothing_newer_than_the_offered_version_is_shown() {
    assert_eq!(
        unseen(FILE, "0.3.0", "0.4.0").as_deref(),
        Some("## [0.4.0] - 2026-10-12\n\n### Fixed\n\n- Four.")
    );
}

#[test]
fn unreleased_and_the_introduction_are_never_shown() {
    let unseen = unseen(FILE, "0.0.1", "9.9.9").unwrap_or_default();
    assert!(!unseen.contains("Unreleased"));
    assert!(!unseen.contains("not released yet"));
    assert!(!unseen.contains("What changed for somebody"));
    assert!(unseen.ends_with("First public build."));
}

#[test]
fn versions_compare_as_numbers_not_text() {
    let tenth = "## [0.1.10] - 2026-12-01\n\n- Ten.\n\n## [0.1.9] - 2026-11-01\n\n- Nine.";
    assert_eq!(
        unseen(tenth, "0.1.9", "0.1.10").as_deref(),
        Some("## [0.1.10] - 2026-12-01\n\n- Ten.")
    );
}

/// Left as written, the second half of a wrapped bullet would stand in the window as a
/// paragraph of its own, cut off mid-sentence.
#[test]
fn a_wrapped_bullet_reads_as_one_line() {
    let text = "### Added

- The update window lists what changed, with a progress bar and a
  Cancel button.
- Short.";
    let joined = "- The update window lists what changed, with a progress bar and a Cancel button.";
    assert_eq!(logical_lines(text), ["### Added", "", joined, "- Short."]);
}

/// Only an indented line continues: a paragraph after a blank line and a new bullet stay apart.
#[test]
fn a_blank_line_or_a_new_bullet_starts_anew_line() {
    let text = "## [0.1.0] - 2026-09-11\n\nFirst public build.\n- One.\n- Two.";
    assert_eq!(
        logical_lines(text),
        [
            "## [0.1.0] - 2026-09-11",
            "",
            "First public build.",
            "- One.",
            "- Two."
        ]
    );
}

/// The caller shows what it would have shown anyway, rather than an empty window.
#[test]
fn a_file_with_no_matching_section_gives_nothing() {
    assert_eq!(unseen(FILE, "0.5.0", "0.5.0"), None);
    assert_eq!(unseen("not a changelog at all", "0.1.0", "0.2.0"), None);
    assert_eq!(unseen("", "0.1.0", "0.2.0"), None);
}

#[test]
fn the_window_tells_a_version_a_section_and_a_bullet_apart() {
    use agent_watch_core::changelog::{NoteKind, note_lines};
    let text =
        "## [0.4.0] - 2026-10-12\n\n### Added\n\n- One `code`\n  wrapped.\n* Two\nPlain - text";
    let lines: Vec<_> = note_lines(text)
        .into_iter()
        .map(|line| (line.kind, line.text))
        .collect();
    assert_eq!(
        lines,
        [
            (NoteKind::Version, "0.4.0 — 2026-10-12".to_owned()),
            (NoteKind::Section, "Added".to_owned()),
            (NoteKind::Bullet, "• One `code` wrapped.".to_owned()),
            (NoteKind::Bullet, "• Two".to_owned()),
            (NoteKind::Text, "Plain - text".to_owned()),
        ]
    );
}
