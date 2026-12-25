//! Comparing two version strings, for both apps: the rule
//! lives in one place, because a second copy is how `0.1.10` ends up older than `0.1.9` in one
//! place and newer in the other.

use std::cmp::Ordering;
use std::time::Duration;

/// How long after its start the app waits before it looks for an update, so that the check does
/// not compete with what the person started it for.
pub const FIRST_CHECK: Duration = Duration::from_secs(5);

/// Whether `version` names a later release than `other`.
///
/// Numeric part by numeric part, because `0.1.10` is later than `0.1.9` and no string
/// comparison will say so. A part may carry a tag after its number — `0-beta`, `0-rc1` — and
/// then the plain number is the finished build and the later of the two; two tags on one number
/// compare as text, which is good enough for choosing between two builds.
#[must_use]
pub fn is_newer(version: &str, other: &str) -> bool {
    let left: Vec<Part<'_>> = version.split('.').map(Part::new).collect();
    let right: Vec<Part<'_>> = other.split('.').map(Part::new).collect();
    for index in 0..left.len().max(right.len()) {
        let one = left.get(index).copied().unwrap_or(Part::new(""));
        let two = right.get(index).copied().unwrap_or(Part::new(""));
        match one.cmp(&two) {
            Ordering::Equal => {}
            unequal => return unequal == Ordering::Greater,
        }
    }
    false
}

/// One dot-separated part of a version: the number it starts with, and whatever follows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Part<'a> {
    number: Option<u64>,
    tag: &'a str,
}

impl<'a> Part<'a> {
    fn new(text: &'a str) -> Self {
        let digits = text.len() - text.trim_start_matches(|c: char| c.is_ascii_digit()).len();
        let (number, tag) = text.split_at(digits);
        Part {
            number: number.parse().ok(),
            tag,
        }
    }
}

impl Ord for Part<'_> {
    fn cmp(&self, other: &Self) -> Ordering {
        match (self.number, other.number) {
            (Some(one), Some(two)) if one != two => return one.cmp(&two),
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            _ => {}
        }
        // The same number: the one with nothing after it is the finished build.
        match (self.tag.is_empty(), other.tag.is_empty()) {
            (true, false) => Ordering::Greater,
            (false, true) => Ordering::Less,
            _ => self.tag.cmp(other.tag),
        }
    }
}

impl PartialOrd for Part<'_> {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
