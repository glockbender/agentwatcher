//! Claude and Codex use the same `PreToolUse` decision for shell commands.
mod cmd;
mod commands;
#[cfg(any(test, feature = "paid-checks"))]
pub(crate) mod paid;
mod policy;
mod powershell;
mod shell;

use crate::levels::BranchTypes;
use crate::process::{Cancellation, EXPIRED};
use serde_json::{Value, json};
use std::io::{ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant};

const TIMEOUT: &str = "The repository could not be inspected before the hook deadline.";
const MAX_EVENT_BYTES: usize = 16 * 1024 * 1024;
const MAX_COMMAND_CHARS: usize = 1_000_000;
/// ADR-0070.
const OPEN_SHELL: &str = "This leaves a shell open that waits for commands, and the commands typed into it later reach no check. Run each command in a call of its own, or give the shell what to run: bash -c '…' or a script file.";
const GUIDANCE: &str = "with repository (absolute working tree path), destination (refs/heads/name or refs/tags/name), remote (configured name, default origin), and reason. For deletion set delete to true and omit source and force. For an update use source (default HEAD) and set force to true only when explicitly requested. The CLI checks the operation at the level the user chose in Agent Watch, shows an approval window when that level asks for one, and executes the operation itself. Never answer the window, retry a refusal or execute a fallback push.";

/// The languages a command is read in.
#[derive(Debug, PartialEq, Eq)]
enum Shells {
    Posix,
    PowerShell,
    /// Both, and a refusal from either counts.
    Both,
}

/// Which shell runs the command (ADR-0033). Claude Code names its PowerShell tool; its `Bash`
/// is Git Bash on Windows. Codex reports its shell tool as `Bash` (measured on Codex
/// 0.169.0-alpha.11.1 on macOS) while on Windows it runs PowerShell, so there, and for any
/// tool this does not know, the command is read both ways.
fn shells(payload: &serde_json::Map<String, Value>, host: Option<&str>, windows: bool) -> Shells {
    match payload.get("tool_name").and_then(Value::as_str) {
        Some("PowerShell") => Shells::PowerShell,
        Some("Bash") if !windows || host != Some("codex") => Shells::Posix,
        _ if windows => Shells::Both,
        _ => Shells::Posix,
    }
}

/// The readings a command gets, one after the other.
fn readings(shells: Shells) -> Vec<Shells> {
    match shells {
        Shells::Both => vec![Shells::Posix, Shells::PowerShell],
        one => vec![one],
    }
}

/// `command` in one reading. On Windows the POSIX reading is Git Bash's, which finds `/c/x` at
/// `C:/x`.
fn read(
    command: &str,
    shell: &Shells,
    windows: bool,
    deadline: Instant,
) -> Result<shell::Parsed, String> {
    let mut parsed = shell::Parsed::new(command);
    if *shell == Shells::PowerShell {
        powershell::read_into(command, &mut parsed, 0, 0, true, false, deadline)?;
    } else {
        shell::read_into(command, &mut parsed, 0, 0, true, windows, deadline)?;
    }
    Ok(parsed)
}

/// A command given as a list: a program and its arguments, which no shell reads.
fn read_arguments(words: Vec<String>, deadline: Instant) -> Result<shell::Parsed, String> {
    let mut parsed = shell::Parsed::new(&words.join(" "));
    parsed.total = 1;
    let found = shell::launched(words, &mut parsed, 0, 0, true, false, deadline)?;
    parsed.commands.extend(found);
    Ok(parsed)
}

/// The command in the tool's input: its text, and its words when it came as a list.
fn command_in(input: &Value) -> Option<(String, Option<Vec<String>>)> {
    if let Some(text) = input.as_str() {
        return Some((text.to_owned(), None));
    }
    let words = input
        .as_array()?
        .iter()
        .map(|word| word.as_str().map(str::to_owned))
        .collect::<Option<Vec<_>>>()?;
    Some((words.join(" "), Some(words)))
}

