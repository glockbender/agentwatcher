//! Installs the repository's Git gates so that every worktree runs the hooks of its own branch.
//!
//! The hooks live in `.githooks/`, one copy per branch. A small dispatcher in the shared hooks
//! folder (`<common git dir>/hooks/`) runs the copy in the worktree Git is working in.
//! `core.hooksPath` is left unset on purpose: Claude Code and the Claude desktop app rewrite it
//! to the main checkout's absolute path when they create a worktree, and every branch then ran
//! the main checkout's hooks. AGENTS.md, under Local development, has the details.
//!
//! Everything is read before anything is written: when something this setup did not write is
//! in the way, it changes nothing and says what to remove.
use std::{
    env,
    ffi::{OsStr, OsString},
    fs,
    path::{Component, Path, PathBuf},
    process::{Command, Output},
};

const MARKER: &str = "agent-watch git hook dispatcher";

/// What every installed hook is. A hook that differs from this by a byte is written again, and
/// one without `MARKER` in it is somebody else's and stops the setup.
const DISPATCHER: &str = r#"#!/bin/sh
# agent-watch git hook dispatcher, installed by `task setup`.
# Git starts a hook at the top of the worktree being committed or pushed from, so this runs that
# worktree's own copy: each branch is checked by the hooks it carries.
hook=".githooks/${0##*/}"
if [ ! -x "$hook" ]; then
    echo "${0##*/}: $(pwd) has no executable $hook, so no gate runs" >&2
    exit 0
fi
exec "$hook" "$@"
"#;

/// How Git is started: in this process's environment, or in one a test put together.
pub struct Git {
    environment: Option<Vec<(OsString, OsString)>>,
}

impl Git {
    pub const fn inherited() -> Self {
        Self { environment: None }
    }

    fn run(&self, cwd: &Path, arguments: &[&OsStr]) -> Result<Output, String> {
        let mut command = Command::new("git");
        command.current_dir(cwd).args(arguments);
        if let Some(environment) = &self.environment {
            command.env_clear().envs(environment.iter().cloned());
        }
        command.output().map_err(|error| format!("git: {error}"))
    }

    /// What Git printed, without the space around it; a failure is a refusal.
    fn output(&self, cwd: &Path, arguments: &[&OsStr]) -> Result<String, String> {
        let done = self.run(cwd, arguments)?;
        if !done.status.success() {
            let said: Vec<_> = arguments.iter().map(|one| one.to_string_lossy()).collect();
            return Err(format!(
                "git {} failed: {}",
                said.join(" "),
                String::from_utf8_lossy(&done.stderr).trim()
            ));
        }
        Ok(String::from_utf8_lossy(&done.stdout).trim().to_owned())
    }
}

fn words<'a>(arguments: &[&'a str]) -> Vec<&'a OsStr> {
    arguments.iter().map(|one| OsStr::new(*one)).collect()
}

/// Every `core.hooksPath` one config file sets.
fn config_values(git: &Git, file: &Path, cwd: &Path) -> Result<Vec<String>, String> {
    if !file.exists() {
        return Ok(Vec::new());
    }
    let mut arguments = words(&["config", "--file"]);
    arguments.push(file.as_os_str());
    arguments.extend(words(&["--get-all", "core.hooksPath"]));
    let done = git.run(cwd, &arguments)?;
    match done.status.code() {
        Some(0) => Ok(String::from_utf8_lossy(&done.stdout)
            .lines()
            .map(str::to_owned)
            .collect()),
        // Git's way of saying the key is not there.
        Some(1) => Ok(Vec::new()),
        _ => Err(format!(
            "{} cannot be read: {}",
            file.display(),
            String::from_utf8_lossy(&done.stderr).trim()
        )),
    }
}

fn worktree_roots(git: &Git, top: &Path) -> Result<Vec<PathBuf>, String> {
    let listing = git.output(top, &words(&["worktree", "list", "--porcelain"]))?;
    Ok(listing
        .lines()
        .filter_map(|line| line.strip_prefix("worktree "))
        .map(PathBuf::from)
        .collect())
}

