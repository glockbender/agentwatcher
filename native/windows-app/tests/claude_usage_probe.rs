//! The probe's run against a stand-in for Claude Code: Windows PowerShell reading the request
//! line and answering, or not, as the case needs. No Claude Code is started.
#![cfg(windows)]

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use agent_watch_core::claude_usage::ClaudeUsageReply;
use agent_watch_core::claude_usage::{PROBE_ARGUMENTS, PROBE_TIMEOUT};
use agent_watch_core::time::Moment;
use agent_watch_windows::claude_usage_probe::{environment, run};

fn powershell() -> PathBuf {
    let root = std::env::var_os("SystemRoot").expect("SystemRoot");
    Path::new(&root).join(r"System32\WindowsPowerShell\v1.0\powershell.exe")
}

/// `script` as `-EncodedCommand` takes it, base64 of UTF-16LE, so no quote in it has to survive
/// a command line.
fn encoded(script: &str) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let bytes: Vec<u8> = script.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let mut text = String::new();
    for chunk in bytes.chunks(3) {
        let word = chunk.iter().enumerate().fold(0_u32, |word, (index, byte)| {
            word | u32::from(*byte) << (16 - 8 * index)
        });
        for index in 0..4 {
            if index <= chunk.len() {
                text.push(char::from(
                    ALPHABET[(word >> (18 - 6 * index) & 63) as usize],
                ));
            } else {
                text.push('=');
            }
        }
    }
    text
}

fn ask(script: &str, timeout: Duration) -> Option<ClaudeUsageReply> {
    let program = powershell();
    let environment: Vec<(OsString, OsString)> =
        environment(&program, &std::env::temp_dir(), |name| {
            std::env::var_os(name)
        });
    let script = encoded(script);
    run(
        &program,
        &["-NoProfile", "-NonInteractive", "-EncodedCommand", &script],
        &std::env::temp_dir(),
        &environment,
        "probe-test",
        timeout,
        || Moment::from_unix_seconds(1_800_000_000),
    )
}

#[test]
fn the_reply_to_the_request_comes_back() {
    let reply = ask(
        r#"$request = [Console]::In.ReadLine()
if ($request -notmatch '"request_id":"probe-test"' -or $request -notmatch 'get_usage') { exit 3 }
[Console]::Out.WriteLine('{"type":"system","subtype":"init"}')
[Console]::Out.WriteLine('{"type":"control_response","response":{"request_id":"probe-test","subtype":"success","response":{"rate_limits_available":false}}}')
$null = [Console]::In.ReadLine()"#,
        Duration::from_secs(20),
    );
    assert_eq!(reply, Some(ClaudeUsageReply::NoPlanLimits));
}

/// npm installs Claude Code as `claude.cmd`, which Windows runs through `cmd`: the probe's own
/// arguments, quotes and empty ones included, have to pass that way too.
#[test]
fn a_command_file_is_started_with_the_probe_s_own_arguments() {
    let folder = std::env::temp_dir().join(format!("aw-probe-cmd-{}", std::process::id()));
    std::fs::create_dir_all(&folder).expect("a folder");
    let program = folder.join("claude.cmd");
    let script = encoded(
        r#"$null = [Console]::In.ReadLine()
[Console]::Out.WriteLine('{"type":"control_response","response":{"request_id":"probe-test","subtype":"error"}}')"#,
    );
    // The arguments reach a program behind the command file whole: `%*` hands them on.
    let text = format!(
        "@echo off\r\n\"{}\" -NoProfile -NonInteractive -EncodedCommand {script}\r\necho %*> \"%~dp0arguments.txt\"\r\n",
        powershell().display()
    );
    std::fs::write(&program, text).expect("a command file");
    let environment = environment(&program, &folder, |name| std::env::var_os(name));
    let reply = run(
        &program,
        &PROBE_ARGUMENTS,
        &folder,
        &environment,
        "probe-test",
        Duration::from_secs(20),
        || Moment::from_unix_seconds(1_800_000_000),
    );
    let arguments = std::fs::read_to_string(folder.join("arguments.txt")).unwrap_or_default();
    std::fs::remove_dir_all(&folder).expect("the folder gone");
    assert_eq!(reply, Some(ClaudeUsageReply::Refused));
    assert!(
        arguments.contains("mcpServers") && arguments.contains("disableAllHooks"),
        "{arguments}"
    );
}

#[test]
fn a_program_that_ends_without_a_reply_answers_nothing() {
    assert_eq!(ask("exit 0", Duration::from_secs(20)), None);
}

#[test]
fn a_program_that_never_answers_is_stopped_after_the_time_and_a_grace() {
    let started = Instant::now();
    assert_eq!(ask("Start-Sleep -Seconds 60", Duration::from_secs(1)), None);
    assert!(started.elapsed() < Duration::from_secs(10));
}

#[test]
fn a_program_that_cannot_start_answers_nothing() {
    let reply = run(
        Path::new(r"C:\no such folder\claude.exe"),
        &[],
        &std::env::temp_dir(),
        &[],
        "probe-test",
        Duration::from_secs(1),
        || Moment::from_unix_seconds(0),
    );
    assert_eq!(reply, None);
}

/// The installed Claude Code, started with an empty home of its own: nobody is signed in there,
/// so it answers without plan limits, and nothing of the account's is read or written. Run by
/// hand with `--ignored`; it needs Claude Code installed.
#[test]
#[ignore = "starts the installed Claude Code"]
fn the_installed_claude_code_answers_in_an_empty_home() {
    use agent_watch_core::AgentSource;
    use agent_watch_windows::agent_programs::{Places, find};
    let program = find(
        AgentSource::Claude,
        &Places::of_this_account(std::env::var_os("USERPROFILE").map(PathBuf::from)),
        None,
    )
    .expect("Claude Code installed");
    let home = std::env::temp_dir().join(format!("aw-probe-home-{}", std::process::id()));
    std::fs::create_dir_all(&home).expect("a home");
    let started = Instant::now();
    let reply =
        agent_watch_windows::claude_usage_probe::ask(&program, &home, &home, PROBE_TIMEOUT, || {
            Moment::from_unix_seconds(1_800_000_000)
        });
    eprintln!("{reply:?} after {:?}", started.elapsed());
    assert!(reply.is_some(), "Claude Code gave no reply");
}