fn inspect(
    payload: &Value,
    host: Option<&str>,
    binary: &Path,
    rules: &BranchTypes,
    cancel: &Cancellation,
    deadline: Instant,
) -> Result<Option<String>, String> {
    let payload = payload.as_object().ok_or("Expected a hook event object.")?;
    let Some(tool) = payload.get("tool_input").and_then(Value::as_object) else {
        return Ok(None);
    };
    let Some(input) = tool.get("command").or_else(|| tool.get("cmd")) else {
        return Ok(None);
    };
    let (command, arguments) =
        command_in(input).ok_or("The command is neither text nor a list of arguments.")?;
    let command = command.as_str();
    if command.trim().is_empty() {
        return Ok(None);
    }
    if command.len() > MAX_COMMAND_CHARS && command.chars().count() > MAX_COMMAND_CHARS {
        return Err("The command is too long to check. Split it into smaller commands.".into());
    }
    let cwd = match payload
        .get("cwd")
        .and_then(Value::as_str)
        .filter(|p| !p.is_empty())
    {
        Some(path) => PathBuf::from(path),
        None => std::env::current_dir().map_err(|_| "The current folder is unavailable.")?,
    };
    let cwd = match tool.get("workdir") {
        Some(Value::String(path)) => cwd.join(path),
        None | Some(Value::Null) => cwd,
        _ => return Err("Invalid command working folder.".into()),
    };
    let home = std::env::var_os("HOME").map_or_else(|| PathBuf::from("~"), PathBuf::from);
    let readings = readings(shells(payload, host, cfg!(windows)));
    let mut verdict = policy::Verdict::default();
    let mut open_shell = false;
    for shell in &readings {
        let parsed = match &arguments {
            Some(words) => read_arguments(words.clone(), deadline)?,
            None => read(command, shell, cfg!(windows), deadline)?,
        };
        // Codex types into an open shell through a tool it calls no hook for; Claude Code has no
        // such tool. Text read as two languages counts as the PowerShell it runs in: read as
        // POSIX, a string of it such as 'bash' on its own line would start a shell.
        open_shell |= parsed.waits
            && host == Some("codex")
            && (readings.len() == 1 || *shell == Shells::PowerShell);
        verdict.merge(policy::check(
            parsed,
            policy::literal(command),
            &cwd,
            &home,
            rules,
            cancel,
            deadline,
        )?);
    }
    let mut reasons = Vec::new();
    if !verdict.forbidden.is_empty() {
        reasons.push(format!(
            "{}. Agent Watch settings forbid this for agents: do not call AgentWatchGit for it or retry; ask the user to run it in a terminal.",
            verdict.forbidden.join("; ")
        ));
    }
    if !verdict.risks.is_empty() {
        reasons.push(format!(
            "{}. For one intended reference {}",
            verdict.risks.join("; "),
            call(binary, &readings, cfg!(windows), host == Some("codex"))
        ));
    }
    if open_shell {
        reasons.push(OPEN_SHELL.to_owned());
    }
    Ok((!reasons.is_empty()).then(|| reasons.join(" ")))
}

