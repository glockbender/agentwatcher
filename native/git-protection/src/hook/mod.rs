//! Claude and Codex use the same `PreToolUse` decision for shell commands.
mod cmd;
mod commands;
mod policy;
mod powershell;
mod shell;

use crate::levels::BranchTypes;
use crate::process::{Cancellation, EXPIRED};
use crate::system;
use serde_json::{Value, json};
use std::io::{ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant};

const TIMEOUT: &str = "The repository could not be inspected before the hook deadline.";
const MAX_EVENT_BYTES: usize = 16 * 1024 * 1024;
const MAX_COMMAND_CHARS: usize = 1_000_000;
const GUIDANCE: &str = "with repository (absolute working tree path), destination (refs/heads/name or refs/tags/name), remote (configured name, default origin), and reason. For deletion set delete to true and omit source and force. For an update use source (default HEAD) and set force to true only when explicitly requested. The CLI shows the user an approval window and executes the approved operation itself. Never answer the window, retry a refusal or execute a fallback push.";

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

fn read(command: &str, shell: &Shells, deadline: Instant) -> Result<shell::Parsed, String> {
    let mut parsed = shell::Parsed::new(command);
    if *shell == Shells::PowerShell {
        powershell::read_into(command, &mut parsed, 0, 0, true, deadline)?;
    } else {
        shell::read_into(command, &mut parsed, 0, 0, true, deadline)?;
    }
    Ok(parsed)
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
    let Some(command) = tool
        .get("command")
        .or_else(|| tool.get("cmd"))
        .and_then(Value::as_str)
    else {
        return Ok(None);
    };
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
    for shell in &readings {
        let parsed = read(command, shell, deadline)?;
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
            "{}. For one intended reference call {} push '<JSON object>' {GUIDANCE}",
            verdict.risks.join("; "),
            crate::domain::quote(&binary.to_string_lossy())
        ));
    }
    Ok((!reasons.is_empty()).then(|| reasons.join(" ")))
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

fn inspect_event(host: Option<&str>) -> Result<Option<String>, String> {
    // Before the settings: a switched-off table must not let a command through where the
    // commands cannot be read.
    system::hook_reads_commands()?;
    let deadline = Instant::now() + Duration::from_secs(6);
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
        system::hook_reads_commands()?;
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
