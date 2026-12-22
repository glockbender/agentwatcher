//! Asks Claude Code for the plan's usage by starting it once, headless, for a few seconds: the
//! twin of Swift's `ClaudeUsageProbe`.
//!
//! The run sends no prompt and spends no tokens: it writes one `get_usage` control request to
//! Claude Code's standard input, reads the reply, closes the input and Claude Code exits on its
//! own. It still counts as a Claude Code session in the organisation's metrics, which is why the
//! core's `ClaudeUsageProbePolicy` decides when it may run (ADR-0026). The words are Swift's: no
//! tools, no MCP servers, no settings of the person's and no hooks, so the run pulls nothing of
//! theirs in and none of the app's own hooks report it as a session.
//!
//! Claude Code and everything it starts share one job, so a run that does not end in time is
//! stopped whole.

use std::ffi::{OsStr, OsString};
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use agent_watch_core::claude_usage::{ClaudeUsageReply, reply, request};
use agent_watch_core::time::Moment;

use crate::system::ProcessGroup;

/// Swift's arguments, word for word.
pub const ARGUMENTS: [&str; 16] = [
    "--print",
    "--input-format",
    "stream-json",
    "--output-format",
    "stream-json",
    "--verbose",
    "--no-session-persistence",
    "--tools",
    "",
    "--strict-mcp-config",
    "--mcp-config",
    r#"{"mcpServers":{}}"#,
    "--setting-sources",
    "",
    "--settings",
    r#"{"disableAllHooks":true}"#,
];

/// Ten times what one run takes, as in Swift, and well short of the next attempt.
pub const TIMEOUT: Duration = Duration::from_secs(10);

/// How long a run that has replied is given to end by itself once its input is closed.
const GRACE: Duration = Duration::from_secs(2);

/// The variables a run takes from the app's own environment: what Windows needs to start a
/// program, what Node needs when Claude Code came from npm, and where Claude Code finds Git
/// Bash. Nothing a shell profile exports belongs in a run the person did not start.
const INHERITED: [&str; 20] = [
    "SystemRoot",
    "windir",
    "SystemDrive",
    "ComSpec",
    "PATHEXT",
    "TEMP",
    "TMP",
    "USERNAME",
    "USERDOMAIN",
    "COMPUTERNAME",
    "APPDATA",
    "LOCALAPPDATA",
    "ProgramData",
    "ProgramFiles",
    "ProgramFiles(x86)",
    "ProgramW6432",
    "CommonProgramFiles",
    "NUMBER_OF_PROCESSORS",
    "PROCESSOR_ARCHITECTURE",
    "CLAUDE_CODE_GIT_BASH_PATH",
];

/// Starts `program`, asks, and returns what it said; `None` when nothing usable came back in
/// time — it did not start, ended first, or the time ran out. `now` dates the reply.
///
/// Blocks for as long as the run takes, so a caller on the event loop hands it to a thread.
///
/// `home` is the folder Claude Code keeps `.claude.json` in, passed as `USERPROFILE`, which is
/// what it reads its home from on Windows (Node's `os.homedir`).
pub fn ask(
    program: &Path,
    home: &Path,
    folder: &Path,
    timeout: Duration,
    now: impl Fn() -> Moment + Send + 'static,
) -> Option<ClaudeUsageReply> {
    let environment = environment(program, home, |name| std::env::var_os(name));
    let id = request_id();
    run(program, &ARGUMENTS, folder, &environment, &id, timeout, now)
}

/// The run itself, with the program, its words and its environment named: the tests start a
/// stand-in that answers as Claude Code does.
///
/// Its errors go nowhere, as in Swift.
pub fn run(
    program: &Path,
    arguments: &[&str],
    folder: &Path,
    environment: &[(OsString, OsString)],
    id: &str,
    timeout: Duration,
    now: impl Fn() -> Moment + Send + 'static,
) -> Option<ClaudeUsageReply> {
    let deadline = Instant::now() + timeout;
    let mut command = Command::new(program);
    command
        .args(arguments)
        .current_dir(folder)
        .env_clear()
        .envs(environment.iter().map(|(name, value)| (name, value)))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let mut group = ProcessGroup::spawn(&mut command).ok()?;
    let mut input = group.child().stdin.take()?;
    let output = group.child().stdout.take()?;
    // std reads a pipe on Windows only by blocking, so a thread reads and this one waits on it
    // with the deadline. The thread is never joined: when the group is stopped, the pipe closes
    // and the thread ends by itself.
    let (sender, receiver) = mpsc::channel();
    let wanted = id.to_owned();
    std::thread::Builder::new()
        .name("claude usage reply".into())
        .spawn(move || {
            let _ = sender.send(first_reply(BufReader::new(output), &wanted, &now));
        })
        .ok()?;
    // A Claude Code that ended before reading makes the write fail; that is no reply either.
    let _ = input.write_all(&request(id)).and_then(|()| input.flush());
    let left = deadline.saturating_duration_since(Instant::now());
    let answer = receiver.recv_timeout(left).ok().flatten();
    // Closing the input is what makes Claude Code end; the job stops one that does not.
    drop(input);
    let until = deadline.max(Instant::now() + GRACE);
    while Instant::now() < until {
        match group.child().try_wait() {
            Ok(None) => std::thread::sleep(Duration::from_millis(50)),
            Ok(Some(_)) | Err(_) => break,
        }
    }
    answer
}

