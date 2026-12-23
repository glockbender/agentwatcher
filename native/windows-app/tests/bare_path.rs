//! A program under a folder whose name needs quotes, started by a plain call of Windows
//! PowerShell, as Codex starts Git protection's executor (ADR-0038).
#![cfg(windows)]

use std::path::{Path, PathBuf};
use std::process::Command;

use agent_watch_windows::bare_path::bare_path;

struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir().join(format!("aw-bare-{}", std::process::id()));
        let folder = root.join(name);
        std::fs::create_dir_all(&folder).unwrap();
        Self(folder)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The folder's short name where it stands bare, asked of `cmd` rather than of the code tested.
fn short_name(folder: &Path) -> Option<String> {
    let said = Command::new("cmd.exe")
        .args(["/d", "/c", "for %I in (.) do @echo %~snxI"])
        .current_dir(folder)
        .output()
        .unwrap();
    let name = String::from_utf8_lossy(&said.stdout).trim().to_owned();
    assert!(!name.is_empty());
    name.chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '~'))
        .then_some(name)
}

fn plain_call(program: &Path) -> std::process::Output {
    Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command"])
        .arg(program)
        .output()
        .unwrap()
}

#[test]
fn a_program_under_a_name_that_needs_quotes_starts_by_a_plain_call() {
    let system = PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("System32");
    for name in ["Иван Петров", "Петров", "O'Neil Smith"] {
        let folder = Folder::new(name);
        let program = folder.0.join("who-am-i.exe");
        std::fs::copy(system.join("whoami.exe"), &program).unwrap();

        let bare = bare_path(&program);

        if bare == program {
            // The disk of this machine keeps no short names, and the hook advises its pipe.
            assert_eq!(
                short_name(&folder.0),
                None,
                "{name} has one that stands bare"
            );
            println!("no short name for {name}: the call itself is not checked");
            continue;
        }
        let text = bare.to_str().unwrap();
        assert!(text.is_ascii() && !text.contains([' ', '\'']), "{text}");
        assert_eq!(
            bare.file_name(),
            program.file_name(),
            "a name that stands bare stays"
        );
        let answer = plain_call(&bare);
        assert!(
            answer.status.success() && !answer.stdout.is_empty(),
            "{text}: {}",
            String::from_utf8_lossy(&answer.stderr)
        );
    }
}

#[test]
fn a_program_that_is_not_there_keeps_its_path() {
    let missing = std::env::temp_dir()
        .join("aw нет такой папки")
        .join("x.exe");
    assert_eq!(bare_path(&missing), missing);
}