/// How the refusal tells the agent to call the executor, in the language its command runs in.
/// Windows PowerShell 5.1 drops the `"` of a JSON argument, so there the request goes through a
/// pipe, which keeps them, with UTF-8 chosen for it: PowerShell 5.1 pipes ASCII by default and
/// turns every other character into `?` (measured on Codex 0.174.0-alpha.17, Windows
/// 10.0.22621). Claude Code's Bash tool on Windows turns `\\` into `\` before Git Bash reads the
/// command (measured on Claude Code 2.1.335), so there paths are written with `/`. Every form
/// is one both readings of the hook let through (the tests below).
///
/// Codex on Windows runs the executor outside its sandbox only through the rule Agent Watch
/// writes into its profile, and applies a rule only to a plain call: a pipe, `&` or an
/// assignment leaves the command in the sandbox (measured on Codex 0.174.0-alpha.17, Windows
/// 10.0.22621; ADR-0038). There the request is an argument, its `"` written as `\"` and its spaces
/// as ` `, which Windows PowerShell 5.1 passes on whole. A path that cannot stand bare has
/// no plain call and keeps the pipe.
fn call(binary: &Path, readings: &[Shells], windows: bool, codex: bool) -> String {
    let path = binary.to_string_lossy();
    if windows && codex && bare(&path) {
        format!(
            "run {path} push '<JSON object>' {GUIDANCE} Run it as a plain call, alone in the command: no pipe into it, no & before it, nothing assigned before it. Only such a call leaves the Codex sandbox through the Agent Watch rule. Inside the quotes write each \" as \\\", each space as \\u0020, a \" inside a value as \\u0022, each ' as '', Windows paths with / and any other \\ as \\u005c."
        )
    } else if readings.contains(&Shells::PowerShell) {
        format!(
            "run $OutputEncoding = [Text.Encoding]::UTF8; '<JSON object>' | & {} push - (inside the quotes write each ' as '') {GUIDANCE}",
            crate::domain::quote_powershell(&path)
        )
    } else if windows {
        format!(
            "call {} push '<JSON object>' {GUIDANCE} Write Windows paths in the JSON with / instead of \\.",
            crate::domain::quote(&path.replace('\\', "/"))
        )
    } else {
        format!(
            "call {} push '<JSON object>' {GUIDANCE}",
            crate::domain::quote(&path)
        )
    }
}

/// Whether `path` stands bare at the head of a PowerShell command, which a Codex rule needs. The
/// app names a folder that would need quotes by its short name, `C:\Users\ILYAPE~1\…`; a `~` at
/// the head is refused, since a shell may read it as the home folder.
fn bare(path: &str) -> bool {
    !path.is_empty()
        && !path.starts_with(['-', '~'])
        && path.chars().all(|c| {
            c.is_ascii_alphanumeric() || matches!(c, '\\' | '/' | ':' | '.' | '_' | '-' | '~')
        })
}

enum Input {
    Bytes(Vec<u8>),
    End,
    Failed,
}

/// Reads standard input on a thread of its own, so waiting for it is the same on every system.
/// A thread still waiting when the hook answers ends with the process.
fn read_input(pieces: mpsc::SyncSender<Input>) -> Result<(), String> {
    std::thread::Builder::new()
        .spawn(move || {
            let mut input = std::io::stdin();
            let mut buffer = [0; 8192];
            loop {
                let piece = match input.read(&mut buffer) {
                    Ok(0) => Input::End,
                    Ok(count) => Input::Bytes(buffer[..count].to_vec()),
                    Err(error) if error.kind() == ErrorKind::Interrupted => continue,
                    // An input the parent left non-blocking is waited for, not refused.
                    Err(error) if error.kind() == ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(10));
                        continue;
                    }
                    Err(_) => Input::Failed,
                };
                let last = !matches!(piece, Input::Bytes(_));
                if pieces.send(piece).is_err() || last {
                    return;
                }
            }
        })
        .map(drop)
        .map_err(|_| "The hook could not read the event.".into())
}

