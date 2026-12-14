//! Repository-local Git gates. Verify the same tree that Git is about to record or send.
use std::{
    io::{self, BufRead},
    process::Command,
};

fn git(args: &[&str]) -> Result<Vec<u8>, String> {
    let output = Command::new("git")
        .args(args)
        .output()
        .map_err(|e| e.to_string())?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).into_owned());
    }
    Ok(output.stdout)
}

fn needs_branch_check(lines: impl BufRead, head: &str) -> Result<bool, String> {
    let mut branches = false;
    for line in lines.lines() {
        let line = line.map_err(|e| e.to_string())?;
        let fields: Vec<_> = line.split_whitespace().collect();
        let [_, local, remote, _] = fields.as_slice() else {
            return Err("Invalid Git pre-push input".into());
        };
        if local.bytes().all(|b| b == b'0') || remote.starts_with("refs/tags/") {
            continue;
        }
        if *local != head {
            return Err(
                "pre-push: check out the commit being pushed before running the gate".into(),
            );
        }
        branches = true;
    }
    Ok(branches)
}

// Git exports its repository location to hooks. Every test Git process must discover its own working directory.
fn isolate_repository(command: &mut Command) -> Result<(), String> {
    let names = git(&["rev-parse", "--local-env-vars"])?;
    for name in String::from_utf8(names).map_err(|e| e.to_string())?.lines() {
        command.env_remove(name);
    }
    Ok(())
}

pub fn run(command: &str) -> Result<(), String> {
    let pushing = command == "pre-push";
    if pushing {
        let head = git(&["rev-parse", "HEAD"])?;
        if !needs_branch_check(io::stdin().lock(), String::from_utf8_lossy(&head).trim())? {
            println!("pre-push: only tags or deletions; skipping the branch gate");
            return Ok(());
        }
    }
    let mut diff = Command::new("git");
    diff.args(["diff", "--quiet"]);
    if pushing {
        diff.arg("HEAD");
    }
    if !diff.status().map_err(|e| e.to_string())?.success()
        || !git(&["ls-files", "--others", "--exclude-standard", "-z"])?.is_empty()
    {
        return Err(format!(
            "{command}: the working tree contains changes outside the commit being checked"
        ));
    }
    let index = if std::env::var_os("GIT_INDEX_FILE").is_some() {
        let index = git(&["rev-parse", "--path-format=absolute", "--git-path", "index"])?;
        let index = String::from_utf8(index).map_err(|e| e.to_string())?;
        Some(index.trim_end_matches('\n').to_owned())
    } else {
        None
    };
    #[cfg(not(windows))]
    {
        let task = if pushing { "verify-all" } else { "verify" };
        let mut checks = Command::new("task");
        if let Some(index) = &index {
            checks.env("AGENT_WATCH_VERIFY_INDEX", index);
        }
        isolate_repository(&mut checks)?;
        let status = checks.arg(task).status().map_err(|e| e.to_string())?;
        if !status.success() {
            return Err(format!("task {task}: {status}"));
        }
        Ok(())
    }
    #[cfg(windows)]
    run_windows_checks(index.as_deref())
}

/// The Rust toolchain every check builds with, as `task` pins it.
#[cfg(any(windows, test))]
const TOOLCHAIN: &str = "1.98.1";

/// Every Rust package of the repository. `native/shell-probe` holds none of them (AGENTS.md).
#[cfg(any(windows, test))]
const PACKAGES: [&str; 9] = [
    "core",
    "sender",
    "lookup",
    "windows-app",
    "windows-shell",
    "core-ffi",
    "devtool",
    "git-protection",
    "git-protection-e2e",
];

#[cfg(any(windows, test))]
fn cargo(command: &str, package: &str, rest: &[&str]) -> Vec<String> {
    let manifest = format!("native/{package}/Cargo.toml");
    [
        "rustup",
        "run",
        TOOLCHAIN,
        "cargo",
        command,
        "--manifest-path",
    ]
    .iter()
    .map(|word| (*word).to_owned())
    .chain([manifest])
    .chain(rest.iter().map(|word| (*word).to_owned()))
    .collect()
}

/// What a gate checks on Windows, in order: one program and its arguments a step, `devtool`
/// being this tool.
///
/// Windows has no `task` and no Swift, so both gates run what of `task verify` builds there:
/// the formatting of every package, Clippy where `task lint-rust` runs it on a package that
/// builds on Windows, the tests of the packages the Windows CI job tests, and the document
/// checks. The push gate adds nothing: the plugin check needs a JetBrains IDE 2026.1 and the
/// release probe is Unix only.
/// The packages Clippy checks on Windows, as the Windows job of `.github/workflows/verify.yml`
/// lists them.
#[cfg(any(windows, test))]
const WINDOWS_CLIPPY: [&str; 6] = [
    "core",
    "sender",
    "lookup",
    "windows-app",
    "windows-shell",
    "git-protection",
];

#[cfg(any(windows, test))]
fn windows_checks() -> Vec<Vec<String>> {
    let mut checks: Vec<_> = PACKAGES
        .iter()
        .map(|package| cargo("fmt", package, &["--check"]))
        .collect();
    // `windows-shell` only here: it builds on Windows alone, and macOS only formats it.
    for package in WINDOWS_CLIPPY {
        checks.push(cargo(
            "clippy",
            package,
            &["--locked", "--all-targets", "--", "-D", "warnings"],
        ));
    }
    for command in [
        &["check-troubleshooting"][..],
        &["check-docs"],
        &["measurements", "--check"],
    ] {
        checks.push(
            std::iter::once("devtool")
                .chain(command.iter().copied())
                .map(str::to_owned)
                .collect(),
        );
    }
    for package in [
        "core",
        "sender",
        "lookup",
        "windows-app",
        "windows-shell",
        "devtool",
        "git-protection",
    ] {
        checks.push(cargo("test", package, &["--locked"]));
    }
    checks.push(cargo(
        "test",
        "git-protection",
        &[
            "--locked",
            "--profile",
            "fixture",
            "--features",
            "mcp-fixture",
            "--test",
            "push",
            "--test",
            "protocol",
            "--test",
            "cli",
            "--",
            "--test-threads=2",
        ],
    ));
    checks
}

