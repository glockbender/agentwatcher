//! The folders each agent keeps its configuration, hooks and transcripts in.
//!
//! Each agent has one by default, `.claude` and `.codex` in the home folder, and a person who
//! starts it with `CLAUDE_CONFIG_DIR` or `CODEX_HOME` pointing elsewhere has more. An agent
//! started that way reads hooks only from its own folder (measured on Codex 0.153.4 and 0.161.0
//! and on Claude Code 2.1.294) and writes its transcripts there (measured on Codex 0.161.0 and
//! Claude Code 2.1.294), so nothing in the default folder tells the app that the others exist.
//! A person names them; ADR-0022 says why the app does not guess.
//!
//! This crate spells no path. A folder reaches it twice over: as the caller's own value, which
//! it hands back, and as what the caller's system makes of it — the canonical path as one
//! string, which is hashed and compared, or its components, the root first (`/` on Unix), which
//! are counted and compared. Resolving links, telling an absolute path from a relative one and
//! joining names onto a folder are the caller's.

use crate::capture::label_for_raw_identifier;
use crate::wire::AgentSource;

/// The name of the folder an agent uses in the home folder when nothing names another.
pub fn default_folder_name(source: AgentSource) -> &'static str {
    match source {
        AgentSource::Claude => ".claude",
        AgentSource::Codex => ".codex",
    }
}

/// The variable that moves an agent's folder.
pub fn variable_name(source: AgentSource) -> &'static str {
    match source {
        AgentSource::Claude => "CLAUDE_CONFIG_DIR",
        AgentSource::Codex => "CODEX_HOME",
    }
}

/// The name of the folder inside an agent's folder that holds its transcripts.
pub fn transcript_root_name(source: AgentSource) -> &'static str {
    match source {
        AgentSource::Claude => "projects",
        AgentSource::Codex => "sessions",
    }
}

/// What a folder is called across the socket: a label of its canonical path, never the path.
///
/// The sender names the folder its hook ran from this way and the app compares the label with
/// its own folders': anything on this machine can connect to the socket, and a field carrying
/// a path would be a field telling the app which folder to open. Both sides hash the canonical
/// path because they start from different spellings of one folder.
pub fn folder_label(canonical_path: &str) -> String {
    label_for_raw_identifier(canonical_path)
}

/// The folder a transcript belongs to, read from where it lies: the leading components of its
/// path that name the folder, or `None` for a path of neither agent's shape.
///
/// Claude writes `<folder>/projects/<project>/<session>.jsonl` and Codex
/// `<folder>/sessions/<year>/<month>/<day>/rollout-….jsonl` — measured on Claude Code 2.1.294
/// and Codex 0.161.0 in folders named by the variable. The root alone is never the folder.
pub fn folder_of_transcript<S: AsRef<str>>(components: &[S], source: AgentSource) -> Option<&[S]> {
    let depth = match source {
        AgentSource::Claude => 3,
        AgentSource::Codex => 5,
    };
    let kept = components.len().checked_sub(depth)?;
    let marker = components.get(kept)?;
    (kept >= 2 && marker.as_ref() == transcript_root_name(source))
        .then(|| components.get(..kept))?
}

/// The folder the agent that ran a hook was started with.
///
/// The transcript's path first, because that is the agent itself saying where it writes. The
/// variable is the fallback for a hook that names no transcript, and the default folder the
/// fallback for an agent started without the variable. The caller passes the variable only
/// when it holds an absolute path.
pub fn reporting_folder<'a, S: AsRef<str>>(
    source: AgentSource,
    transcript: Option<&'a [S]>,
    variable: Option<&'a [S]>,
    default: &'a [S],
) -> &'a [S] {
    transcript
        .and_then(|components| folder_of_transcript(components, source))
        .or(variable)
        .unwrap_or(default)
}

/// A folder of the caller's, with the canonical path its system gives for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Folder<T> {
    pub folder: T,
    pub canonical_path: String,
}

/// Every folder of each agent, its default first and then those a person added.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentFolders<T> {
    claude: Vec<Folder<T>>,
    codex: Vec<Folder<T>>,
}

impl<T> AgentFolders<T> {
    /// The default folder of each agent, and the folders a person added, in the order added.
    ///
    /// A folder that is the default one or one already listed is dropped, because the same
    /// folder twice would mean the same hooks installed twice. The caller has already dropped a
    /// relative path: nothing says what it is relative to.
    pub fn new(
        claude_default: Folder<T>,
        codex_default: Folder<T>,
        extra: impl IntoIterator<Item = (AgentSource, Folder<T>)>,
    ) -> Self {
        let mut folders = Self {
            claude: vec![claude_default],
            codex: vec![codex_default],
        };
        for (source, folder) in extra {
            let listed = folders.list_mut(source);
            if listed
                .iter()
                .all(|known| known.canonical_path != folder.canonical_path)
            {
                listed.push(folder);
            }
        }
        folders
    }

    /// Every folder of this agent, the default first.
    pub fn folders(&self, source: AgentSource) -> impl Iterator<Item = &T> {
        self.list(source).iter().map(|listed| &listed.folder)
    }

    /// The folders a person added for this agent, in the order they were added.
    pub fn extra_folders(&self, source: AgentSource) -> impl Iterator<Item = &T> {
        self.folders(source).skip(1)
    }

    pub fn default_folder(&self, source: AgentSource) -> Option<&T> {
        self.folders(source).next()
    }

    pub fn is_default(&self, canonical_path: &str, source: AgentSource) -> bool {
        self.list(source)
            .first()
            .is_some_and(|default| default.canonical_path == canonical_path)
    }

    /// The folder of this agent's that a label names, or `None` for a folder nobody listed.
    pub fn folder_labelled(&self, label: &str, source: AgentSource) -> Option<&T> {
        self.list(source)
            .iter()
            .find(|listed| folder_label(&listed.canonical_path) == label)
            .map(|listed| &listed.folder)
    }

    fn list(&self, source: AgentSource) -> &[Folder<T>] {
        match source {
            AgentSource::Claude => &self.claude,
            AgentSource::Codex => &self.codex,
        }
    }

    fn list_mut(&mut self, source: AgentSource) -> &mut Vec<Folder<T>> {
        match source {
            AgentSource::Claude => &mut self.claude,
            AgentSource::Codex => &mut self.codex,
        }
    }
}
