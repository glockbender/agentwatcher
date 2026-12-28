//! Repository-local Git gates. Verify the same tree that Git is about to record or send.
mod changes;
mod turn;

use std::{
    collections::BTreeSet,
    io::{self, BufRead},
    path::PathBuf,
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

/// The commit each pushed branch has on the remote now, all zeros for a new branch. Tags and
/// deletions are left out.
fn commits_replaced(lines: impl BufRead, head: &str) -> Result<Vec<String>, String> {
    let mut replaced = Vec::new();
    for line in lines.lines() {
        let line = line.map_err(|e| e.to_string())?;
        let fields: Vec<_> = line.split_whitespace().collect();
        let [_, local, remote, old] = fields.as_slice() else {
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
        replaced.push((*old).to_owned());
    }
    Ok(replaced)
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
    let pushed = if pushing { Some(head()?) } else { None };
    let mut replaced = Vec::new();
    if let Some(pushed) = &pushed {
        replaced = commits_replaced(io::stdin().lock(), pushed)?;
        if replaced.is_empty() {
            println!("pre-push: only tags or deletions; skipping the branch gate");
            return Ok(());
        }
    }
    refuse_other_changes(command, pushing)?;
    let passed = passed_checks(pushing);
    // Only a push takes the word of an earlier run: it sends what a commit has just checked.
    if pushing && passed.as_ref().is_some_and(PassedChecks::are_recorded) {
        println!("{command}: these files have already passed the checks here; not repeating them");
    } else {
        // The choice is made from these files: one staged later was not in it.
        let checked = tree(pushing);
        let selection = if pushing {
            changes::of_push(&replaced)
        } else {
            changes::of_commit(checked.as_deref())
        };
        let documents = selection.as_ref().is_some_and(BTreeSet::is_empty);
        if documents {
            println!("{command}: only documents change; running only their checks");
        }
        // The rest of the files stands on the run that checked them: where that run is neither
        // recorded here nor behind a branch work is merged into, this one is not recorded either.
        let passed = passed.filter(|passed| {
            selection.is_none() || passed.stands_on_recorded_files() || changes::head_is_checked()
        });
        // Held until the checks end. The document checks take seconds and wait for nobody.
        let _turn = if documents { None } else { turn::wait(command) };
        refuse_another_commit(pushed.as_deref())?;
        refuse_other_changes(command, pushing)?;
        if !pushing {
            refuse_another_tree(checked.as_deref())?;
        }
        run_checks(command, &selection)?;
        if pushing {
            refuse_other_changes(command, pushing)?;
        } else {
            refuse_another_tree(checked.as_deref())?;
        }
        // An edit made while the checks ran may be in what they built.
        if let Some(passed) = passed
            && is_what_goes_out(pushing).is_ok_and(|clean| clean)
            && tree(pushing).as_ref() == Some(&passed.tree)
        {
            passed.record();
        }
    }
    refuse_another_commit(pushed.as_deref())?;
    if pushing { check_the_release() } else { Ok(()) }
}

fn head() -> Result<String, String> {
    let head = git(&["rev-parse", "HEAD"])?;
    Ok(String::from_utf8_lossy(&head).trim().to_owned())
}

/// Git chose what to push before it started the gate, so a commit checked out since then would be
/// checked in its place.
fn refuse_another_commit(pushed: Option<&str>) -> Result<(), String> {
    match pushed {
        Some(pushed) if head()? != pushed => {
            Err("pre-push: another commit was checked out before the gate ended; push again".into())
        }
        _ => Ok(()),
    }
}

/// Git reads the index again after the gate, so a file staged since the checks began would be
/// committed without them.
fn refuse_another_tree(checked: Option<&str>) -> Result<(), String> {
    match (checked, tree(false)) {
        (Some(checked), Some(tree)) if tree != checked => {
            Err("pre-commit: other files were staged before the gate ended; commit again".into())
        }
        _ => Ok(()),
    }
}

fn refuse_other_changes(command: &str, pushing: bool) -> Result<(), String> {
    if is_what_goes_out(pushing)? {
        return Ok(());
    }
    Err(format!(
        "{command}: the working tree contains changes outside the commit being checked"
    ))
}

/// Whether the working tree holds exactly what the commit or the push takes.
fn is_what_goes_out(pushing: bool) -> Result<bool, String> {
    let mut diff = Command::new("git");
    diff.args(["diff", "--quiet"]);
    if pushing {
        diff.arg("HEAD");
    }
    Ok(diff.status().map_err(|e| e.to_string())?.success()
        && git(&["ls-files", "--others", "--exclude-standard", "-z"])?.is_empty())
}

/// The Git tree being checked. Another program that holds the index can make it unknown, which
/// must cost a repeated run and never a refused commit.
fn tree(pushing: bool) -> Option<String> {
    let tree = if pushing {
        git(&["rev-parse", "HEAD^{tree}"])
    } else {
        // The index Git hands the hook holds what the commit will hold.
        git(&["write-tree"])
    };
    Some(String::from_utf8_lossy(&tree.ok()?).trim().to_owned())
}

/// The record that this worktree's files passed the checks, kept in its Git folder.
///
/// The list of checks and the Rust toolchain are files of the tree, so the tree names them too.
/// What the tree does not name are the system, Git and, on a Mac, Swift.
struct PassedChecks {
    file: PathBuf,
    tree: String,
    tools: String,
}

/// The record a passed run would leave. Without it the checks run and nothing is remembered.
fn passed_checks(pushing: bool) -> Option<PassedChecks> {
    let tree = tree(pushing)?;
    let file = git(&[
        "rev-parse",
        "--path-format=absolute",
        "--git-path",
        "agent-watch-gate",
    ])
    .ok()?;
    let file = String::from_utf8(file).ok()?;
    Some(PassedChecks {
        file: file.trim_end_matches(['\r', '\n']).into(),
        tools: tool_versions()?,
        tree,
    })
}

impl PassedChecks {
    fn text(&self, tree: &str) -> String {
        format!("{tree}\n{}", self.tools)
    }

    fn record_names(&self, tree: &str) -> bool {
        std::fs::read_to_string(&self.file).is_ok_and(|text| text == self.text(tree))
    }

    fn are_recorded(&self) -> bool {
        self.record_names(&self.tree)
    }

    /// Whether the files of `HEAD`, which a commit changes, have passed the checks here.
    fn stands_on_recorded_files(&self) -> bool {
        tree(true).is_some_and(|head| self.record_names(&head))
    }

    /// A record that cannot be written costs the next push a full run, never this gate.
    fn record(&self) {
        if let Err(error) = std::fs::write(&self.file, self.text(&self.tree)) {
            eprintln!("{}: {error}", self.file.display());
        }
    }
}

/// The versions of what the checks use and the repository does not pin.
fn tool_versions() -> Option<String> {
    #[cfg(target_os = "macos")]
    const TOOLS: [&[&str]; 4] = [
        &["git", "--version"],
        &["sw_vers"],
        &["swift", "--version"],
        // Names the SDK and the Xcode or Command Line Tools it comes from.
        &["xcrun", "--show-sdk-path"],
    ];
    #[cfg(windows)]
    const TOOLS: [&[&str]; 2] = [&["git", "--version"], &["cmd", "/c", "ver"]];
    #[cfg(not(any(target_os = "macos", windows)))]
    const TOOLS: [&[&str]; 2] = [&["git", "--version"], &["uname", "-srm"]];
    let mut versions = String::new();
    for tool in TOOLS {
        let (program, arguments) = tool.split_first()?;
        let output = Command::new(program).args(arguments).output().ok()?;
        if !output.status.success() {
            return None;
        }
        versions.push_str(&String::from_utf8_lossy(&output.stdout));
    }
    Some(versions)
}

fn run_checks(command: &str, selection: &changes::Selection) -> Result<(), String> {
    let index = if std::env::var_os("GIT_INDEX_FILE").is_some() {
        let index = git(&["rev-parse", "--path-format=absolute", "--git-path", "index"])?;
        let index = String::from_utf8(index).map_err(|e| e.to_string())?;
        Some(index.trim_end_matches('\n').to_owned())
    } else {
        None
    };
    #[cfg(not(windows))]
    {
        let tasks = changes::tasks(selection);
        if selection.as_ref().is_some_and(|groups| !groups.is_empty()) {
            println!(
                "{command}: this change can affect only: {}",
                tasks.join(", ")
            );
        }
        tasks
            .into_iter()
            .try_for_each(|task| run_task(task, index.as_deref()))
    }
    #[cfg(windows)]
    {
        let _ = command;
        run_windows_checks(selection.is_some(), index.as_deref())
    }
}

/// What a push checks beside the files: the published release, whose probe is Unix only.
fn check_the_release() -> Result<(), String> {
    #[cfg(not(windows))]
    return run_task("probe-update", None);
    #[cfg(windows)]
    Ok(())
}

#[cfg(not(windows))]
fn run_task(task: &str, index: Option<&str>) -> Result<(), String> {
    let mut checks = Command::new("task");
    if let Some(index) = index {
        checks.env("AGENT_WATCH_VERIFY_INDEX", index);
    }
    // The optimisation of a release takes minutes and changes no answer a check looks at. Only a
    // gate leaves it out: `task verify` in CI tests what people get, and `task build-app` builds the
    // copy a person installs.
    checks.envs([
        ("CARGO_PROFILE_RELEASE_OPT_LEVEL", "1"),
        ("CARGO_PROFILE_RELEASE_LTO", "false"),
        ("CARGO_PROFILE_RELEASE_CODEGEN_UNITS", "16"),
    ]);
    isolate_repository(&mut checks)?;
    let status = checks.arg(task).status().map_err(|e| e.to_string())?;
    if !status.success() {
        return Err(format!("task {task}: {status}"));
    }
    Ok(())
}

/// The Rust toolchain every check builds with, as `task` pins it.
#[cfg(any(windows, test))]
const TOOLCHAIN: &str = "1.98.1";

/// Every Rust package of the repository.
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
/// checks. The push gate adds nothing: the release probe is Unix only.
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
            "--test-threads=6",
        ],
    ));
    checks
}