/// `path` without the `.` and the `name/..` in it, as it is written and not as the disk has it.
fn tidy(path: &Path) -> PathBuf {
    let mut tidy = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir
                if matches!(tidy.components().next_back(), Some(Component::Normal(_))) =>
            {
                tidy.pop();
            }
            other => tidy.push(other),
        }
    }
    tidy
}

/// Where `path` really is, links followed as far as the path exists.
fn real(path: &Path) -> PathBuf {
    if let Ok(real) = fs::canonicalize(path) {
        return real;
    }
    match (path.parent(), path.file_name()) {
        (Some(parent), Some(name)) => real(parent).join(name),
        _ => path.to_path_buf(),
    }
}

/// True for the values an older `task setup` wrote and the ones Claude made of them.
///
/// The old setup wrote `.githooks`; Claude resolves it against the main checkout. A value
/// pointing at the `.githooks` of any worktree of this repository is one of those, not
/// somebody's own.
fn written_by_setup(value: &str, roots: &[PathBuf]) -> bool {
    let path = Path::new(value);
    if !path.is_absolute() {
        return tidy(path) == Path::new(".githooks");
    }
    roots
        .iter()
        .any(|root| real(path) == real(&root.join(".githooks")))
}

/// A path inside the shared Git folder as a person names it: `.git/hooks/pre-commit`.
fn short(path: &Path, common: &Path) -> String {
    let Ok(inside) = path.strip_prefix(common) else {
        return path.display().to_string();
    };
    let names: Vec<_> = inside
        .components()
        .map(|one| one.as_os_str().to_string_lossy())
        .collect();
    format!(".git/{}", names.join("/"))
}

/// What a setup is about to do, worked out before it does any of it.
struct Plan {
    common: PathBuf,
    /// The hooks the checkout carries, by name.
    names: Vec<String>,
    /// Config files to take `core.hooksPath` out of, with the values they hold.
    clean: Vec<(PathBuf, Vec<String>)>,
    /// What was seen and left alone.
    notes: Vec<String>,
}

/// Reads everything first and refuses before changing anything.
fn plan(git: &Git, top: &Path) -> Result<Plan, String> {
    let common = PathBuf::from(git.output(
        top,
        &words(&["rev-parse", "--path-format=absolute", "--git-common-dir"]),
    )?);
    let source = top.join(".githooks");
    if !source.is_dir() {
        return Err(format!(
            "{} is missing: run this from a checkout of the repository.",
            source.display()
        ));
    }
    let mut names: Vec<String> = fs::read_dir(&source)
        .map_err(|error| format!("{}: {error}", source.display()))?
        .filter_map(Result::ok)
        .filter(|entry| entry.path().is_file())
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    let roots = worktree_roots(git, top)?;

    for scope in ["--global", "--system"] {
        let done = git.run(top, &words(&["config", scope, "--get", "core.hooksPath"]))?;
        if done.status.success() {
            return Err(format!(
                "core.hooksPath is set in your {} Git config ({}). Git would run the hooks from \
                 there and never reach this repository's gates. Remove it (git config {scope} \
                 --unset core.hooksPath) and run task setup again.",
                &scope[2..],
                String::from_utf8_lossy(&done.stdout).trim()
            ));
        }
    }

    let repository = common.join("config");
    let values = config_values(git, &repository, top)?;
    if let Some(foreign) = values.iter().find(|value| !written_by_setup(value, &roots)) {
        return Err(format!(
            "core.hooksPath in .git/config is {foreign}, which this setup did not write. Remove \
             it (git config --unset-all core.hooksPath) and run task setup again."
        ));
    }
    let mut clean = vec![(repository, values)];

    let mut notes = Vec::new();
    for file in worktree_configs(&common) {
        let values = config_values(git, &file, top)?;
        let Some(first) = values.first() else {
            continue;
        };
        if values.iter().all(|value| written_by_setup(value, &roots)) {
            clean.push((file, values));
        } else {
            notes.push(format!(
                "left core.hooksPath={first} in {}: this setup did not write it",
                short(&file, &common)
            ));
        }
    }

    for name in &names {
        let target = common.join("hooks").join(name);
        let ours = !target.is_symlink()
            && fs::read(&target).map_or(!target.exists(), |text| {
                String::from_utf8_lossy(&text).contains(MARKER)
            });
        if !ours {
            return Err(format!(
                "{} is a hook this setup did not write. Move it aside and run task setup again.",
                short(&target, &common)
            ));
        }
    }
    clean.retain(|(_, values)| !values.is_empty());
    Ok(Plan {
        common,
        names,
        clean,
        notes,
    })
}

