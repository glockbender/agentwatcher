//! What a gate runs: everything, the checks a change can affect, or, at a push, nothing the commit
//! gate has already run.
//!
//! The hooks here start the built program itself, and `task` and the tools it asks for their
//! versions are recorders: how a hook reaches the program through `scripts/devtool` is tested
//! beside `hooks.rs`. Windows has no `task` for the gates to call.

#![cfg(unix)]

use std::{
    env, fs,
    io::{BufRead, BufReader},
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
    sync::atomic::{AtomicU32, Ordering},
};

/// Records its call. A file `fail-<task>` beside the log makes that task fail, a file `edit` makes
/// it change a tracked file, a file `stage` makes it stage that change too, and a file `commit`
/// makes it check out another commit.
const TASK: &str = "#!/bin/sh
folder=$(dirname \"$TASK_LOG\")
echo \"$1\" >> \"$TASK_LOG\"
echo \"$CARGO_PROFILE_RELEASE_OPT_LEVEL $CARGO_PROFILE_RELEASE_LTO $CARGO_PROFILE_RELEASE_CODEGEN_UNITS\" > \"$folder/optimisation\"
[ ! -e \"$folder/edit\" ] || echo edited >> tracked
[ ! -e \"$folder/stage\" ] || { echo staged >> tracked; git add tracked; }
[ ! -e \"$folder/commit\" ] || git commit --quiet --no-verify --allow-empty -m meanwhile
[ ! -e \"$folder/fail-$1\" ]
";

/// A repository with the gates installed, worked on in a linked worktree.
struct Repository {
    base: PathBuf,
    worktree: PathBuf,
}

impl Drop for Repository {
    fn drop(&mut self) {
        // The folder is this test's own; a file the system still holds is left behind.
        let _ = fs::remove_dir_all(&self.base);
    }
}

fn write_program(path: &Path, text: &str) {
    fs::write(path, text).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

#[track_caller]
fn assert_succeeded(done: &Output) {
    assert!(
        done.status.success(),
        "{}",
        String::from_utf8_lossy(&done.stderr)
    );
}

impl Repository {
    fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let base = env::temp_dir().join(format!(
            "agent-watch-passed-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(base.join("bin")).unwrap();
        fs::write(
            base.join("gitconfig"),
            "[user]\n\tname = Test\n\temail = test@example.invalid\n\
             [commit]\n\tgpgsign = false\n[init]\n\tdefaultBranch = main\n",
        )
        .unwrap();
        let repository = Self {
            worktree: base.join("worktree"),
            base,
        };
        write_program(&repository.base.join("bin/task"), TASK);
        repository.install_tools("1");
        let base = &repository.base;
        for arguments in [
            &["init", "--quiet", "--bare", "remote.git"][..],
            &["init", "--quiet", "main"],
        ] {
            assert_succeeded(&repository.git_in(base, arguments));
        }
        let main = base.join("main");
        fs::write(main.join("tracked"), "text\n").unwrap();
        for arguments in [
            &["remote", "add", "origin", "../remote.git"][..],
            &["add", "."],
            &["commit", "--quiet", "-m", "first"],
            &["worktree", "add", "--quiet", "-b", "topic", "../worktree"],
        ] {
            assert_succeeded(&repository.git_in(&main, arguments));
        }
        // Installed last, so that no gate has seen the commit above.
        let hooks = main.join(".git/hooks");
        fs::create_dir_all(&hooks).unwrap();
        for gate in ["pre-commit", "pre-push"] {
            let program = env!("CARGO_BIN_EXE_agent-watch-devtool");
            write_program(
                &hooks.join(gate),
                &format!("#!/bin/sh\nexec \"{program}\" {gate}\n"),
            );
        }
        repository
    }

    /// The tools whose versions a record names, on macOS and elsewhere.
    fn install_tools(&self, version: &str) {
        for name in ["swift", "xcrun", "sw_vers", "uname"] {
            write_program(
                &self.base.join("bin").join(name),
                &format!("#!/bin/sh\necho {name} {version}\n"),
            );
        }
    }

    /// Git in `folder`, seeing no Git setting of this machine. The gate runs these tests inside a
    /// commit, where `GIT_DIR` and `GIT_INDEX_FILE` name the real repository; left in place, they
    /// would point the command at it.
    fn git_in(&self, folder: &Path, arguments: &[&str]) -> Output {
        self.git_command(folder, arguments).output().unwrap()
    }

    fn git_command(&self, folder: &Path, arguments: &[&str]) -> Command {
        let mut command = Command::new("git");
        for (name, _) in env::vars_os() {
            if name.to_string_lossy().starts_with("GIT_") {
                command.env_remove(name);
            }
        }
        let mut path = self.base.join("bin").into_os_string();
        path.push(":");
        path.push(env::var_os("PATH").unwrap());
        command
            .args(arguments)
            .current_dir(folder)
            .env("PATH", path)
            .env("TASK_LOG", self.base.join("tasks"))
            .env("GIT_CONFIG_GLOBAL", self.base.join("gitconfig"))
            .env("GIT_CONFIG_NOSYSTEM", "1");
        command
    }

    fn git(&self, arguments: &[&str]) -> Output {
        self.git_in(&self.worktree, arguments)
    }

    fn change(&self) {
        fs::write(self.worktree.join("tracked"), "changed\n").unwrap();
    }

    /// A commit of a change that the gate checked.
    fn commit(&self) {
        self.change();
        assert_succeeded(&self.git(&["commit", "-am", "change"]));
        assert_eq!(self.take_tasks(), ["verify"]);
    }

    fn push(&self) -> Output {
        self.git(&["push", "--quiet", "origin", "topic"])
    }

    fn take_tasks(&self) -> Vec<String> {
        let log = self.base.join("tasks");
        let tasks = fs::read_to_string(&log)
            .map(|text| text.lines().map(str::to_owned).collect())
            .unwrap_or_default();
        let _ = fs::remove_file(log);
        tasks
    }

    #[track_caller]
    fn assert_push_runs(&self, tasks: &[&str]) {
        assert_succeeded(&self.push());
        assert_eq!(self.take_tasks(), tasks);
    }

    /// A file that tells the recorder what to do, until the returned value is dropped.
    fn instruct(&self, name: &str) -> Instruction {
        let file = self.base.join(name);
        fs::write(&file, "").unwrap();
        Instruction(file)
    }
}

struct Instruction(PathBuf);

impl Drop for Instruction {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

/// Git hands the hook the index in one of three ways; the last two are files made for this commit
/// alone.
#[test]
fn a_push_does_not_repeat_the_checks_of_a_staged_an_all_or_a_partial_commit() {
    for arguments in [
        &["commit", "-m", "change"][..],
        &["commit", "-a", "-m", "change"],
        &["commit", "-m", "change", "tracked"],
    ] {
        let repo = Repository::new();
        repo.change();
        if arguments.len() == 3 {
            assert_succeeded(&repo.git(&["add", "tracked"]));
        }
        assert_succeeded(&repo.git(arguments));
        assert_eq!(repo.take_tasks(), ["verify"], "{arguments:?}");

        assert_succeeded(&repo.push());

        assert_eq!(repo.take_tasks(), ["probe-update"], "{arguments:?}");
    }
}

#[test]
fn a_push_checks_a_commit_made_past_the_gate() {
    let repo = Repository::new();
    repo.commit();
    fs::write(repo.worktree.join("tracked"), "another change\n").unwrap();
    assert_succeeded(&repo.git(&["commit", "--no-verify", "-am", "past the gate"]));

    repo.assert_push_runs(&["verify", "probe-update"]);
}

#[test]
fn a_push_checks_what_only_another_worktree_has_checked() {
    let repo = Repository::new();
    repo.commit();
    let other = repo.base.join("other");
    assert_succeeded(&repo.git(&["worktree", "add", "--quiet", "-b", "other", "../other"]));

    assert_succeeded(&repo.git_in(&other, &["push", "--quiet", "origin", "other"]));

    assert_eq!(repo.take_tasks(), ["verify", "probe-update"]);
}

#[test]
fn failed_checks_are_not_remembered_as_passed() {
    let repo = Repository::new();
    repo.change();
    {
        let _failing = repo.instruct("fail-verify");
        assert!(!repo.git(&["commit", "-am", "change"]).status.success());
    }
    assert_succeeded(&repo.git(&["commit", "--no-verify", "-am", "change"]));
    repo.take_tasks();

    repo.assert_push_runs(&["verify", "probe-update"]);
}

#[test]
fn a_push_whose_probe_failed_repeats_only_the_probe() {
    let repo = Repository::new();
    {
        let _failing = repo.instruct("fail-probe-update");
        assert!(!repo.push().status.success());
    }
    assert_eq!(repo.take_tasks(), ["verify", "probe-update"]);

    repo.assert_push_runs(&["probe-update"]);
}

#[test]
fn checks_of_files_that_changed_meanwhile_are_not_remembered() {
    let repo = Repository::new();
    {
        let _editing = repo.instruct("edit");
        repo.commit();
    }
    assert_succeeded(&repo.git(&["checkout", "--quiet", "--", "tracked"]));

    repo.assert_push_runs(&["verify", "probe-update"]);
}

#[test]
fn a_push_fails_when_other_files_were_checked_instead() {
    let repo = Repository::new();
    {
        let _editing = repo.instruct("edit");
        assert!(!repo.push().status.success());
    }
    assert_eq!(repo.take_tasks(), ["verify"]);
}

#[test]
fn a_commit_fails_when_other_files_were_staged_meanwhile() {
    let repo = Repository::new();
    repo.change();
    assert_succeeded(&repo.git(&["add", "tracked"]));
    {
        let _staging = repo.instruct("stage");
        assert!(!repo.git(&["commit", "-m", "change"]).status.success());
    }
    assert_eq!(repo.take_tasks(), ["verify"]);

    assert_succeeded(&repo.git(&["commit", "-m", "change"]));
}

#[test]
fn a_push_fails_when_another_commit_was_checked_instead() {
    let repo = Repository::new();
    {
        let _committing = repo.instruct("commit");
        assert!(!repo.push().status.success());
    }
    assert_eq!(repo.take_tasks(), ["verify"]);

    // The other commit holds the same files.
    repo.assert_push_runs(&["probe-update"]);
}

#[test]
fn a_push_repeats_the_checks_after_a_tool_changed() {
    let repo = Repository::new();
    repo.commit();
    repo.install_tools("2");

    repo.assert_push_runs(&["verify", "probe-update"]);
}

#[test]
fn a_commit_always_runs_the_checks() {
    let repo = Repository::new();
    repo.commit();

    assert_succeeded(&repo.git(&["commit", "--allow-empty", "-m", "the same files"]));

    assert_eq!(repo.take_tasks(), ["verify"]);
}

#[test]
fn a_gate_that_cannot_name_the_tree_checks_it_and_remembers_nothing() {
    let repo = Repository::new();
    // Another program holds the index; `git hook` starts the gate as a commit would.
    let lock = repo.base.join("main/.git/worktrees/worktree/index.lock");
    fs::write(&lock, "").unwrap();
    assert_succeeded(&repo.git(&["hook", "run", "pre-commit"]));
    fs::remove_file(&lock).unwrap();
    assert_eq!(repo.take_tasks(), ["verify"]);

    repo.assert_push_runs(&["verify", "probe-update"]);
}

impl Repository {
    fn commit_document(&self, options: &[&str]) {
        fs::create_dir_all(self.worktree.join("docs")).unwrap();
        let file = self.worktree.join("docs").join("new.md");
        let text = fs::read_to_string(&file).unwrap_or_default();
        fs::write(&file, text + "text\n").unwrap();
        assert_succeeded(&self.git(&["add", "docs"]));
        assert_succeeded(&self.git(&[&["commit", "-m", "a document"][..], options].concat()));
    }

    /// What is on a remote is what a push adds to.
    fn publish(&self) {
        assert_succeeded(&self.git(&["push", "--quiet", "--no-verify", "origin", "topic"]));
    }
}

#[test]
fn a_commit_of_documents_runs_only_their_checks_and_keeps_the_record() {
    let repo = Repository::new();
    repo.commit();

    repo.commit_document(&[]);

    assert_eq!(repo.take_tasks(), ["lint-documents"]);
    repo.assert_push_runs(&["probe-update"]);
}

#[test]
fn documents_over_files_nobody_checked_do_not_make_them_checked() {
    let repo = Repository::new();
    repo.publish();
    repo.change();
    assert_succeeded(&repo.git(&["commit", "--no-verify", "-am", "past the gate"]));

    repo.commit_document(&[]);

    assert_eq!(repo.take_tasks(), ["lint-documents"]);
    repo.assert_push_runs(&["verify", "probe-update"]);
}

#[test]
fn a_push_of_nothing_but_documents_runs_only_their_checks() {
    let repo = Repository::new();
    repo.publish();
    repo.commit_document(&["--no-verify"]);

    repo.assert_push_runs(&["lint-documents", "probe-update"]);
}

#[test]
fn a_document_does_not_carry_unchecked_code_from_another_branch() {
    let repo = Repository::new();
    repo.publish();
    assert_succeeded(&repo.git(&["switch", "--quiet", "-c", "side"]));
    repo.change();
    assert_succeeded(&repo.git(&["commit", "--no-verify", "-am", "past the gate"]));
    assert_succeeded(&repo.git(&["push", "--quiet", "--no-verify", "origin", "side"]));
    repo.commit_document(&["--no-verify"]);

    assert_succeeded(&repo.git(&["push", "--quiet", "origin", "side:topic"]));

    assert_eq!(repo.take_tasks(), ["verify", "probe-update"]);
}

#[test]
fn a_forced_push_that_takes_code_away_runs_everything() {
    let repo = Repository::new();
    repo.change();
    assert_succeeded(&repo.git(&["commit", "--no-verify", "-am", "past the gate"]));
    fs::write(repo.worktree.join("tracked"), "repaired\n").unwrap();
    assert_succeeded(&repo.git(&["commit", "--no-verify", "-am", "the repair"]));
    repo.assert_push_runs(&["verify", "probe-update"]);
    assert_succeeded(&repo.git(&["reset", "--quiet", "--hard", "HEAD~1"]));
    repo.commit_document(&["--no-verify"]);

    assert_succeeded(&repo.git(&["push", "--quiet", "--force", "origin", "topic"]));

    assert_eq!(repo.take_tasks(), ["verify", "probe-update"]);
}

#[test]
fn a_new_branch_of_documents_runs_only_their_checks_when_it_grew_from_a_checked_branch() {
    let repo = Repository::new();
    let publish_as = |branch: &str| {
        let to = format!("HEAD:refs/heads/{branch}");
        assert_succeeded(&repo.git(&["push", "--quiet", "--no-verify", "origin", &to]));
    };
    let push_new = |branch: &str| {
        let to = format!("HEAD:refs/heads/{branch}");
        assert_succeeded(&repo.git(&["push", "--quiet", "origin", &to]));
        repo.take_tasks()
    };
    publish_as("main");
    repo.commit_document(&["--no-verify"]);
    assert_eq!(push_new("a"), ["lint-documents", "probe-update"]);

    // Code that only another branch has, then the same code inside a merge into the checked one.
    repo.change();
    assert_succeeded(&repo.git(&["commit", "--no-verify", "-am", "past the gate"]));
    publish_as("side");
    repo.commit_document(&["--no-verify"]);
    assert_eq!(push_new("b"), ["verify", "probe-update"]);
    assert_succeeded(&repo.git(&["switch", "--quiet", "--detach", "origin/main"]));
    let merge = ["merge", "--quiet", "--no-ff", "--no-edit", "origin/side"];
    assert_succeeded(&repo.git(&merge));
    publish_as("main");
    assert_succeeded(&repo.git(&["switch", "--quiet", "topic"]));
    repo.commit_document(&["--no-verify"]);
    assert_eq!(push_new("c"), ["verify", "probe-update"]);
}

#[test]
fn a_document_committed_with_code_runs_everything() {
    let repo = Repository::new();
    repo.change();
    assert_succeeded(&repo.git(&["add", "tracked"]));

    repo.commit_document(&[]);

    assert_eq!(repo.take_tasks(), ["verify"]);
}

/// What a change of the Swift tests alone runs.
const SWIFT: [&str; 4] = ["lint-documents", "lint-swift", "test-swift", "build"];

impl Repository {
    fn commit_swift_test(&self, name: &str) -> Output {
        fs::create_dir_all(self.worktree.join("Tests")).unwrap();
        fs::write(self.worktree.join("Tests").join(name), "text\n").unwrap();
        assert_succeeded(&self.git(&["add", "Tests"]));
        self.git(&["commit", "-m", "a test"])
    }
}

#[test]
fn a_commit_runs_what_its_files_can_affect_and_a_push_does_not_repeat_it() {
    let repo = Repository::new();
    repo.commit();

    assert_succeeded(&repo.commit_swift_test("a.swift"));

    assert_eq!(repo.take_tasks(), SWIFT);
    repo.assert_push_runs(&["probe-update"]);
}

#[test]
fn a_part_of_the_checks_does_not_make_unchecked_files_checked() {
    let repo = Repository::new();
    repo.publish();
    repo.change();
    assert_succeeded(&repo.git(&["commit", "--no-verify", "-am", "past the gate"]));

    assert_succeeded(&repo.commit_swift_test("a.swift"));

    assert_eq!(repo.take_tasks(), SWIFT);
    repo.assert_push_runs(&["verify", "probe-update"]);
}

#[test]
fn the_first_commit_on_a_checked_branch_is_not_checked_again_by_its_push() {
    let repo = Repository::new();
    assert_succeeded(&repo.git(&["push", "--quiet", "--no-verify", "origin", "HEAD:main"]));

    assert_succeeded(&repo.commit_swift_test("a.swift"));

    assert_eq!(repo.take_tasks(), SWIFT);
    repo.assert_push_runs(&["probe-update"]);
}

/// A branch can come from Windows, whose gate has no Swift, or past a gate.
#[test]
fn a_push_checks_what_its_branch_brought_to_the_remote_unchecked() {
    let repo = Repository::new();
    assert_succeeded(&repo.git(&["push", "--quiet", "--no-verify", "origin", "HEAD:main"]));
    fs::create_dir_all(repo.worktree.join("Sources")).unwrap();
    fs::write(repo.worktree.join("Sources/a.swift"), "text\n").unwrap();
    assert_succeeded(&repo.git(&["add", "Sources"]));
    assert_succeeded(&repo.git(&["commit", "--no-verify", "-m", "past the gate"]));
    repo.publish();

    fs::create_dir_all(repo.worktree.join("scripts")).unwrap();
    fs::write(repo.worktree.join("scripts/a.sh"), "text\n").unwrap();
    assert_succeeded(&repo.git(&["add", "scripts"]));
    assert_succeeded(&repo.git(&["commit", "-m", "a script"]));
    let rust = ["lint-documents", "lint-rust", "test-rust"];
    assert_eq!(repo.take_tasks(), rust);

    repo.assert_push_runs(&[
        "lint-documents",
        "lint-rust",
        "lint-swift",
        "test-rust",
        "test-swift",
        "build",
        "build-app",
        "probe-update",
    ]);
}

#[test]
fn a_file_staged_while_the_gate_waits_its_turn_stops_the_commit() {
    let repo = Repository::new();
    repo.commit();
    let turn = fs::File::create(repo.base.join("main/.git/agent-watch-gate.lock")).unwrap();
    turn.lock().unwrap();
    fs::create_dir_all(repo.worktree.join("Tests")).unwrap();
    fs::write(repo.worktree.join("Tests/a.swift"), "text\n").unwrap();
    assert_succeeded(&repo.git(&["add", "Tests"]));
    let mut commit = repo
        .git_command(&repo.worktree, &["commit", "-m", "a test"])
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut said = BufReader::new(commit.stderr.take().unwrap()).lines();
    assert!(said.any(|line| line.unwrap().contains("waiting for the gate")));

    fs::write(repo.worktree.join("tracked"), "changed again\n").unwrap();
    assert_succeeded(&repo.git(&["add", "tracked"]));
    drop(turn);

    let said: String = said.map(Result::unwrap).collect();
    assert!(!commit.wait().unwrap().success());
    assert!(said.contains("other files were staged"), "{said}");
    assert!(repo.take_tasks().is_empty());
}

#[test]
fn a_failed_part_stops_the_commit() {
    let repo = Repository::new();
    repo.commit();
    let failing = repo.instruct("fail-test-swift");

    assert!(!repo.commit_swift_test("a.swift").status.success());

    assert_eq!(repo.take_tasks(), SWIFT[..3]);
    drop(failing);
    assert_succeeded(&repo.commit_swift_test("a.swift"));
    assert_eq!(repo.take_tasks(), SWIFT);
}

#[test]
fn a_full_gate_waits_for_the_one_in_another_worktree_and_documents_do_not() {
    let repo = Repository::new();
    let turn = fs::File::create(repo.base.join("main/.git/agent-watch-gate.lock")).unwrap();
    turn.lock().unwrap();
    // Reads what a commit says until it says that it waits, or to its end.
    let commit = |arguments: &[&str]| {
        let mut commit = repo
            .git_command(&repo.worktree, arguments)
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut said = BufReader::new(commit.stderr.take().unwrap()).lines();
        let waits = said.any(|line| line.unwrap().contains("waiting for the gate"));
        (commit, said, waits)
    };

    fs::create_dir_all(repo.worktree.join("docs")).unwrap();
    fs::write(repo.worktree.join("docs").join("new.md"), "text\n").unwrap();
    assert_succeeded(&repo.git(&["add", "docs"]));
    let (mut documents, _said, waits) = commit(&["commit", "-m", "a document"]);
    assert!(!waits);
    assert!(documents.wait().unwrap().success());
    assert_eq!(repo.take_tasks(), ["lint-documents"]);

    repo.change();
    let (mut code, _said, waits) = commit(&["commit", "-am", "change"]);
    assert!(waits);
    assert!(repo.take_tasks().is_empty());
    drop(turn);
    assert!(code.wait().unwrap().success());
    assert_eq!(repo.take_tasks(), ["verify"]);
}

#[test]
fn a_gate_builds_without_the_optimisation_of_a_release() {
    let repo = Repository::new();
    repo.commit();

    let optimisation = fs::read_to_string(repo.base.join("optimisation")).unwrap();
    assert_eq!(optimisation, "1 false 16\n");
}

#[test]
fn a_push_with_a_merge_of_code_runs_everything() {
    let repo = Repository::new();
    repo.publish();
    assert_succeeded(&repo.git(&["switch", "--quiet", "-c", "side"]));
    repo.change();
    assert_succeeded(&repo.git(&["commit", "--no-verify", "-am", "past the gate"]));
    assert_succeeded(&repo.git(&["switch", "--quiet", "topic"]));
    let merge = [
        "merge",
        "--quiet",
        "--no-verify",
        "--no-ff",
        "--no-edit",
        "side",
    ];
    assert_succeeded(&repo.git(&merge));

    repo.assert_push_runs(&["verify", "probe-update"]);
}
