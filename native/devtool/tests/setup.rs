//! `devtool setup` as a program: where it installs, what it says and how it ends.
//!
//! What it installs and what it refuses is tested beside `hooks.rs`. Here is what only the
//! program shows: it works on the repository the caller stands in and not on the checkout it
//! was built from, and a refusal ends it with an error a person can read.

#![cfg(unix)]

use std::{
    env, fs,
    path::PathBuf,
    process::{Command, Output},
};

/// A repository of its own, with one gate in `.githooks/`.
struct Repository {
    base: PathBuf,
    root: PathBuf,
}

impl Drop for Repository {
    fn drop(&mut self) {
        // The folder is this test's own; a file the system still holds is left behind.
        let _ = fs::remove_dir_all(&self.base);
    }
}

impl Repository {
    fn new(name: &str) -> Self {
        let base = env::temp_dir().join(format!("agent-watch-setup-{}-{name}", std::process::id()));
        let root = base.join("repository");
        fs::create_dir_all(root.join(".githooks")).unwrap();
        fs::write(
            base.join("gitconfig"),
            "[user]\n\tname = Test\n\temail = test@example.invalid\n\
             [commit]\n\tgpgsign = false\n[init]\n\tdefaultBranch = main\n",
        )
        .unwrap();
        fs::write(root.join(".githooks").join("pre-commit"), "#!/bin/sh\n").unwrap();
        let repository = Self { base, root };
        for arguments in [
            &["init", "--quiet"][..],
            &["add", "."],
            &["commit", "--quiet", "-m", "a gate"],
        ] {
            let done = repository.command("git").args(arguments).output().unwrap();
            assert!(done.status.success(), "git {arguments:?}: {done:?}");
        }
        repository
    }

    /// A command in the repository that sees no Git setting of this machine. The gate runs
    /// these tests inside a commit, where `GIT_DIR` and `GIT_INDEX_FILE` name the real
    /// repository; left in place, they would point the command at it.
    fn command(&self, program: &str) -> Command {
        let mut command = Command::new(program);
        for (name, _) in env::vars_os() {
            if name.to_string_lossy().starts_with("GIT_") {
                command.env_remove(name);
            }
        }
        command
            .env("GIT_CONFIG_GLOBAL", self.base.join("gitconfig"))
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .current_dir(&self.root);
        command
    }

    fn setup(&self) -> Output {
        self.command(env!("CARGO_BIN_EXE_agent-watch-devtool"))
            .arg("setup")
            .output()
            .unwrap()
    }

    fn installed_gate(&self) -> PathBuf {
        self.root.join(".git").join("hooks").join("pre-commit")
    }
}

#[test]
fn setup_installs_into_the_repository_the_caller_stands_in() {
    let repository = Repository::new("installs");

    let run = repository.setup();

    assert!(run.status.success(), "{run:?}");
    assert_eq!(
        String::from_utf8_lossy(&run.stdout),
        "task setup: installed .git/hooks/pre-commit\n"
    );
    assert!(repository.installed_gate().is_file());
}

#[test]
fn a_refusal_ends_with_an_error_that_says_what_is_in_the_way() {
    let repository = Repository::new("refuses");
    let somebody_elses = "#!/bin/sh\necho mine\n";
    // Git makes the folder from a template, and an installation need not have one.
    fs::create_dir_all(repository.root.join(".git").join("hooks")).unwrap();
    fs::write(repository.installed_gate(), somebody_elses).unwrap();

    let run = repository.setup();

    assert_eq!(run.status.code(), Some(1), "{run:?}");
    let said = String::from_utf8_lossy(&run.stderr);
    assert!(
        said.starts_with("task setup: .git/hooks/pre-commit is a hook this setup did not write"),
        "{said}"
    );
    assert_eq!(
        fs::read_to_string(repository.installed_gate()).unwrap(),
        somebody_elses
    );
}
