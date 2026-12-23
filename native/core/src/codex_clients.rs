//! Which `codex` in a terminal may be showing a thread of the background server.
//!
//! Plain `codex` is a client: its thread runs in one server that every terminal shares, and
//! nothing in the thread's hooks, in the server or in the thread's files names the client.
//! Measured on Codex 0.179.0 (`docs/agent-processes.md`, «Codex в терминале»). What is left is
//! what a client was started with: the thread it was asked to resume, and its folder, which is the
//! thread's unless `-C` names another. So this answers with every client that fits, and a click
//! goes somewhere only when all of them lead to one place (ADR-0069).

use crate::capture::label_for_raw_identifier;
use crate::session::{SessionPhase, SessionSnapshot};

/// A `codex` of this person's that has a terminal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodexProgram {
    pub process_id: i32,
    /// Its arguments, the program's own name first.
    pub arguments: Vec<String>,
    /// The folder it works in, or `None` when the system will not say.
    pub working_directory: Option<String>,
}

/// The words after which `codex` runs no thread of the background server on a screen.
const OTHER_COMMANDS: [&str; 9] = [
    "app-server",
    "e",
    "exec",
    "exec-server",
    "login",
    "mcp",
    "mcp-server",
    "review",
    "sandbox",
];

/// The programs that may be showing the thread, which works in `thread_folder`: those asked by
/// name to resume it, and otherwise those started for its folder.
///
/// A closed thread has only the first: its client left, as a rule, and another `codex` in the same
/// folder shows another thread. A client asked to resume another thread counts for the folder all
/// the same: after `/new` it shows a thread that nothing names.
pub fn clients_of(
    thread: &SessionSnapshot,
    thread_folder: Option<&str>,
    programs: &[CodexProgram],
) -> Vec<i32> {
    let clients = || programs.iter().filter(|program| is_client(program));
    let named: Vec<i32> = clients()
        .filter(|program| resumes(program, thread.transcript_label()))
        .map(|program| program.process_id)
        .collect();
    if !named.is_empty() {
        return named;
    }
    let Some(thread_folder) = thread_folder
        .filter(|_| thread.phase != SessionPhase::SessionClosed)
        .and_then(|folder| absolute(folder, None))
    else {
        return Vec::new();
    };
    clients()
        .filter(|program| folder_of(program).as_deref() == Some(thread_folder.as_str()))
        .map(|program| program.process_id)
        .collect()
}

/// Whether the program shows a thread of the server rather than one it holds itself: measured on
/// Codex 0.179.0, `--no-daemon` and a setting given with `-c` each make it hold its own. With
/// `--remote` or `--cloud` its threads are another server's (read in `codex --help`, not tried).
///
/// A command is looked for among all the words, because options may stand before it. A prompt is
/// one word here whatever it says, and one that is only `exec` would be the command.
fn is_client(program: &CodexProgram) -> bool {
    !program
        .arguments
        .iter()
        .skip(1)
        .map(String::as_str)
        .any(|word| {
            OTHER_COMMANDS.contains(&word)
                || matches!(
                    word,
                    "--no-daemon" | "--config" | "--managed-daemon" | "--remote" | "--cloud"
                )
                || word.starts_with("--config=")
                || word.starts_with("--remote=")
                || word.starts_with("-c")
        })
}

/// `codex resume <thread>`. A `codex fork <thread>` names the thread it copied, not its own.
fn resumes(program: &CodexProgram, session_label: &str) -> bool {
    program
        .arguments
        .iter()
        .skip(1)
        .skip_while(|word| *word != "resume")
        .skip(1)
        .any(|word| label_for_raw_identifier(word) == session_label)
}

/// The folder the program was started for: the one `-C` names, or its own.
fn folder_of(program: &CodexProgram) -> Option<String> {
    let own = program.working_directory.as_deref();
    let mut words = program.arguments.iter().skip(1).map(String::as_str);
    while let Some(word) = words.next() {
        let named = match word {
            "-C" | "--cd" => words.next(),
            _ => word
                .strip_prefix("--cd=")
                .or_else(|| word.strip_prefix("-C="))
                .or_else(|| word.strip_prefix("-C")),
        };
        if let Some(folder) = named {
            return absolute(folder, own);
        }
    }
    absolute(own?, None)
}

/// The folder as an absolute path with no `.`, `..` or doubled slash in it, a relative one counted
/// from `base`. Links are not followed.
fn absolute(folder: &str, base: Option<&str>) -> Option<String> {
    let whole = if folder.starts_with('/') {
        folder.to_owned()
    } else {
        format!("{}/{folder}", base.filter(|base| base.starts_with('/'))?)
    };
    let mut parts: Vec<&str> = Vec::new();
    for part in whole.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            part => parts.push(part),
        }
    }
    Some(format!("/{}", parts.join("/")))
}
