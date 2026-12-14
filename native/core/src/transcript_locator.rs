//! Which file is a session's transcript, without a path ever crossing the socket.
//!
//! The app knows a session only by its label, and a label is the session's own identifier put
//! through the redaction twice (`label_for_raw_identifier`). Both agents name a transcript
//! after that same identifier, so every file name found is put through the same function and
//! compared with the label. Nothing is asked of the sender and nothing new is accepted over the
//! socket, which matters because anything on this machine can connect to it: a field carrying a
//! path would be a field telling the app which file to open.
//!
//! If either agent renames its transcripts, or a variable moves the root to a folder nobody
//! listed, nothing is found — a reported failure rather than wrong data.
//!
//! The caller walks the folders: it lists the files under a root, skipping hidden ones,
//! resolves links and stops when the search is no longer wanted. A path reaches this module as
//! its components, the root first, as the caller's system splits the canonical path
//! (`agent_folders`); a file is handed back as the caller's own value.

use std::collections::{BTreeMap, BTreeSet};

use crate::agent_folders::{folder_of_transcript, transcript_root_name};
use crate::capture::label_for_raw_identifier;
use crate::wire::AgentSource;

/// Where Codex moves the transcript of a thread that was archived: one flat folder beside the
/// sessions folder. Measured on 0.162.0-alpha.2 inside ChatGPT.app 26.1002.52244.
pub const CODEX_ARCHIVE_NAME: &str = "archived_sessions";

/// Where Codex keeps the name of every thread, one short record each, beside the sessions
/// folder rather than inside it.
pub const CODEX_THREAD_INDEX_NAME: &str = "session_index.jsonl";

/// The session identifier a transcript is named after, from the file's name without its
/// extension, or `None` for a file that is not one.
///
/// Claude names the file after the identifier alone. Codex prefixes a timestamp, so the
/// identifier is the trailing part — matched by shape rather than by counting separators,
/// because the timestamp contains separators of its own. A Claude subagent writes an `agent-…`
/// file that is deliberately no session's transcript and fails the shape.
pub fn session_identifier(file_stem: &str, source: AgentSource) -> Option<&str> {
    let candidate = match source {
        AgentSource::Claude => file_stem,
        AgentSource::Codex => file_stem.get(file_stem.len().checked_sub(UUID_LENGTH)?..)?,
    };
    is_uuid_shaped(candidate).then_some(candidate)
}

/// The label of the session a file is the transcript of, from the file's whole name, or `None`
/// for a file that is no session's transcript.
pub fn transcript_label(file_name: &str, source: AgentSource) -> Option<String> {
    let (stem, extension) = file_name.rsplit_once('.')?;
    if extension != "jsonl" {
        return None;
    }
    session_identifier(stem, source).map(label_for_raw_identifier)
}

/// Which of these roots holds a transcript, so that what lies beside the root — the thread
/// index Codex keeps there — is read from the folder the transcript came from.
///
/// An archived Codex transcript belongs to the archive it lies in. A transcript in an agent's
/// own layout belongs to the root of the folder that layout names, and to no other root: a
/// parent folder cannot claim a nested profile, even after the profile was removed. Otherwise
/// the closest `projects` or `sessions` folder above it names the root, and failing that the
/// longest root it lies under.
pub fn root_containing<S, R>(file: &[S], source: AgentSource, roots: &[R]) -> Option<usize>
where
    S: AsRef<str>,
    R: AsRef<[S]>,
{
    let (_, directory) = file.split_last()?;
    let is_root = |owner: &[S]| roots.iter().position(|root| same(root.as_ref(), owner));

    if source == AgentSource::Codex
        && directory
            .last()
            .is_some_and(|name| name.as_ref() == CODEX_ARCHIVE_NAME)
    {
        return is_root(directory);
    }
    let marker = transcript_root_name(source);
    if let Some(folder) = folder_of_transcript(file, source) {
        return roots.iter().position(|root| {
            root.as_ref()
                .split_last()
                .is_some_and(|(name, above)| name.as_ref() == marker && same(above, folder))
        });
    }
    if let Some(index) = directory.iter().rposition(|name| name.as_ref() == marker) {
        return is_root(directory.get(..=index)?);
    }
    // The longest root the file lies under, the first of equals. A root that is the system's
    // own root lies above everything and owns nothing, as the Swift app's prefix test has it.
    roots
        .iter()
        .enumerate()
        .filter(|(_, root)| {
            let root = root.as_ref();
            root.len() >= 2
                && root.len() < file.len()
                && file.get(..root.len()).is_some_and(|head| same(root, head))
        })
        .fold(None, |longest: Option<(usize, usize)>, (index, root)| {
            let length = root.as_ref().len();
            match longest {
                Some((_, known)) if known >= length => longest,
                _ => Some((index, length)),
            }
        })
        .map(|(index, _)| index)
}

