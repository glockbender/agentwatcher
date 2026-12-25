//! The part of `CHANGELOG.md` a person updating has not seen.
//! The update window shows it: the feed carries the whole file, and this cuts it to the versions
//! after the one running, up to the one offered.

use crate::release_version::is_newer;

/// The sections of `text` newer than `installed` and no newer than `offered`, newest first as
/// the file has them; nothing when none is. `## [Unreleased]` and the file's introduction are
/// never part of it.
#[must_use]
pub fn unseen(text: &str, installed: &str, offered: &str) -> Option<String> {
    let mut kept: Vec<&str> = Vec::new();
    let mut keeping = false;
    for line in text.split('\n') {
        if line.starts_with("## ") {
            keeping = section_version(line)
                .is_some_and(|version| is_newer(version, installed) && !is_newer(version, offered));
        }
        if keeping {
            kept.push(line);
        }
    }
    let joined = kept.join("\n");
    let joined = joined.trim();
    (!joined.is_empty()).then(|| joined.to_owned())
}

/// The lines as Markdown reads them, trimmed: an indented line that follows text continues it,
/// so a bullet wrapped over several lines comes back as one. The update window sets each line as
/// a paragraph of its own, and `CHANGELOG.md` wraps its bullets at 100 columns.
#[must_use]
pub fn logical_lines(text: &str) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for raw in text.split('\n') {
        let line = raw.trim_matches([' ', '\t']);
        let indented = raw.starts_with(char::is_whitespace);
        match lines.last_mut() {
            Some(previous) if indented && !line.is_empty() && !previous.is_empty() => {
                previous.push(' ');
                previous.push_str(line);
            }
            _ => lines.push(line.to_owned()),
        }
    }
    lines
}

/// What a line of the update window is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoteKind {
    /// A version with its date, set in bold with the most room above it.
    Version,
    /// A section's name — `Added`, `Fixed` — in bold.
    Section,
    /// One change, after a `•`.
    Bullet,
    Text,
}

/// A line of the update window. Code, emphasis and links inside it are still Markdown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoteLine {
    pub kind: NoteKind,
    pub text: String,
}

/// The lines the update window sets for `text`, the few shapes `CHANGELOG.md` uses told apart:
/// `## [0.4.0] - 2026-10-12` reads "0.4.0 — 2026-10-12". Empty lines are left out.
#[must_use]
pub fn note_lines(text: &str) -> Vec<NoteLine> {
    logical_lines(text)
        .into_iter()
        .filter(|line| !line.is_empty())
        .map(|line| {
            let (kind, text) = if let Some(version) = line.strip_prefix("## ") {
                let version = version.replace(['[', ']'], "").replace(" - ", " — ");
                (NoteKind::Version, version)
            } else if let Some(section) = line.strip_prefix("### ") {
                (NoteKind::Section, section.to_owned())
            } else if let Some(item) = line.strip_prefix("- ").or_else(|| line.strip_prefix("* ")) {
                (NoteKind::Bullet, format!("• {item}"))
            } else {
                (NoteKind::Text, line)
            };
            NoteLine { kind, text }
        })
        .collect()
}

/// `0.4.0` out of `## [0.4.0] - 2026-10-12`; nothing for `## [Unreleased]` or a heading that
/// names no version.
fn section_version(heading: &str) -> Option<&str> {
    let (_, after) = heading.split_once('[')?;
    let (name, _) = after.split_once(']')?;
    name.starts_with(|c: char| c.is_ascii_digit())
        .then_some(name)
}
