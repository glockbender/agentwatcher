//! Developer checks in this repository only. No Git policy or installed hook depends on this.
use super::{command_in, commands, read, read_arguments, readings, shell::Parsed, shells};
use serde_json::Value;
use std::{fs, path::Path, time::Instant};

pub(super) fn observe(parsed: &mut Parsed, words: &[String]) {
    let i = commands::command_index(words);
    let Some(program) = words.get(i) else { return };
    let name = commands::program(program);
    let args = &words[i + 1..];
    let first = args.first().map_or("", String::as_str);
    if args.len() == 2
        && matches!(first, "exec" | "e" | "review")
        && matches!(args[1].as_str(), "--help" | "-h")
        && name == "codex"
    {
        return;
    }
    // Unknown routes may use a subscription. Only operations known not to send a prompt are free.
    let paid = match name.trim_start_matches('$') {
        "claude" if first == "auto-mode" => !args.get(1).is_some_and(|s| {
            matches!(
                s.as_str(),
                "defaults" | "config" | "reset" | "--help" | "-h"
            )
        }),
        "claude" => {
            args.iter()
                .any(|a| matches!(a.as_str(), "-p" | "--print" | "--bg"))
                || !matches!(
                    first,
                    "--version"
                        | "-v"
                        | "--help"
                        | "-h"
                        | "agents"
                        | "doctor"
                        | "auth"
                        | "plugin"
                        | "mcp"
                        | "update"
                        | "install"
                )
        }
        "codex" => !matches!(
            first,
            "--version"
                | "-V"
                | "--help"
                | "-h"
                | "app-server"
                | "execpolicy"
                | "login"
                | "logout"
                | "features"
                | "mcp"
                | "completion"
                | "debug"
        ),
        "devtool" | "agent-watch-devtool" | "vm.sh" | "stage.sh" => parsed.media_count,
        "sh" | "bash" | "zsh" if parsed.media_count => args
            .iter()
            .find(|arg| !arg.starts_with('-'))
            .is_some_and(|script| {
                matches!(
                    commands::program(script).as_str(),
                    "devtool" | "vm.sh" | "stage.sh"
                )
            }),
        "paid-check.ps1" => approved_runner(args),
        "powershell" | "pwsh" => args.iter().enumerate().any(|(j, arg)| {
            commands::program(arg) == "paid-check.ps1" && approved_runner(&args[j + 1..])
        }),
        _ => false,
    };
    parsed.paid += usize::from(paid);
}

fn approved_runner(args: &[String]) -> bool {
    args.iter().any(|arg| {
        let name = arg
            .split(':')
            .next()
            .unwrap_or_default()
            .to_ascii_lowercase();
        name.len() >= 2 && "-owneragreedtoprompts".starts_with(&name)
    })
}

fn count(event: &Value, host: &str, windows: bool, deadline: Instant) -> Result<usize, String> {
    let tool = &event["tool_input"];
    let input = tool
        .get("command")
        .or_else(|| tool.get("cmd"))
        .ok_or("Missing shell command.")?;
    let (text, argv) = command_in(input).ok_or("Invalid shell command.")?;
    if let Some(words) = argv {
        return Ok(read_arguments(words, deadline)?.paid);
    }
    let mut count = 0;
    for shell in readings(shells(
        event.as_object().ok_or("Invalid event.")?,
        Some(host),
        windows,
    )) {
        count = count.max(read(&text, &shell, windows, deadline)?.paid);
    }
    Ok(count)
}

const ASK: &str = "Paid check stopped. Tell the owner the agent and prompt count. Wait for a separate message: «платные проверки: раз» (one run) or «платные проверки: сессия» (until revoked or this session ends). Never create a grant yourself.";