/// The per-worktree config files there can be: the main checkout's, then each linked
/// worktree's, by name.
fn worktree_configs(common: &Path) -> Vec<PathBuf> {
    let mut linked: Vec<PathBuf> = fs::read_dir(common.join("worktrees"))
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .map(|entry| entry.path().join("config.worktree"))
        .filter(|file| file.exists())
        .collect();
    linked.sort();
    let mut files = vec![common.join("config.worktree")];
    files.extend(linked);
    files
}

#[cfg(unix)]
fn is_executable(file: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    fs::metadata(file).is_ok_and(|about| about.permissions().mode() & 0o111 != 0)
}

#[cfg(unix)]
fn make_executable(file: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(file, fs::Permissions::from_mode(0o755))
}

/// Git for Windows keeps no executable bit: its shell starts a hook by the #! line in it.
#[cfg(not(unix))]
fn is_executable(file: &Path) -> bool {
    file.is_file()
}

#[cfg(not(unix))]
fn make_executable(_file: &Path) -> std::io::Result<()> {
    Ok(())
}

/// Puts the dispatcher in place of `target` in one step, so a hook is never half written.
fn write_dispatcher(target: &Path) -> std::io::Result<()> {
    let draft = target.with_extension(format!("{}.tmp", std::process::id()));
    fs::write(&draft, DISPATCHER)?;
    make_executable(&draft)?;
    fs::rename(&draft, target)
}

/// Installs the gates of the repository `top` belongs to, and says what it changed and what it
/// saw and left.
pub fn install(git: &Git, top: &Path) -> Result<Vec<String>, String> {
    let plan = plan(git, top)?;
    let mut changes = Vec::new();
    for (file, values) in &plan.clean {
        let mut arguments = words(&["config", "--file"]);
        arguments.push(file.as_os_str());
        arguments.extend(words(&["--unset-all", "core.hooksPath"]));
        git.output(top, &arguments)?;
        changes.push(format!(
            "removed core.hooksPath={} from {}",
            values[0],
            short(file, &plan.common)
        ));
    }

    let hooks = plan.common.join("hooks");
    fs::create_dir_all(&hooks).map_err(|error| format!("{}: {error}", hooks.display()))?;
    for name in &plan.names {
        let target = hooks.join(name);
        let in_place = fs::read(&target).is_ok_and(|text| text == DISPATCHER.as_bytes());
        if in_place && is_executable(&target) {
            continue;
        }
        write_dispatcher(&target).map_err(|error| format!("{}: {error}", target.display()))?;
        changes.push(format!("installed {}", short(&target, &plan.common)));
    }
    changes.extend(plan.notes);
    Ok(changes)
}

/// What a run prints: a line for each change, or one line saying there was none.
fn lines(changes: &[String]) -> Vec<String> {
    if changes.is_empty() {
        return vec!["task setup: nothing to change".to_owned()];
    }
    changes
        .iter()
        .map(|change| format!("task setup: {change}"))
        .collect()
}

/// `task setup`: installs the gates of the repository the current folder is in.
pub fn run() -> Result<(), String> {
    let git = Git::inherited();
    let installed = env::current_dir()
        .map_err(|error| error.to_string())
        .and_then(|cwd| git.output(&cwd, &words(&["rev-parse", "--show-toplevel"])))
        .and_then(|top| install(&git, Path::new(&top)));
    match installed {
        Ok(changes) => {
            for line in lines(&changes) {
                println!("{line}");
            }
            Ok(())
        }
        Err(refusal) => Err(format!("task setup: {refusal}")),
    }
}