/// The transcript of one session among the files under one root, or `None` when no file's name
/// matches.
///
/// Every name is hashed and compared; nothing is opened and nothing is read. A file that lies
/// under the root but belongs to another, such as a nested profile's, is not this root's.
pub fn locate<S, R, F>(
    session_label: &str,
    source: AgentSource,
    root: &R,
    files: impl IntoIterator<Item = F>,
) -> Option<F>
where
    S: AsRef<str>,
    R: AsRef<[S]>,
    F: AsRef<[S]>,
{
    let roots = std::slice::from_ref(root);
    files.into_iter().find(|file| {
        let file = file.as_ref();
        file.last()
            .and_then(|name| transcript_label(name.as_ref(), source))
            .as_deref()
            == Some(session_label)
            && root_containing(file, source, roots).is_some()
    })
}

/// The transcript of one session in the first of these roots that has it.
///
/// One search per root, in order, so the default folder — where nearly every session is —
/// costs what it always did, and a listed folder's files are asked for only when the default
/// had nothing.
pub fn locate_in_roots<S, R, F, Files>(
    session_label: &str,
    source: AgentSource,
    roots: impl IntoIterator<Item = (R, Files)>,
) -> Option<F>
where
    S: AsRef<str>,
    R: AsRef<[S]>,
    F: AsRef<[S]>,
    Files: IntoIterator<Item = F>,
{
    roots
        .into_iter()
        .find_map(|(root, files)| locate(session_label, source, &root, files))
}

/// The transcript of each of these sessions, from one pass over every root, when one window
/// asks about many sessions. A label found twice cannot name a single profile or worktree, so
/// neither copy is returned.
pub fn unique_matches<S, R, F, Files>(
    session_labels: &BTreeSet<String>,
    source: AgentSource,
    roots: impl IntoIterator<Item = (R, Files)>,
) -> BTreeMap<String, F>
where
    S: AsRef<str>,
    R: AsRef<[S]>,
    F: AsRef<[S]>,
    Files: IntoIterator<Item = F>,
{
    let mut found = BTreeMap::new();
    if session_labels.is_empty() {
        return found;
    }
    let mut duplicates = BTreeSet::new();
    for (root, files) in roots {
        let root = std::slice::from_ref(&root);
        for file in files {
            let path = file.as_ref();
            let Some(label) = path
                .last()
                .and_then(|name| transcript_label(name.as_ref(), source))
            else {
                continue;
            };
            if session_labels.contains(&label) && root_containing(path, source, root).is_some() {
                if found.contains_key(&label) {
                    duplicates.insert(label.clone());
                }
                found.insert(label, file);
            }
        }
    }
    for label in &duplicates {
        found.remove(label);
    }
    found
}

const UUID_LENGTH: usize = 36;

/// `8-4-4-4-12` hexadecimal digits. Not a check of the UUID's version: Codex identifiers are
/// UUID-shaped, but not all of them are valid UUIDs by version, and rejecting one on that ground
/// would lose a session for a reason that has nothing to do with finding its file.
fn is_uuid_shaped(value: &str) -> bool {
    const LENGTHS: [usize; 5] = [8, 4, 4, 4, 12];
    let groups: Vec<&str> = value.split('-').collect();
    groups.len() == LENGTHS.len()
        && groups.iter().zip(LENGTHS).all(|(group, length)| {
            group.len() == length && group.bytes().all(|byte| byte.is_ascii_hexdigit())
        })
}

fn same<S: AsRef<str>>(one: &[S], other: &[S]) -> bool {
    one.len() == other.len() && one.iter().zip(other).all(|(a, b)| a.as_ref() == b.as_ref())
}