// Only empty directories, scoped to this checkout, client and chat. Removing one is atomic:
// two concurrent calls cannot both spend the same single-use grant.
fn check(event: &Value, host: &str, root: &Path) -> Result<(), String> {
    let kind = event["hook_event_name"].as_str().ok_or("Missing event.")?;
    let runs = if kind == "PreToolUse" {
        let n = count(event, host, cfg!(windows), Instant::now() + super::budget())?;
        if n == 0 {
            return Ok(());
        }
        n
    } else {
        0
    };
    if !event["agent_id"].is_null() {
        return if runs > 0 {
            Err("Only the main session can run paid checks.".into())
        } else {
            Ok(())
        };
    }
    let id = event["session_id"]
        .as_str()
        .filter(|s| {
            !s.is_empty()
                && s.len() <= 128
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        })
        .ok_or("Invalid session id.")?;
    let once = root.join(format!("{host}-{id}.once"));
    let session = root.join(format!("{host}-{id}.session"));
    if runs > 0 {
        if session.is_dir() || (runs == 1 && fs::remove_dir(&once).is_ok()) {
            return Ok(());
        }
        return Err(ASK.into());
    }
    if kind == "SessionStart" && event["source"] == "compact" {
        return Ok(());
    }
    let clear = |path: &Path| match fs::remove_dir(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.to_string()),
    };
    clear(&once)?;
    let selection = if kind == "UserPromptSubmit" {
        match event["prompt"]
            .as_str()
            .unwrap_or_default()
            .trim()
            .to_lowercase()
            .as_str()
        {
            "платные проверки: раз" => Some(&once),
            "платные проверки: сессия" => Some(&session),
            "платные проверки: стоп" => None,
            _ => return Ok(()),
        }
    } else {
        None
    };
    clear(&session)?;
    if let Some(path) = selection {
        fs::create_dir_all(path).map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[cfg(feature = "paid-checks")]
pub(crate) fn run(host: &str) -> Result<(), String> {
    let event = super::read_event(
        &crate::process::Cancellation::for_command()?,
        Instant::now() + super::budget(),
    )?;
    check(&event, host, Path::new(".build/paid-grants"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn both_clients_check_launches_not_text() {
        for (host, tool, windows) in [
            ("claude", "Bash", false),
            ("codex", "Bash", false),
            ("claude", "PowerShell", true),
            ("codex", "Bash", true),
        ] {
            for (paid, commands) in [
                (
                    false,
                    &[
                        "cd /src/.claude/worktrees/demo && mkdir -p logs",
                        "git log claude/topic -p -- file",
                        "echo 'claude -p hi'",
                        "echo 'codex exec hi'",
                        "task test-cli-close",
                        "task test-git-upgrade",
                        "python3 scripts/probe-memory-connection.py",
                        "claude --version",
                        "claude auto-mode config",
                        "claude auto-mode defaults",
                        "codex exec --help",
                        "codex review --help",
                        "codex exec --help; mkdir -p .claude",
                        "scripts/devtool media take menu",
                        "vm.sh up bare",
                        "claude agents --json --all",
                        "codex --version",
                        "codex app-server",
                        "cargo test --locked --manifest-path native/core/Cargo.toml",
                        "powershell -File native/windows-shell/paid/paid-check.ps1 -Scenario question",
                    ][..],
                ),
                (
                    true,
                    &[
                        "claude -p hi",
                        "claude --model haiku -p hi",
                        "claude --print hi",
                        "claude --bg hi",
                        "claude 'hi'",
                        "claude \"hi\"",
                        "claude --model haiku 'hi'",
                        "claude -p",
                        "codex -m gpt-5 \"hi\"",
                        "codex exec hi",
                        "codex review --base main",
                        "codex \"hi\"",
                        "codex e hi",
                        "cd x; claude hi",
                        "cd x; codex exec hi",
                        "powershell -File native/windows-shell/paid/paid-check.ps1 -Scenario question -OwnerAgreedToPrompts 1",
                    ][..],
                ),
            ] {
                for cmd in commands {
                    let event = json!({"tool_name":tool,"tool_input":{"command":cmd}});
                    assert_eq!(
                        count(
                            &event,
                            host,
                            windows,
                            Instant::now() + super::super::budget()
                        )
                        .unwrap()
                            > 0,
                        paid,
                        "{host} {tool} {cmd}"
                    );
                }
            }
        }
    }

    #[test]
    fn wrappers_are_commands_too() {
        for (tool, cmd) in [
            ("Bash", "CODEX_HOME=/tmp/x /usr/local/bin/codex exec hi"),
            ("Bash", "bash -c 'codex exec hi'"),
            ("Bash", "echo $(claude -p hi)"),
            ("Bash", "claude agents -p hi"),
            ("Bash", "claude auto-mode critique"),
            ("Bash", "codex exec -- '--help'"),
            (
                "Bash",
                "AW_OWNER_AGREED_TO_PROMPTS=2 sh scripts/devtool media take menu",
            ),
            (
                "Bash",
                "export AW_OWNER_AGREED_TO_PROMPTS=46; .claude/skills/readme-media/scripts/vm.sh shoot",
            ),
            (
                "PowerShell",
                "Start-Process -FilePath $codex -ArgumentList 'exec hi'",
            ),
            (
                "Bash",
                "AW_OWNER_AGREED_TO_PROMPTS=1 scripts/devtool media take start",
            ),
            ("Bash", "AW_OWNER_AGREED_TO_PROMPTS=2 ./vm.sh shoot"),
            (
                "PowerShell",
                "& './paid-check.ps1' -OwnerAgreedToPrompts:1 -Scenario example",
            ),
            ("Bash", "claude --model local -p hi"),
            ("Bash", "claude -p 'hi' | cat"),
            ("Bash", "claude -p 'hi' && mkdir -p logs"),
            ("PowerShell", "& 'C:/Programs/claude.exe' -p hi"),
            ("PowerShell", "& $claude --print hi"),
            ("PowerShell", "& $codex exec --json hi"),
            ("PowerShell", "CLAUDE.EXE -P hi"),
            (
                "PowerShell",
                "Start-Process -FilePath codex -ArgumentList 'exec hi'",
            ),
            (
                "PowerShell",
                "& './native/windows-shell/paid/paid-check.ps1' -OwnerAgreed 1 -Scenario question",
            ),
        ] {
            for host in ["claude", "codex"] {
                let event = json!({"tool_name":tool,"tool_input":{"command":cmd}});
                assert!(
                    count(
                        &event,
                        host,
                        tool == "PowerShell",
                        Instant::now() + super::super::budget()
                    )
                    .unwrap()
                        > 0,
                    "{host} {cmd}"
                );
            }
        }
    }

    #[test]
    fn only_a_direct_user_grant_covers_a_metered_call() {
        let root = std::env::temp_dir().join(format!("agent-watch-grants-{}", std::process::id()));
        for host in ["claude", "codex"] {
            let other = if host == "claude" { "codex" } else { "claude" };
            let submit = |s: &str| json!({"hook_event_name":"UserPromptSubmit","session_id":"abc","prompt":s});
            let run = |cmd: &str| json!({"hook_event_name":"PreToolUse","session_id":"abc","tool_name":"Bash","tool_input":{"command":cmd}});
            let stop = json!({"hook_event_name":"SessionEnd","session_id":"abc"});
            let paid = run("codex exec hi");
            let guard = |e: &Value| check(e, host, &root);
            guard(&stop).unwrap();
            guard(&submit("what does платные проверки: сессия mean?")).unwrap();
            assert!(guard(&paid).is_err());
            guard(&submit("платные проверки: раз")).unwrap();
            guard(&run("git status")).unwrap();
            assert!(guard(&run("codex exec hi; claude -p hi")).is_err());
            guard(&paid).unwrap();
            assert!(guard(&paid).is_err());
            guard(&submit("Платные проверки: сессия")).unwrap();
            guard(&paid).unwrap();
            guard(&run("claude -p hi")).unwrap();
            assert!(check(&paid, other, &root).is_err());
            for (key, value) in [
                ("session_id", "other"),
                ("session_id", "../abc"),
                ("agent_id", "child"),
            ] {
                let mut e = paid.clone();
                e[key] = json!(value);
                assert!(guard(&e).is_err());
            }
            let start = |source: &str| json!({"hook_event_name":"SessionStart","session_id":"abc","source":source});
            guard(&start("compact")).unwrap();
            guard(&paid).unwrap();
            guard(&start("resume")).unwrap();
            assert!(guard(&paid).is_err());
            guard(&submit("платные проверки: раз")).unwrap();
            guard(&submit("new task")).unwrap();
            assert!(guard(&paid).is_err());
            guard(&submit("платные проверки: сессия")).unwrap();
            guard(&submit("платные проверки: стоп")).unwrap();
            assert!(guard(&paid).is_err());
            guard(&submit("платные проверки: сессия")).unwrap();
            guard(&stop).unwrap();
            assert!(guard(&paid).is_err());
        }
        std::fs::remove_dir(root).unwrap();
    }
}