fn read_event(cancel: &Cancellation, deadline: Instant) -> Result<Value, String> {
    let (sender, pieces) = mpsc::sync_channel(4);
    read_input(sender)?;
    let mut bytes = Vec::new();
    loop {
        cancel.check(deadline).map_err(|reason| {
            if reason == EXPIRED {
                TIMEOUT.into()
            } else {
                reason
            }
        })?;
        let wait = deadline.saturating_duration_since(Instant::now());
        match pieces.recv_timeout(wait.min(Duration::from_millis(100))) {
            Ok(Input::Bytes(piece)) if bytes.len() + piece.len() <= MAX_EVENT_BYTES => {
                bytes.extend_from_slice(&piece);
            }
            Ok(Input::Bytes(_)) => return Err("The hook event is too large to inspect.".into()),
            Ok(Input::End) => break,
            Ok(Input::Failed) | Err(mpsc::RecvTimeoutError::Disconnected) => {
                return Err("The hook could not read the event.".into());
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
    }
    serde_json::from_slice(&bytes).map_err(|_| "The hook could not read the event.".into())
}

/// How long the hook may spend on one command: six seconds, inside the ten the installed hook
/// entry gives the agent, so that a slow repository ends in this hook's own denial rather than
/// in the agent stopping the hook.
const BUDGET: Duration = Duration::from_secs(6);

/// The hook's budget. Only a build outside the app bundle, which is what the tests run, takes
/// another from `AGENT_WATCH_HOOK_SECONDS`: under a loaded machine Git can miss six seconds, and
/// a missed proof keeps the check, which a test of the rules reads as a wrong verdict. Such a
/// build already reads its rules from the folder `HOME` names, so the variable gives nothing
/// the environment did not already have; a packaged helper never reads it.
fn budget() -> Duration {
    if option_env!("AGENT_WATCH_BUNDLE").is_some() {
        return BUDGET;
    }
    std::env::var("AGENT_WATCH_HOOK_SECONDS")
        .ok()
        .and_then(|text| text.parse::<u64>().ok())
        .filter(|seconds| (1..=300).contains(seconds))
        .map_or(BUDGET, Duration::from_secs)
}

fn inspect_event(host: Option<&str>) -> Result<Option<String>, String> {
    let deadline = Instant::now() + budget();
    let rules = BranchTypes::load();
    if !rules.enabled() {
        return Ok(None);
    }
    let cancel = Cancellation::for_command()?;
    let event = read_event(&cancel, deadline)?;
    let path =
        std::env::current_exe().map_err(|_| "The Agent Watch Git executable is unavailable.")?;
    inspect(&event, host, &path, &rules, &cancel, deadline)
}

pub(super) fn run(args: &[String]) -> Result<(), String> {
    if args == ["--check"] {
        return writeln!(std::io::stdout().lock(), "agent-watch-git-hook-ok")
            .map_err(|_| "The hook output is unavailable.".into());
    }
    let decision = if args.is_empty() {
        inspect_event(None)
    } else if let [flag, host] = args
        && flag == "--host"
        && matches!(host.as_str(), "codex" | "claude")
    {
        inspect_event(Some(host))
    } else {
        Err("Unexpected hook configuration.".into())
    };
    if let Some(reason) = decision.unwrap_or_else(Some) {
        writeln!(std::io::stdout().lock(),
            "{}",
            json!({"hookSpecificOutput":{
                "hookEventName":"PreToolUse","permissionDecision":"deny","permissionDecisionReason":format!("Agent Watch Git: {reason}")
            }})
        ).map_err(|_| "The hook output is unavailable.")?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The installed hook entry gives the agent ten seconds (`GitHookInstaller.swift`); a budget
    /// at or past them would let the agent stop the hook, which lets the command through.
    #[test]
    fn the_budget_ends_before_the_agent_stops_the_hook() {
        assert!(BUDGET < Duration::from_secs(10));
    }

    /// What the hook makes of `command` in one reading: whether it would refuse it.
    fn refused(command: &str, shell: &Shells) -> bool {
        let deadline = Instant::now() + Duration::from_secs(5);
        let cwd = std::env::current_dir().unwrap();
        let verdict = read(command, shell, cfg!(windows), deadline).and_then(|parsed| {
            policy::check(
                parsed,
                policy::literal(command),
                &cwd,
                Path::new("/home/me"),
                &BranchTypes::default(),
                &Cancellation::new(),
                deadline,
            )
        });
        verdict.map_or(true, |v| !v.risks.is_empty() || !v.forbidden.is_empty())
    }

    /// The command a refusal advises, with `request` written into it as the advice says.
    fn advised(advice: &str, request: &str) -> String {
        let rest = advice
            .strip_prefix("run ")
            .or_else(|| advice.strip_prefix("call "))
            .unwrap();
        let end = [" (inside the quotes", " with repository"]
            .iter()
            .filter_map(|marker| rest.find(marker))
            .min()
            .unwrap();
        let request = if advice.contains("each space as \\u0020") {
            request
                .replace('\'', "''")
                .replace('"', "\\\"")
                .replace(' ', "\\u0020")
        } else if advice.contains("write each ' as ''") {
            request.replace('\'', "''")
        } else {
            request.to_owned()
        };
        rest[..end].replace("'<JSON object>'", &format!("'{request}'"))
    }

    /// Every form a refusal advises runs the executor in each reading it is advised for, with
    /// shell syntax inside the request, and the same form followed by a push is refused: the
    /// advice is no way round the hook.
    #[test]
    fn every_advised_call_passes_its_readings_and_a_push_after_it_does_not() {
        let paths = [
            r"C:\Program Files\Agent Watch\agent-watch-git.exe",
            r"C:\Users\O'Neil\AppData\Local\AgentWatch\agent-watch-git.exe",
            r"C:\Users\me\AppData\Local\AgentWatch\agent-watch-git.exe",
            "/Applications/Agent Watch.app/Contents/Helpers/agent-watch-git",
        ];
        let sets = [
            vec![Shells::Posix],
            vec![Shells::PowerShell],
            vec![Shells::Posix, Shells::PowerShell],
        ];
        for path in paths {
            for readings in &sets {
                for (windows, codex) in [(false, false), (false, true), (true, false), (true, true)]
                {
                    let advice = call(Path::new(path), readings, windows, codex);
                    // A POSIX shell's quotes cannot hold a quote; the other forms say how to.
                    let reason = if advice.starts_with("call ") {
                        "it is $(whoami) `x`; | git push -f origin main"
                    } else {
                        "it's $(whoami) `x`; | git push -f origin main"
                    };
                    let request = format!(
                        r#"{{"repository":"C:/work/repo","destination":"refs/heads/main","reason":"{reason}"}}"#
                    );
                    let command = advised(&advice, &request);
                    for shell in readings {
                        assert!(!refused(&command, shell), "{shell:?}: {command}");
                        let after = format!("{command}; git push -f origin main");
                        assert!(refused(&after, shell), "{shell:?}: {after}");
                    }
                }
            }
        }
    }

    /// A request that leaves its quotes is read as the command it then is, so the push it lets
    /// out is refused in both readings.
    #[test]
    fn a_request_that_leaves_its_quotes_is_no_way_round_the_hook() {
        let both = [Shells::Posix, Shells::PowerShell];
        for codex in [false, true] {
            let advice = call(Path::new(r"C:\aw\agent-watch-git.exe"), &both, true, codex);
            // Written in as it is, unescaped, as an agent that ignores the advice would.
            let command = advised(&advice, "REQUEST")
                .replace("REQUEST", r#"{"reason":"x'; git push -f origin main; '"}"#);
            for shell in &both {
                assert!(refused(&command, shell), "{shell:?}: {command}");
            }
        }
    }

    /// The same pipe with Git in the executor's place is refused in both readings.
    #[test]
    fn the_advised_pipe_into_git_is_refused() {
        let command = "$OutputEncoding = [Text.Encoding]::UTF8; '{}' | & git push -f origin main";
        for shell in [Shells::Posix, Shells::PowerShell] {
            assert!(refused(command, &shell), "{shell:?}");
        }
    }

    /// Off Windows a POSIX shell gets the advice it always had; on Windows its paths use `/`,
    /// PowerShell gets the pipe, and Codex a plain call where its path allows one.
    #[test]
    fn the_advice_follows_the_language_the_command_runs_in() {
        assert_eq!(
            call(
                Path::new("/x/agent-watch-git"),
                &[Shells::Posix],
                false,
                false
            ),
            format!("call /x/agent-watch-git push '<JSON object>' {GUIDANCE}")
        );
        let both = [Shells::Posix, Shells::PowerShell];
        let plain = r"C:\Users\me\AppData\Local\AgentWatch\agent-watch-git.exe";
        let codex = call(Path::new(plain), &both, true, true);
        assert!(
            codex.starts_with(&format!("run {plain} push '<JSON object>' with repository")),
            "{codex}"
        );
        assert!(codex.contains(" Run it as a plain call"), "{codex}");
        let short = r"C:\Users\ILYAPE~1\AppData\Local\AgentWatch\agent-watch-git.exe";
        let codex = call(Path::new(short), &both, true, true);
        assert!(codex.starts_with(&format!("run {short} push ")), "{codex}");
        for (path, codex) in [
            (plain, false),
            (r"~\bin\agent-watch-git.exe", true),
            (r"C:\Agent Watch\agent-watch-git.exe", true),
            (r"C:\Users\O'Neil\agent-watch-git.exe", true),
        ] {
            let piped = call(Path::new(path), &both, true, codex);
            assert!(piped.starts_with("run $OutputEncoding"), "{piped}");
        }
        let windows = call(
            Path::new(r"C:\Agent Watch\agent-watch-git.exe"),
            &[Shells::Posix],
            true,
            false,
        );
        assert!(
            windows.starts_with("call 'C:/Agent Watch/agent-watch-git.exe' push '<JSON object>' "),
            "{windows}"
        );
        assert!(
            !windows.contains('\\') || windows.ends_with("instead of \\."),
            "{windows}"
        );
        let piped = call(
            Path::new(r"C:\Agent Watch\agent-watch-git.exe"),
            &[Shells::Posix, Shells::PowerShell],
            true,
            false,
        );
        assert!(
            piped.starts_with(
                "run $OutputEncoding = [Text.Encoding]::UTF8; '<JSON object>' | & 'C:\\Agent Watch\\agent-watch-git.exe' push - "
            ),
            "{piped}"
        );
    }

    /// Only the POSIX reading on Windows, and what it reads inside its own text, takes `/c/x`
    /// for a drive; a command PowerShell or `cmd` reads or starts never does.
    #[test]
    fn only_git_bash_text_names_drives() {
        let marks = |command: &str, shell: Shells, windows: bool| {
            let deadline = Instant::now() + Duration::from_secs(5);
            let parsed = read(command, &shell, windows, deadline).unwrap();
            assert!(!parsed.commands.is_empty(), "{command}");
            parsed
                .commands
                .iter()
                .map(|c| c.drive_paths)
                .collect::<Vec<_>>()
        };
        let all = |command: &str, shell: Shells, windows: bool, expected: bool| {
            let found = marks(command, shell, windows);
            assert!(found.iter().all(|m| *m == expected), "{command}: {found:?}");
        };
        let posix = [
            "cd /c/x && git push",
            "pushd /c/x; git push",
            "git -C /c/x push",
            "bash -c 'cd /c/x && git push'",
            "echo $(cd /c/x && git push)",
            "(cd /c/x && git push)",
        ];
        for command in posix {
            all(command, Shells::Posix, true, true);
            all(command, Shells::Posix, false, false);
        }
        for command in [
            "cd /c/x; git push",
            "git -C /c/x push",
            "bash -c 'cd /c/x && git push'",
            "cmd /c 'cd /c/x && git push'",
        ] {
            all(command, Shells::PowerShell, true, false);
        }
        for command in [
            "powershell -Command 'cd /c/x; git push'",
            "cmd /c 'cd /c/x && git push'",
        ] {
            all(command, Shells::Posix, true, false);
        }
    }
}