#[cfg(windows)]
fn run_windows_checks(documents: bool, index: Option<&str>) -> Result<(), String> {
    let this = std::env::current_exe().map_err(|e| e.to_string())?;
    for step in windows_checks() {
        let Some((program, arguments)) = step.split_first() else {
            continue;
        };
        // `devtool` runs the document checks and nothing else in this list.
        if documents && program != "devtool" {
            continue;
        }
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
    /// The packages the parts of the Windows job name under `key`.
    fn in_the_windows_job(key: &str) -> Vec<String> {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let workflow = std::fs::read_to_string(root.join(".github/workflows/verify.yml")).unwrap();
        workflow
            .lines()
            .filter_map(|line| line.trim().strip_prefix(key)?.strip_prefix(": "))
            .flat_map(str::split_whitespace)
            .map(str::to_owned)
            .collect()
    }

    #[test]
    fn the_windows_gate_lints_and_tests_what_the_windows_job_does() {
        assert_eq!(in_the_windows_job("lint"), WINDOWS_CLIPPY);
        let mut in_job = in_the_windows_job("test");
        in_job.sort();
        let mut in_gate: Vec<String> = windows_checks()
            .into_iter()
            .filter(|step| step.get(4).is_some_and(|command| command == "test"))
            .filter_map(|step| step.get(6)?.split('/').nth(1).map(str::to_owned))
            .collect();
        in_gate.sort();
        // Git protection's tests run twice, the second time with the fixture.
        in_gate.dedup();
        assert_eq!(in_job, in_gate);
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
        let replaced = |lines: &str| commits_replaced(lines.as_bytes(), "abc");
        assert!(
            replaced("tag def refs/tags/v1 000\nold 000 refs/heads/old abc\n")
                .unwrap()
                .is_empty()
        );
        assert_eq!(
            replaced("tag def refs/tags/v1 000\nmain abc refs/heads/main def\n").unwrap(),
            ["def"]
        );
        assert!(replaced("old def refs/heads/old abc\n").is_err());
    }
}