#[cfg(test)]
mod tests {
    //! `task setup` against throwaway repositories: each worktree runs the gates of its own
    //! branch.
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    const PRE_COMMIT: &str = "#!/bin/sh\necho \"LABEL pre-commit\" >> \"$HOOK_LOG\"\n";
    const PRE_PUSH: &str = "#!/bin/sh\nread -r _local_ref _local_sha remote_ref _remote_sha\n\
                            echo \"LABEL pre-push $1 $remote_ref\" >> \"$HOOK_LOG\"\n";

    /// A repository whose `main` and `other` branches carry hooks that write their own name.
    ///
    /// `main` is checked out in the main checkout and `other` in a linked worktree beside it.
    struct Repository {
        base: PathBuf,
        git: Git,
        main: PathBuf,
        worktree: PathBuf,
        common: PathBuf,
        log: PathBuf,
    }

    impl Drop for Repository {
        fn drop(&mut self) {
            // The folder is this test's own; a file the system still holds is left behind.
            let _ = fs::remove_dir_all(&self.base);
        }
    }

    impl Repository {
        fn new() -> Self {
            static NEXT: AtomicU32 = AtomicU32::new(0);
            let base = env::temp_dir().join(format!(
                "agent-watch-hooks-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir_all(&base).unwrap();
            let log = base.join("hooks.log");
            let config = base.join("gitconfig");
            fs::write(
                &config,
                "[user]\n\tname = Test\n\temail = test@example.invalid\n\
                 [commit]\n\tgpgsign = false\n[init]\n\tdefaultBranch = main\n",
            )
            .unwrap();
            // The gate runs these tests inside a commit, where GIT_DIR and GIT_INDEX_FILE name
            // the real repository. Left in place, they would point every command here at it.
            let mut environment: Vec<(OsString, OsString)> = env::vars_os()
                .filter(|(name, _)| !name.to_string_lossy().starts_with("GIT_"))
                .collect();
            environment.push(("GIT_CONFIG_GLOBAL".into(), config.into()));
            environment.push(("GIT_CONFIG_NOSYSTEM".into(), "1".into()));
            environment.push(("HOOK_LOG".into(), log.clone().into()));

            let repository = Self {
                git: Git {
                    environment: Some(environment),
                },
                main: base.join("main"),
                worktree: base.join("worktree"),
                common: base.join("main").join(".git"),
                log,
                base,
            };
            let (base, main) = (&repository.base, &repository.main);
            repository.git_in(base, &["init", "--quiet", "--bare", "remote.git"]);
            repository.git_in(base, &["init", "--quiet", "main"]);
            let remote = base.join("remote.git");
            repository.git_in(main, &["remote", "add", "origin", remote.to_str().unwrap()]);
            repository.write_hooks("main");
            repository.git_in(
                main,
                &["commit", "--quiet", "--no-verify", "-m", "main hooks"],
            );
            repository.git_in(main, &["switch", "--quiet", "-c", "other"]);
            repository.write_hooks("other");
            repository.git_in(
                main,
                &["commit", "--quiet", "--no-verify", "-am", "other hooks"],
            );
            repository.git_in(main, &["switch", "--quiet", "main"]);
            repository.git_in(
                main,
                &[
                    "worktree",
                    "add",
                    "--quiet",
                    repository.worktree.to_str().unwrap(),
                    "other",
                ],
            );
            repository
        }

        fn run(&self, folder: &Path, program: &str, arguments: &[&str]) -> Output {
            let mut command = Command::new(program);
            command
                .current_dir(folder)
                .args(arguments)
                .stdin(std::process::Stdio::null())
                .env_clear()
                .envs(self.git.environment.iter().flatten().cloned());
            command.output().unwrap()
        }

        fn git_in(&self, folder: &Path, arguments: &[&str]) -> String {
            let done = self.run(folder, "git", arguments);
            assert!(
                done.status.success(),
                "git {}: {}",
                arguments.join(" "),
                String::from_utf8_lossy(&done.stderr)
            );
            String::from_utf8_lossy(&done.stdout).trim().to_owned()
        }

        fn write_hooks(&self, label: &str) {
            let hooks = self.main.join(".githooks");
            fs::create_dir_all(&hooks).unwrap();
            for (name, text) in [("pre-commit", PRE_COMMIT), ("pre-push", PRE_PUSH)] {
                let hook = hooks.join(name);
                fs::write(&hook, text.replace("LABEL", label)).unwrap();
                make_executable(&hook).unwrap();
            }
            self.git_in(&self.main, &["add", ".githooks"]);
        }

        /// What Claude Code and the Claude desktop app leave after creating a worktree.
        fn pin_like_claude(&self) {
            let pinned = self.main.join(".githooks");
            let pinned = pinned.to_str().unwrap();
            self.git_in(&self.main, &["config", "extensions.worktreeConfig", "true"]);
            self.git_in(&self.main, &["config", "core.hooksPath", pinned]);
            self.git_in(
                &self.worktree,
                &["config", "--worktree", "core.hooksPath", pinned],
            );
        }

        fn setup(&self) -> Result<Vec<String>, String> {
            install(&self.git, &self.main)
        }

        fn commit(&self, folder: &Path) -> Output {
            self.run(folder, "git", &["commit", "--allow-empty", "-m", "change"])
        }

        /// The `core.hooksPath` Git would use in `folder`, or `None` when none is set.
        fn hooks_path(&self, folder: &Path) -> Option<String> {
            let done = self.run(folder, "git", &["config", "--get", "core.hooksPath"]);
            done.status
                .success()
                .then(|| String::from_utf8_lossy(&done.stdout).trim().to_owned())
        }

        fn take_log(&self) -> Vec<String> {
            let lines = fs::read_to_string(&self.log)
                .map(|log| log.lines().map(str::to_owned).collect())
                .unwrap_or_default();
            let _ = fs::remove_file(&self.log);
            lines
        }

        fn hook(&self, name: &str) -> PathBuf {
            self.common.join("hooks").join(name)
        }
    }

    #[track_caller]
    fn assert_set_up(repository: &Repository, result: &Result<Vec<String>, String>) {
        assert!(result.is_ok(), "{result:?}");
        for name in ["pre-commit", "pre-push"] {
            let hook = fs::read_to_string(repository.hook(name)).unwrap();
            assert!(hook.contains("agent-watch git hook dispatcher"), "{name}");
        }
    }

    #[track_caller]
    fn assert_says(result: &Result<Vec<String>, String>, start: &str, end: &str) {
        let lines = result.as_ref().unwrap();
        assert!(
            lines
                .iter()
                .any(|line| line.starts_with(start) && line.ends_with(end)),
            "no line from {start:?} to {end:?} in {lines:?}"
        );
    }

    #[track_caller]
    fn assert_succeeded(done: &Output) {
        assert!(
            done.status.success(),
            "{}",
            String::from_utf8_lossy(&done.stderr)
        );
    }

    #[test]
    fn each_worktree_runs_the_hooks_of_its_own_branch_after_claude_pinned_them() {
        let repo = Repository::new();
        repo.pin_like_claude();
        assert_succeeded(&repo.commit(&repo.worktree));
        assert_eq!(
            repo.take_log(),
            ["main pre-commit"],
            "the fixture no longer shows the defect"
        );

        let result = repo.setup();

        assert_set_up(&repo, &result);
        assert_says(&result, "removed core.hooksPath=", "from .git/config");
        assert_says(
            &result,
            "removed core.hooksPath=",
            "from .git/worktrees/worktree/config.worktree",
        );
        // Unset, Claude Code writes nothing, and the desktop app clears its pin when it finds
        // hooks in the shared folder. Both read this value when they make a worktree.
        assert_eq!(repo.hooks_path(&repo.main), None);
        assert_eq!(repo.hooks_path(&repo.worktree), None);

        assert_succeeded(&repo.commit(&repo.worktree));
        assert_succeeded(&repo.commit(&repo.main));
        assert_eq!(repo.take_log(), ["other pre-commit", "main pre-commit"]);
    }

    #[test]
    fn setup_run_in_a_linked_worktree_sets_up_the_whole_repository() {
        let repo = Repository::new();
        repo.pin_like_claude();

        let result = install(&repo.git, &repo.worktree);

        assert_set_up(&repo, &result);
        assert_says(&result, "removed core.hooksPath=", "from .git/config");
        assert_says(
            &result,
            "removed core.hooksPath=",
            "from .git/worktrees/worktree/config.worktree",
        );
        assert_eq!(repo.hooks_path(&repo.main), None);
        assert_succeeded(&repo.commit(&repo.main));
        assert_succeeded(&repo.commit(&repo.worktree));
        assert_eq!(repo.take_log(), ["main pre-commit", "other pre-commit"]);
    }

    #[test]
    fn pre_push_gets_the_refs_on_stdin_and_the_remote_as_arguments() {
        let repo = Repository::new();
        assert_set_up(&repo, &repo.setup());

        let pushed = repo.run(
            &repo.worktree,
            "git",
            &["push", "--quiet", "origin", "other"],
        );

        assert_succeeded(&pushed);
        assert_eq!(repo.take_log(), ["other pre-push origin refs/heads/other"]);
    }

    #[test]
    fn the_relative_path_of_the_old_setup_is_replaced() {
        let repo = Repository::new();
        repo.git_in(&repo.main, &["config", "core.hooksPath", ".githooks"]);

        let result = repo.setup();

        assert_set_up(&repo, &result);
        assert_says(
            &result,
            "removed core.hooksPath=.githooks from .git/config",
            "",
        );
        assert_eq!(repo.hooks_path(&repo.main), None);
    }

    #[test]
    fn a_second_run_changes_nothing() {
        let repo = Repository::new();
        repo.pin_like_claude();
        assert_set_up(&repo, &repo.setup());
        let written = |name: &str| fs::metadata(repo.hook(name)).unwrap().modified().unwrap();
        let before = written("pre-commit");

        let again = repo.setup();

        assert_eq!(again, Ok(Vec::new()));
        assert_eq!(lines(&[]), ["task setup: nothing to change"]);
        assert_eq!(written("pre-commit"), before);
    }

    #[test]
    fn a_branch_without_hooks_commits_with_no_gate() {
        let repo = Repository::new();
        repo.git_in(&repo.worktree, &["rm", "--quiet", "-r", ".githooks"]);
        repo.git_in(
            &repo.worktree,
            &["commit", "--quiet", "--no-verify", "-m", "no hooks"],
        );
        assert_set_up(&repo, &repo.setup());

        let committed = repo.commit(&repo.worktree);

        assert_succeeded(&committed);
        let said = String::from_utf8_lossy(&committed.stderr);
        assert!(
            said.contains("has no executable .githooks/pre-commit, so no gate runs"),
            "{said}"
        );
        assert_eq!(repo.take_log(), [""; 0]);
    }

    #[test]
    fn a_hook_this_setup_did_not_write_stops_it_before_any_change() {
        let repo = Repository::new();
        repo.git_in(&repo.main, &["config", "core.hooksPath", ".githooks"]);
        let foreign = repo.hook("pre-commit");
        fs::create_dir_all(foreign.parent().unwrap()).unwrap();
        fs::write(&foreign, "#!/bin/sh\nexit 0\n").unwrap();

        let refusal = repo.setup().unwrap_err();

        assert!(
            refusal.contains(".git/hooks/pre-commit is a hook this setup did not write"),
            "{refusal}"
        );
        assert_eq!(fs::read_to_string(&foreign).unwrap(), "#!/bin/sh\nexit 0\n");
        assert_eq!(repo.hooks_path(&repo.main).as_deref(), Some(".githooks"));
        assert!(!repo.hook("pre-push").exists());
    }

    #[test]
    fn a_hooks_path_this_setup_did_not_write_stops_it() {
        let repo = Repository::new();
        repo.git_in(&repo.main, &["config", "core.hooksPath", "/opt/hooks"]);

        let refusal = repo.setup().unwrap_err();

        assert!(
            refusal.contains("core.hooksPath in .git/config is /opt/hooks"),
            "{refusal}"
        );
        assert_eq!(repo.hooks_path(&repo.main).as_deref(), Some("/opt/hooks"));
        assert!(!repo.hook("pre-commit").exists());
    }

    #[test]
    fn a_global_hooks_path_stops_it() {
        let repo = Repository::new();
        repo.git_in(
            &repo.main,
            &["config", "--global", "core.hooksPath", "/opt/hooks"],
        );

        let refusal = repo.setup().unwrap_err();

        assert!(
            refusal.contains("core.hooksPath is set in your global Git config (/opt/hooks)"),
            "{refusal}"
        );
    }

    #[test]
    fn a_worktree_pin_this_setup_did_not_write_stays() {
        let repo = Repository::new();
        repo.git_in(&repo.main, &["config", "extensions.worktreeConfig", "true"]);
        repo.git_in(
            &repo.worktree,
            &["config", "--worktree", "core.hooksPath", "/dev/null"],
        );

        let result = repo.setup();

        assert_set_up(&repo, &result);
        assert_says(
            &result,
            "left core.hooksPath=/dev/null in .git/worktrees/worktree/config.worktree",
            "",
        );
        assert_eq!(
            repo.hooks_path(&repo.worktree).as_deref(),
            Some("/dev/null")
        );
    }

    /// The repository's own gates, run from a linked worktree with `task` replaced by a
    /// recorder. Windows has no `task` for the gates to call.
    #[cfg(unix)]
    mod gates {
        use super::*;

        const FAKE_TASK: &str = "#!/bin/sh\necho \"task $* GIT_DIR=${GIT_DIR-unset} \
                                 GIT_INDEX_FILE=${GIT_INDEX_FILE-unset}\" >> \"$HOOK_LOG\"\n";

        fn repository_with_the_real_gates() -> Repository {
            let checkout = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
            let mut repo = Repository::new();
            let bin = repo.base.join("bin");
            fs::create_dir_all(&bin).unwrap();
            fs::write(bin.join("task"), FAKE_TASK).unwrap();
            make_executable(&bin.join("task")).unwrap();
            for (name, value) in repo.git.environment.iter_mut().flatten() {
                if name == "PATH" {
                    let mut path = bin.clone().into_os_string();
                    path.push(":");
                    path.push(&*value);
                    *value = path;
                }
            }
            for name in ["pre-commit", "pre-push"] {
                let gate = fs::read(checkout.join(".githooks").join(name)).unwrap();
                fs::write(repo.worktree.join(".githooks").join(name), gate).unwrap();
            }
            // The gates hand over to the development tool, which builds from this repository's
            // sources and runs in the fixture's folder.
            let devtool = repo.worktree.join("scripts").join("devtool");
            fs::create_dir_all(devtool.parent().unwrap()).unwrap();
            let real = fs::canonicalize(checkout.join("scripts").join("devtool")).unwrap();
            fs::write(
                &devtool,
                format!("#!/bin/sh\nexec \"{}\" \"$@\"\n", real.display()),
            )
            .unwrap();
            make_executable(&devtool).unwrap();
            repo.git_in(&repo.worktree, &["add", "scripts/devtool"]);
            repo.git_in(
                &repo.worktree,
                &["commit", "--quiet", "--no-verify", "-am", "real gates"],
            );
            assert!(repo.setup().is_ok());
            repo
        }

        #[test]
        fn the_commit_gate_builds_without_the_worktrees_git_variables() {
            let repo = repository_with_the_real_gates();

            let committed = repo.commit(&repo.worktree);

            assert_succeeded(&committed);
            assert_eq!(
                repo.take_log(),
                ["task verify GIT_DIR=unset GIT_INDEX_FILE=unset"]
            );
        }

        #[test]
        fn the_push_gate_builds_without_the_worktrees_git_variables() {
            let repo = repository_with_the_real_gates();

            let pushed = repo.run(
                &repo.worktree,
                "git",
                &["push", "--quiet", "origin", "other"],
            );

            assert_succeeded(&pushed);
            assert_eq!(
                repo.take_log(),
                [
                    "task verify GIT_DIR=unset GIT_INDEX_FILE=unset",
                    "task probe-update GIT_DIR=unset GIT_INDEX_FILE=unset"
                ]
            );
        }
    }
}
