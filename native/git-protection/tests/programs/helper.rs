//! The programs the tests start in place of shell scripts, so the same cases run on every
//! system. Built only with the `mcp-fixture` feature: deployment builds never contain it.
//!
//! Started under the name `git`, it stands in for Git: it reads what to do from the file
//! `behaviour` beside it and otherwise runs the next `git` in `PATH`. Under its own name it takes
//! a role as its first argument:
//!
//! - `hold <lock> <ready>` holds a lock on `<lock>` for two minutes, after writing its process
//!   number into `<ready>`. A test sees it is gone when the lock can be taken: so long a hold
//!   cannot end on its own within any wait of a test.
//! - `parent <program> <arguments>…` runs the program and waits for it, so a test can end the
//!   program's parent.

use std::ffi::OsString;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::thread;
use std::time::Duration;

/// Far longer than a test waits for it to go, short enough that a leftover program ends on its
/// own.
const HOLD: Duration = Duration::from_secs(120);

fn main() -> ExitCode {
    let arguments: Vec<OsString> = std::env::args_os().collect();
    let me = std::env::current_exe().expect("own path");
    let stem = me
        .file_stem()
        .and_then(|stem| stem.to_str())
        .map(str::to_ascii_lowercase);
    if stem.as_deref() == Some("git") {
        return git(&me, &arguments[1..]);
    }
    let text: Vec<&str> = arguments[1..]
        .iter()
        .map(|argument| argument.to_str().expect("UTF-8 argument"))
        .collect();
    match text.as_slice() {
        ["hold", lock, ready] => hold(Path::new(lock), Path::new(ready)),
        ["parent", program, rest @ ..] => exit(Command::new(program).args(rest).status()),
        _ => {
            eprintln!("unknown role: {text:?}");
            ExitCode::from(2)
        }
    }
}

fn hold(lock: &Path, ready: &Path) -> ExitCode {
    let file = File::create(lock).expect("create the lock file");
    file.lock().expect("take the lock");
    // A reader never sees a half-written number: the file appears whole.
    let draft = ready.with_extension("draft");
    fs::write(&draft, std::process::id().to_string()).expect("write the process number");
    fs::rename(&draft, ready).expect("publish the process number");
    thread::sleep(HOLD);
    ExitCode::SUCCESS
}

/// Git as the test asks for it. Positions are those of the checks' own calls:
/// `git -C <repository> <command> …`.
fn git(me: &Path, arguments: &[OsString]) -> ExitCode {
    let folder = me.parent().expect("own folder");
    let behaviour = fs::read_to_string(folder.join("behaviour")).unwrap_or_default();
    let word = |index: usize| arguments.get(index).and_then(|word| word.to_str());
    match behaviour.trim() {
        "hold" => return hold(&folder.join("held"), &folder.join("started")),
        "huge-toplevel" if word(2) == Some("rev-parse") && word(3) == Some("--show-toplevel") => {
            let mut output = std::io::stdout().lock();
            let line = vec![b'x'; 2_000_000];
            return if output.write_all(&line).is_ok() {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            };
        }
        "config-on-symref" if word(2) == Some("ls-remote") && word(3) == Some("--symref") => {
            if let Ok(change) = fs::read_to_string(folder.join("config-change")) {
                let mut lines = change.lines();
                let (Some(key), Some(value), Some(repository)) =
                    (lines.next(), lines.next(), arguments.get(1))
                else {
                    return ExitCode::FAILURE;
                };
                let Some(real) = real_git(me) else {
                    return ExitCode::from(127);
                };
                let changed = Command::new(&real)
                    .arg("-C")
                    .arg(repository)
                    .args(["config", "--local", key, value])
                    .status();
                if !changed.is_ok_and(|status| status.success()) {
                    return ExitCode::FAILURE;
                }
            }
        }
        _ => {}
    }
    let Some(real) = real_git(me) else {
        eprintln!("no other git in PATH");
        return ExitCode::from(127);
    };
    // As the scripts did, Git and the hooks it starts no longer find this program first.
    let path = std::env::var_os("PATH").unwrap_or_default();
    let own = folder.canonicalize().ok();
    let rest: Vec<PathBuf> = std::env::split_paths(&path)
        .filter(|entry| entry.canonicalize().ok() != own)
        .collect();
    let mut command = Command::new(real);
    if let Ok(rest) = std::env::join_paths(rest) {
        command.env("PATH", rest);
    }
    exit(command.args(arguments).status())
}

/// The first `git` in `PATH` that is not this program: it must never run itself again.
fn real_git(me: &Path) -> Option<PathBuf> {
    let me = me.canonicalize().ok()?;
    let name = format!("git{}", std::env::consts::EXE_SUFFIX);
    std::env::split_paths(&std::env::var_os("PATH")?)
        .filter(|folder| folder.is_absolute())
        .map(|folder| folder.join(&name))
        .filter(|candidate| candidate.is_file())
        .find(|candidate| candidate.canonicalize().is_ok_and(|path| path != me))
}

fn exit(status: std::io::Result<std::process::ExitStatus>) -> ExitCode {
    match status {
        Ok(status) => status
            .code()
            .and_then(|code| u8::try_from(code).ok())
            .map_or(ExitCode::FAILURE, ExitCode::from),
        Err(error) => {
            eprintln!("could not start: {error}");
            ExitCode::from(127)
        }
    }
}