#[cfg(windows)]
fn run_windows_checks(index: Option<&str>) -> Result<(), String> {
    let this = std::env::current_exe().map_err(|e| e.to_string())?;
    for step in windows_checks() {
        let Some((program, arguments)) = step.split_first() else {
            continue;
        };
        println!("gate: {}", step.join(" "));
        let mut check = if program == "devtool" {
            Command::new(&this)
        } else {
            Command::new(program)
        };
        check.args(arguments);
        if let Some(index) = index {
            check.env("AGENT_WATCH_VERIFY_INDEX", index);
        }
        isolate_repository(&mut check)?;
        let status = check.status().map_err(|e| format!("{program}: {e}"))?;
        if !status.success() {
            return Err(format!("{}: {status}", step.join(" ")));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    // The gates are Git hooks of a Unix checkout, and the fixture is made with `mktemp`.
    #[cfg(unix)]
    #[test]
    fn test_git_discovers_its_fixture_when_started_from_a_repository_hook() {
        let scratch = Command::new("mktemp")
            .args(["-d", "-t", "agent-watch-gate"])
            .output()
            .unwrap();
        assert!(scratch.status.success());
        let dir = std::path::PathBuf::from(String::from_utf8(scratch.stdout).unwrap().trim());
        let git_in_fixture = |args: &[&str]| {
            let mut command = Command::new("git");
            command
                .current_dir(&dir)
                .args(args)
                .env("GIT_DIR", dir.join("unrelated-metadata"))
                .env("GIT_WORK_TREE", dir.join("unrelated-checkout"))
                .env("GIT_INDEX_FILE", dir.join("unrelated-index"));
            isolate_repository(&mut command).unwrap();
            let output = command.output().unwrap();
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
            String::from_utf8(output.stdout).unwrap()
        };
        git_in_fixture(&["init", "-q", "--template="]);
        let top = git_in_fixture(&["rev-parse", "--show-toplevel"]);
        assert_eq!(
            std::fs::canonicalize(top.trim()).unwrap(),
            std::fs::canonicalize(&dir).unwrap()
        );
        assert!(dir.join(".git").is_dir());
        assert!(!dir.join("unrelated-metadata").exists());
        #[cfg(target_os = "macos")]
        assert!(
            Command::new("/usr/bin/trash")
                .arg(dir)
                .status()
                .unwrap()
                .success()
        );
    }
    #[test]
    fn the_windows_gate_lints_what_the_windows_job_lints() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let workflow = std::fs::read_to_string(root.join(".github/workflows/verify.yml")).unwrap();
        let lines: Vec<&str> = workflow.lines().collect();
        let clippy = lines
            .iter()
            .position(|line| line.contains("cargo clippy"))
            .expect("the workflow runs Clippy");
        let loop_line = lines[..clippy]
            .iter()
            .rev()
            .find(|line| line.contains("for package in"))
            .expect("Clippy runs in a loop over packages");
        let in_job: Vec<&str> = loop_line
            .split("for package in")
            .nth(1)
            .and_then(|rest| rest.split(';').next())
            .unwrap_or_default()
            .split_whitespace()
            .collect();
        assert_eq!(in_job, WINDOWS_CLIPPY);
    }

    #[test]
    fn the_windows_gate_formats_every_rust_package_task_formats() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let mut on_disk: Vec<String> = std::fs::read_dir(root.join("native"))
            .unwrap()
            .filter_map(Result::ok)
            .filter(|entry| entry.path().join("Cargo.toml").is_file())
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect();
        on_disk.sort();
        let taskfile = std::fs::read_to_string(root.join("Taskfile.yml")).unwrap();
        let mut in_task: Vec<String> = taskfile
            .lines()
            .filter(|line| line.contains("cargo fmt --check"))
            .filter_map(|line| line.split("native/").nth(1))
            .filter_map(|rest| rest.split('/').next())
            .map(str::to_owned)
            .collect();
        in_task.sort();
        let mut in_gate: Vec<String> = windows_checks()
            .into_iter()
            .filter(|step| step.get(4).is_some_and(|command| command == "fmt"))
            .filter_map(|step| step.get(6).cloned())
            .map(|manifest| manifest.split('/').nth(1).unwrap_or_default().to_owned())
            .collect();
        in_gate.sort();
        let mut packages = PACKAGES.map(str::to_owned).to_vec();
        packages.sort();
        assert_eq!(on_disk, packages, "a package was added or removed");
        assert_eq!(in_task, packages, "task lint-rust formats other packages");
        assert_eq!(in_gate, packages);
    }

    #[test]
    fn a_mixed_push_checks_only_the_branches_being_sent() {
        assert!(
            !needs_branch_check(
                "tag def refs/tags/v1 000\nold 000 refs/heads/old abc\n".as_bytes(),
                "abc"
            )
            .unwrap()
        );
        assert!(
            needs_branch_check(
                "tag def refs/tags/v1 000\nmain abc refs/heads/main def\n".as_bytes(),
                "abc"
            )
            .unwrap()
        );
        assert!(needs_branch_check("old def refs/heads/old abc\n".as_bytes(), "abc").is_err());
    }
}