/// The first line that is the reply to `id`, or `None` when the output ends without one.
fn first_reply(
    output: impl BufRead,
    id: &str,
    now: &dyn Fn() -> Moment,
) -> Option<ClaudeUsageReply> {
    output
        .split(b'\n')
        .map_while(Result::ok)
        .map(|line| reply(&line, id, now()))
        .find(|answer| *answer != ClaudeUsageReply::Unrecognised)
}

/// Only what Claude Code needs to find its own files, its sign-in and the programs it starts,
/// read through `inherited`. `PATH` leads with the program's own folder, where npm, Volta and
/// Bun put the `node` beside the `claude` they installed, then the app's own search path:
/// Windows has no fixed folders for Node the way macOS has Homebrew's.
pub fn environment(
    program: &Path,
    home: &Path,
    inherited: impl Fn(&str) -> Option<OsString>,
) -> Vec<(OsString, OsString)> {
    let mut folders: Vec<std::path::PathBuf> = program
        .parent()
        .map(Path::to_path_buf)
        .into_iter()
        .collect();
    if let Some(path) = inherited("PATH") {
        folders.extend(std::env::split_paths(&path));
    }
    let mut environment = vec![(OsString::from("USERPROFILE"), home.as_os_str().to_owned())];
    if let Ok(path) = std::env::join_paths(folders) {
        environment.push((OsString::from("PATH"), path));
    }
    environment.extend(
        INHERITED
            .iter()
            .filter_map(|name| Some((OsStr::new(name).to_owned(), inherited(name)?))),
    );
    environment
}

/// A name for the request no other run shares: this process, and the moment to the nanosecond.
fn request_id() -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_nanos());
    format!("agent-watch-{}-{nanos}", std::process::id())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at() -> Moment {
        Moment::from_unix_seconds(1_800_000_000)
    }

    #[test]
    fn the_environment_names_the_home_and_leads_the_path_with_the_program_s_folder() {
        let inherited = |name: &str| match name {
            "PATH" => Some(OsString::from(r"C:\Windows\system32")),
            "SystemRoot" => Some(OsString::from(r"C:\Windows")),
            "CLAUDE_CONFIG_DIR" | "HOME" => Some(OsString::from(r"C:\elsewhere")),
            _ => None,
        };
        let environment = environment(
            Path::new(r"C:\tools\claude.exe"),
            Path::new(r"C:\home"),
            inherited,
        );
        let value = |name: &str| {
            environment
                .iter()
                .find(|(key, _)| key == name)
                .map(|(_, value)| value.clone())
        };
        assert_eq!(value("USERPROFILE"), Some(OsString::from(r"C:\home")));
        assert_eq!(
            value("PATH"),
            Some(OsString::from(r"C:\tools;C:\Windows\system32"))
        );
        assert_eq!(value("SystemRoot"), Some(OsString::from(r"C:\Windows")));
        // A folder of the person's own would point the run at another account.
        assert_eq!(value("CLAUDE_CONFIG_DIR"), None);
        assert_eq!(value("HOME"), None);
    }

    #[test]
    fn the_first_reply_to_the_request_is_taken_and_others_are_passed_over() {
        let output = concat!(
            "{\"type\":\"system\"}\n",
            "{\"type\":\"control_response\",\"response\":{\"request_id\":\"other\",\"subtype\":\"success\",\"response\":{\"rate_limits_available\":false}}}\n",
            "{\"type\":\"control_response\",\"response\":{\"request_id\":\"mine\",\"subtype\":\"error\"}}\n",
        );
        assert_eq!(
            first_reply(output.as_bytes(), "mine", &at),
            Some(ClaudeUsageReply::Refused)
        );
        assert_eq!(first_reply("{}\n".as_bytes(), "mine", &at), None);
    }

    #[test]
    fn request_ids_differ_between_runs() {
        let first = request_id();
        std::thread::sleep(Duration::from_millis(2));
        assert_ne!(first, request_id());
    }
}
