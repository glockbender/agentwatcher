//! Classify shell pushes and explain which remote references may change.
//! The Git commands in this module only read local references and configuration.

use super::commands::{
    basename, command_index, git_subcommand, moves_folder, names_git_folder, pushes,
    runs_git_exactly,
};
use super::shell::Parsed;
use crate::domain::main_branch;
use crate::levels::{self, BranchRules, BranchTypes, Level, Operation};
use crate::process::{self, Cancellation, Output};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

struct Repository<'a> {
    path: &'a Path,
    cancel: &'a Cancellation,
    deadline: Instant,
}

impl Repository<'_> {
    fn query(&self, args: &[&str]) -> Result<Output, String> {
        let mut command = Command::new(crate::git::executable()?);
        command.arg("-C").arg(self.path).args(args);
        process::run(&mut command, self.cancel, self.deadline, self.deadline).map_err(|_| {
            if Instant::now() >= self.deadline {
                super::TIMEOUT
            } else {
                "The repository could not be inspected."
            }
            .to_owned()
        })
    }

    fn branch(&self, context: &Context) -> Result<String, String> {
        if !context.switched.is_empty() {
            return Ok(context.switched.clone());
        }
        // The full name: Git shortens `main` to `heads/main` beside a tag `main`.
        let output = self.query(&["symbolic-ref", "--quiet", "HEAD"])?;
        let name = output.stdout.trim();
        match output.status.code() {
            Some(0) if !name.is_empty() => {
                Ok(name.strip_prefix("refs/heads/").unwrap_or(name).to_owned())
            }
            // Detached: no branch is checked out.
            Some(1) => Ok("HEAD".into()),
            _ => Err("The current branch could not be determined.".into()),
        }
    }

    fn push_config_risks(
        &self,
        remote: Option<&str>,
        refspecs: &[&str],
        implicit: bool,
    ) -> Result<Vec<String>, String> {
        let output = self.query(&[
            "config",
            "--null",
            "--get-regexp",
            r"^(push\.default|remote\..*\.(mirror|push))$",
        ])?;
        if !matches!(output.status.code(), Some(0 | 1)) {
            return Err("Git push defaults could not be read.".into());
        }

        let mut default = "simple".to_owned();
        let mut configured_refspec = false;
        let mut mirror = false;
        for record in output.stdout.split_terminator('\0') {
            let (key, value) = record.split_once('\n').unwrap_or((record, ""));
            if key == "push.default" {
                default = value.to_ascii_lowercase();
            } else if let Some((name, setting)) = key
                .strip_prefix("remote.")
                .and_then(|key| key.rsplit_once('.'))
                && remote.is_none_or(|remote| remote == name)
            {
                match setting {
                    "push" => configured_refspec = true,
                    "mirror" => {
                        mirror |= !matches!(
                            value.to_ascii_lowercase().as_str(),
                            "false" | "no" | "off" | "0"
                        );
                    }
                    _ => {}
                }
            }
        }

        let mut risks = Vec::new();
        if mirror {
            risks.push("the remote defaults to a mirror push".into());
        }
        let unmapped = refspecs.iter().any(|reference| !reference.contains(':'));
        let default = default.as_str();
        if (configured_refspec && (implicit || unmapped))
            || (implicit && !matches!(default, "simple" | "current" | "nothing"))
            || (unmapped && matches!(default, "upstream" | "tracking"))
        {
            risks.push(
                "the push destination depends on Git configuration; name the exact destination"
                    .into(),
            );
        }
        Ok(risks)
    }

    /// Whether Git takes the remote from a file in its folder, `remotes/<name>` or
    /// `branches/<name>`, whose push rules the hook does not read. Git reads them only for a
    /// remote the configuration gives no URL.
    fn legacy_remote(&self, remote: &str) -> Result<bool, String> {
        let url = self.query(&["config", "--get", &format!("remote.{remote}.url")])?;
        if url.status.success() && !url.stdout.trim().is_empty() {
            return Ok(false);
        }
        let output = self.query(&["rev-parse", "--path-format=absolute", "--git-common-dir"])?;
        let folder = PathBuf::from(output.stdout.trim());
        Ok(!output.status.success()
            || ["remotes", "branches"]
                .iter()
                .any(|kind| folder.join(kind).join(remote).exists()))
    }

    /// The remote a push without a remote operand goes to, in Git's own order.
    fn implicit_remote(&self, branch: &str) -> Result<String, String> {
        for key in [
            format!("branch.{branch}.pushRemote"),
            "remote.pushDefault".into(),
            format!("branch.{branch}.remote"),
        ] {
            let output = self.query(&["config", "--get", &key])?;
            let value = output.stdout.trim();
            if output.status.success() && !value.is_empty() {
                return Ok(value.into());
            }
        }
        Ok("origin".into())
    }

    /// Without `:<dst>` Git updates the source's own full ref. Resolve only an exact
    /// branch or tag name, or HEAD when it is unambiguous.
    fn local_ref(&self, name: &str, namespace: &str) -> Result<Option<String>, String> {
        // `rev-parse` reads `@` as HEAD, while `git push` first looks for a ref named `@`.
        if name == "@" || (name != "HEAD" && !plain(name)) {
            return Ok(None);
        }
        if name == "HEAD"
            && !self
                .query(&[
                    "for-each-ref",
                    "--format=%(refname)",
                    "refs/heads/HEAD",
                    "refs/tags/HEAD",
                    "refs/remotes/HEAD",
                ])?
                .stdout
                .trim()
                .is_empty()
        {
            return Ok(None);
        }
        let output = self.query(&["rev-parse", "--symbolic-full-name", name])?;
        let full = output.stdout.trim();
        let Some(reference) = full.strip_prefix(namespace) else {
            return Ok(None);
        };
        let exact = name == "HEAD" || name == full || name == reference;
        Ok((output.status.success() && exact && plain(reference)).then(|| reference.to_owned()))
    }

    fn can_push_without_window(&self) -> bool {
        // A submodule push goes to remotes this check never asks.
        let recursing = self.query(&[
            "config",
            "--get-regexp",
            r"^(push\.recursesubmodules|submodule\.recurse)$",
        ]);
        recursing.is_ok_and(|output| output.status.code() == Some(1))
    }

    fn push_destination(
        &self,
        remote: &str,
        destination: &str,
        check_remote_head: bool,
    ) -> Option<bool> {
        let path = self.path.to_str()?;
        if !plain(remote) {
            return None;
        }
        crate::git::Git::new(self.cancel.clone(), self.deadline)
            .and_then(|git| git.push_destination(path, remote, destination, check_remote_head))
            .ok()
            .flatten()
    }

    fn tag_destination(
        &self,
        remote: Option<&str>,
        name: &str,
        tag_operand: bool,
        local: bool,
    ) -> Result<bool, String> {
        let Some(remote) = remote else {
            return Ok(false);
        };
        let tag = if tag_operand {
            plain(name).then(|| name.to_owned())
        } else if local {
            self.local_ref(name, "refs/tags/")?
        } else {
            name.strip_prefix("refs/tags/")
                .filter(|name| plain(name))
                .map(str::to_owned)
        };
        Ok(tag.is_some_and(|tag| {
            self.can_push_without_window()
                && self
                    .push_destination(remote, &format!("refs/tags/{tag}"), false)
                    .is_some()
        }))
    }

    fn known_branch(&self, name: &str) -> Result<bool, String> {
        for reference in [
            format!("refs/heads/{name}"),
            format!("refs/remotes/*/{name}"),
        ] {
            if !self
                .query(&["for-each-ref", "--format=%(refname)", &reference])?
                .stdout
                .trim()
                .is_empty()
            {
                return Ok(true);
            }
        }
        Ok(false)
    }
}

/// Whether a destination, short or full, may name a protected main branch.
fn protected(name: &str) -> bool {
    match name.rsplit_once('/') {
        Some((namespace, branch)) => {
            basename(namespace).eq_ignore_ascii_case("heads") && main_branch(branch)
        }
        None => main_branch(name),
    }
}

/// Whether the command is plain text the shell runs as written. The parser does not look into
/// every expansion (a heredoc body, `${x:-$(…)}`), so a push may skip its window only when the
/// input has no expansion, quote, redirection or second line at all.
pub(super) fn literal(command: &str) -> bool {
    command
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || " -_./:+=,@".contains(c))
}

/// A name with nothing the shell or Git would expand or read as another ref.
fn plain(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('-')
        && !name.contains("..")
        && !name
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || "$`*?[\\~^:@{}".contains(c))
}

/// A destination Git can only read as a branch: a short `<dst>` is matched against the
/// remote's refs, where `v1`, `tags/v1` or `heads/main` name something else.
fn explicit_branch(name: &str) -> Option<String> {
    name.strip_prefix("refs/heads/")
        .filter(|branch| plain(branch))
        .map(str::to_owned)
}

/// What the rule for one branch says.
enum Outcome {
    Allowed,
    Forbidden {
        branch: String,
        kind: Option<String>,
    },
    /// Everything else goes to the confirmation, as before types existed.
    Checked,
}

/// Decides one destination. Only an exact branch can use Allow or Block directly.
fn outcome(
    rules: BranchRules<'_>,
    allow: bool,
    candidate: Option<&str>,
    resolve: impl FnOnce() -> Result<Option<(String, String)>, String>,
    repo: &Repository,
    operation: Operation,
) -> Result<Outcome, String> {
    let interesting = |name: &str| {
        [false, true].into_iter().any(|protected| {
            matches!(
                rules.selected(name, protected).0,
                Level::None | Level::Forbid
            )
        })
    };
    if !rules.has_none_or_forbid() || candidate.is_some_and(|name| !interesting(name)) {
        return Ok(Outcome::Checked);
    }
    let Some((branch, remote)) = resolve()? else {
        return Ok(Outcome::Checked);
    };
    let exact_main = main_branch(&branch);
    let depends_on_remote =
        operation != Operation::Push && !exact_main && rules.depends_on_protection(&branch);
    let destination = format!("refs/heads/{branch}");
    let protected = if depends_on_remote {
        let Some(protected) = repo.push_destination(&remote, &destination, true) else {
            return Ok(Outcome::Checked);
        };
        protected
    } else {
        exact_main
    };
    let (level, rule) = rules.selected(&branch, protected);
    Ok(match level {
        Level::Forbid => Outcome::Forbidden {
            branch,
            kind: rule.map(|rule| rule.name.clone()),
        },
        Level::None
            if allow
                && repo.can_push_without_window()
                && (depends_on_remote
                    || repo
                        .push_destination(&remote, &destination, false)
                        .is_some()) =>
        {
            Outcome::Allowed
        }
        _ => Outcome::Checked,
    })
}

const UNSURE: &str = "a checkout the hook cannot follow may have switched the current branch";

#[derive(Default)]
struct Context {
    switched: String,
    /// A `checkout` or `switch` ran that the hook cannot follow: its Git, or a command that
    /// started it, is named only the way the system finds it (`GIT`, `BASH -c`). The branch
    /// it left is unknown, so no push that goes from the current branch is trusted.
    unsure: bool,
    /// Every branch an earlier `checkout` or `switch` named. Any of them, or the branch checked
    /// out before the command, may be the current one when the push runs: with `;` a failed
    /// switch leaves the old branch.
    targets: Vec<String>,
    /// An earlier command may have left a branch the hook cannot name: `checkout -`, a rename,
    /// a rebase, or a Git command it does not know.
    lost: bool,
    /// An earlier Git command may have changed where a push goes: configuration, remotes, or a
    /// command the hook does not know.
    rerouted: bool,
    deleted_tags: HashSet<String>,
    deleted_branches: HashSet<String>,
}

impl Context {
    /// Records the branch a `checkout` or `switch` leaves. An option it does not know, or a
    /// name the shell works out, leaves the branch unknown.
    fn checkout(&mut self, args: &[String]) {
        let args = match args.iter().position(|w| w == "--") {
            // Paths after `--` restore files, and the branch stays.
            Some(end) if end + 1 < args.len() => return,
            Some(end) => &args[..end],
            None => args,
        };
        let mut tracking = false;
        let mut target = None;
        let mut names = 0;
        let mut i = 0;
        while let Some(word) = args.get(i) {
            match word.as_str() {
                "-b" | "-B" | "-c" | "-C" | "--orphan" => {
                    // Without a value, a program in front may add one.
                    let Some(name) = args.get(i + 1) else {
                        self.lost = true;
                        return;
                    };
                    target = Some(name.clone());
                    break;
                }
                "-t" | "--track" => tracking = true,
                "-f"
                | "--force"
                | "-q"
                | "--quiet"
                | "--no-track"
                | "--detach"
                | "-d"
                | "--discard-changes"
                | "-m"
                | "--merge"
                | "--guess"
                | "--no-guess"
                | "--ignore-other-worktrees"
                | "--progress"
                | "--no-progress"
                | "--overwrite-ignore"
                | "--no-overwrite-ignore" => {}
                // `-Bmain`, `--track=direct` and `-qt` among them.
                option if option.starts_with('-') => {
                    self.lost = true;
                    return;
                }
                name => {
                    names += 1;
                    target = Some(if tracking {
                        // Git drops `refs/` and `remotes/`, then the remote's name.
                        let name = name.strip_prefix("refs/").unwrap_or(name);
                        let name = name.strip_prefix("remotes/").unwrap_or(name);
                        name.split_once('/')
                            .map_or(name, |(_, tail)| tail)
                            .to_owned()
                    } else {
                        name.to_owned()
                    });
                }
            }
            i += 1;
        }
        // `checkout <tree> <path>` restores the file, and the branch stays.
        if names > 1 {
            return;
        }
        let Some(target) = target else {
            return;
        };
        // `-` and `@{-1}` name the previous branch; `$`, braces and quotes the shell's result.
        if !plain(&target) {
            self.lost = true;
            return;
        }
        self.switched.clone_from(&target);
        self.targets.push(target);
    }

    /// What a `checkout`, `switch`, or a deletion of branches or tags leaves for a later push in
    /// the same command. `exact` says the hook knows which Git runs it; a switch it cannot
    /// follow leaves the current branch unknown.
    fn follow(&mut self, subcommand: &str, args: &[String], exact: bool) {
        match subcommand {
            "checkout" | "switch" if exact => self.checkout(args),
            "checkout" | "switch" => self.unsure = true,
            "branch"
                if exact
                    && args
                        .iter()
                        .any(|w| matches!(w.as_str(), "-d" | "-D" | "--delete")) =>
            {
                self.deleted_branches
                    .extend(args.iter().filter(|w| !w.starts_with('-')).cloned());
            }
            "tag" if exact && args.iter().any(|w| matches!(w.as_str(), "-d" | "--delete")) => {
                self.deleted_tags
                    .extend(args.iter().filter(|w| !w.starts_with('-')).cloned());
            }
            _ => {}
        }
    }

    /// What an earlier Git command may change for a later push: the branch it goes from, or
    /// where Git sends it. A command that only reads, records or fetches changes neither.
    fn note(&mut self, subcommand: &str, args: &[String], opaque: bool) {
        // `-c` or `GIT_CONFIG*` can set a hook or an alias that does anything, and words a
        // program in front adds can make the command anything.
        if opaque {
            self.lost = true;
            self.rerouted = true;
            return;
        }
        let first = args
            .iter()
            .find(|w| !w.starts_with('-'))
            .map(String::as_str);
        match subcommand {
            "add" | "commit" | "fetch" | "pull" | "merge" | "status" | "log" | "diff" | "show"
            | "rev-parse" | "ls-files" | "ls-remote" | "describe" | "tag" | "restore" | "grep"
            | "blame" | "shortlog" | "cherry-pick" | "revert" | "reset" | "clean" | "mv" | "rm"
            | "notes" | "show-ref" | "for-each-ref" | "cat-file" | "rev-list" | "merge-base"
            | "reflog" | "push" | "am" | "apply" | "worktree" | "checkout" | "switch" => {}
            "stash" if first != Some("branch") => {}
            // `run` leaves HEAD detached, so a later push fails; the rest only read. `reset`
            // and the steps go back to a branch recorded earlier.
            "bisect" if matches!(first, Some("run" | "log" | "visualize" | "view" | "terms")) => {}
            "branch"
                if !args
                    .iter()
                    .any(|w| matches!(w.as_str(), "-m" | "-M" | "--move")) => {}
            "remote" if matches!(first, None | Some("show" | "get-url" | "update" | "prune")) => {}
            "config" if !args.iter().any(|w| routes(w)) || reads_configuration(args) => {}
            // With one argument it rebases the current branch, which stays checked out.
            "rebase" if args.iter().filter(|w| !w.starts_with('-')).count() <= 1 => {}
            // With one name it only reads where HEAD points.
            "symbolic-ref" if args.iter().filter(|w| !w.starts_with('-')).count() <= 1 => {}
            "rebase" | "branch" | "bisect" | "stash" => self.lost = true,
            _ => {
                self.lost = true;
                self.rerouted = true;
            }
        }
    }
}

/// Whether a program in front of `git` runs it in another folder: `env -C <dir>`,
/// `env -C<dir>`, `sudo -D <dir>` or `--chdir`.
fn relocated(prefix: &[String]) -> bool {
    prefix
        .iter()
        .any(|word| word.starts_with("-C") || word.starts_with("-D") || word.starts_with("--chdir"))
}

/// Whether the shell still rewrites a word: a variable, a substitution, braces, a pattern or an
/// escape, or a space left in it.
fn shell_works_out(word: &str) -> bool {
    word.contains(['$', '`', '{', '}', '\\', '*', '?', '[']) || word.contains(char::is_whitespace)
}

/// Whether no words added to this Git subcommand can switch the branch or change where a push
/// goes: they name files, commits or a fetch.
fn fixed_route(subcommand: &str) -> bool {
    matches!(
        subcommand,
        "push"
            | "add"
            | "rm"
            | "mv"
            | "commit"
            | "status"
            | "log"
            | "diff"
            | "show"
            | "fetch"
            | "grep"
            | "blame"
            | "ls-files"
            | "cat-file"
    )
}

/// Whether a Git command carries configuration of its own: `-c`, `--config-env` or a `GIT_`
/// variable in front of it. It can set a hook or an alias that does anything.
fn configured(options: &[String], prefix: &[String]) -> bool {
    options
        .iter()
        .any(|w| w.starts_with("-c") || w.starts_with("--config-env"))
        || prefix.iter().any(|w| {
            (w.starts_with("GIT_") && !only_shapes_output(w)) || names_global_configuration(w)
        })
}

/// Whether a `GIT_` variable only answers a prompt, names an author or takes a lock, and
/// starts no program and writes no file.
fn only_shapes_output(word: &str) -> bool {
    let name = word.split_once('=').map_or(word, |(name, _)| name);
    matches!(
        name,
        "GIT_TERMINAL_PROMPT" | "GIT_OPTIONAL_LOCKS" | "GIT_MERGE_AUTOEDIT" | "GIT_PROGRESS_DELAY"
    ) || name.starts_with("GIT_AUTHOR_")
        || name.starts_with("GIT_COMMITTER_")
}

/// Whether the push carries configuration of its own that can change where it goes.
fn overrides(options: &[String], prefix: &[String]) -> bool {
    options.iter().any(|word| {
        word.starts_with("-c") || word == "--config-env" || word.starts_with("--config-env=")
    }) || prefix.iter().any(|word| {
        word.starts_with("GIT_CONFIG")
            || word.starts_with("GIT_NAMESPACE=")
            || names_global_configuration(word)
    })
}

/// Whether an assignment in front of `git` moves the global configuration it reads.
fn names_global_configuration(word: &str) -> bool {
    word.starts_with("HOME=") || word.starts_with("XDG_CONFIG_HOME=")
}

/// Whether `git config` only reads: its first argument after the scope is a reading one.
fn reads_configuration(args: &[String]) -> bool {
    args.iter()
        .find(|w| {
            !matches!(
                w.as_str(),
                "--global" | "--local" | "--system" | "--worktree"
            )
        })
        .is_some_and(|w| {
            matches!(
                w.as_str(),
                "--get" | "--get-all" | "--get-regexp" | "--list" | "-l" | "get" | "list"
            )
        })
}

/// Whether a word of `git config` may name a setting that changes where a push goes.
fn routes(word: &str) -> bool {
    let word = word.to_ascii_lowercase();
    [
        "remote.",
        "push.",
        "url.",
        "branch.",
        "core.",
        "include",
        "submodule.",
        "alias.",
    ]
    .iter()
    .any(|prefix| word.starts_with(prefix))
        || word.contains(['$', '`', '\\', '{', '}'])
        || matches!(word.as_str(), "-e" | "--edit")
}

/// A destination the shell fills in with the current branch's name, written the usual way:
/// `$(git branch --show-current)` and its equivalents.
fn current_branch_idiom(name: &str) -> bool {
    let name = name.strip_prefix("refs/heads/").unwrap_or(name);
    let inner = name
        .strip_prefix("$(")
        .and_then(|rest| rest.strip_suffix(')'))
        .or_else(|| {
            name.strip_prefix('`')
                .and_then(|rest| rest.strip_suffix('`'))
        });
    inner.is_some_and(|command| {
        matches!(
            command.split_whitespace().collect::<Vec<_>>().as_slice(),
            ["git", "branch", "--show-current"]
                | ["git", "rev-parse", "--abbrev-ref", "HEAD"]
                | ["git", "symbolic-ref", "--short", "HEAD"]
                | ["git", "symbolic-ref", "--short", "-q", "HEAD"]
                | ["git", "symbolic-ref", "-q", "--short", "HEAD"]
        )
    })
}

/// A remote given as a URL or a path: Git takes no push refspecs from the configuration for it.
fn names_location(remote: &str) -> bool {
    remote.contains("://")
        || remote.starts_with(['/', '.', '~'])
        || remote
            .split_once(':')
            .is_some_and(|(host, _)| !host.is_empty() && !host.contains('/'))
}

// Each flag mirrors an independent Git push option; several can apply to one command.
#[allow(clippy::struct_excessive_bools)]
#[derive(Default)]
struct Push<'a> {
    dry: bool,
    force: bool,
    leases: Vec<&'a str>,
    all: bool,
    delete: bool,
    tags_only: bool,
    prune: bool,
    remote_option: Option<&'a str>,
    operands: Vec<&'a str>,
    /// Set by any option outside the few a branch type may let through without a window.
    unusual: bool,
    /// `--recurse-submodules` other than `check` or `no`: submodules push their own branches.
    recurse: bool,
    /// Found inside a command that fills in its arguments or runs it elsewhere.
    filled: bool,
    /// A command the policy does not read ran before it.
    after_unread: bool,
    /// A program in front of `git` runs it in another folder (`env -C`, `sudo -D`).
    relocated: bool,
    /// An option the shell works out, which it may split into a remote and a refspec:
    /// `-${X:-q origin HEAD:main}`.
    shell_option: bool,
}

/// Whether an argument of `git push` can do more than force or delete the named refs. Only a
/// push made of plain options and ref names may skip the window; `--mirror`, `--tags`,
/// `--all`, `--prune`, `--receive-pack`, submodule pushes and anything unknown may not.
fn unusual(arg: &str) -> bool {
    if !arg.starts_with('-') || arg == "--" {
        return false;
    }
    if let Some(letters) = arg.strip_prefix('-').filter(|rest| !rest.starts_with('-')) {
        return !letters.bytes().all(|letter| b"fduqv".contains(&letter));
    }
    let name = arg.split_once('=').map_or(arg, |(option, _)| option);
    !matches!(
        name,
        "--force"
            | "--force-with-lease"
            | "--force-if-includes"
            | "--delete"
            | "--set-upstream"
            | "--quiet"
            | "--verbose"
            | "--no-verify"
            | "--progress"
            | "--no-progress"
            | "--porcelain"
    )
}

fn abbreviated(arg: &str, names: &[&str]) -> bool {
    let name = arg.split_once('=').map_or(arg, |(option, _)| option);
    name.starts_with("--") && name.len() > 2 && names.iter().any(|full| full.starts_with(name))
}

impl<'a> Push<'a> {
    fn parse(arguments: &'a [String]) -> Self {
        let mut push = Self {
            shell_option: arguments
                .iter()
                .any(|word| word.starts_with('-') && shell_works_out(word)),
            unusual: arguments.iter().any(|arg| unusual(arg)),
            ..Self::default()
        };
        let mut all_leases = false;
        let mut mirror = false;
        let mut args = arguments.iter();
        while let Some(arg) = args.next() {
            let arg = arg.as_str();
            if arg == "--" {
                push.operands.extend(args.map(String::as_str));
                break;
            }
            if arg == "-n" || (arg.starts_with("--dr") && "--dry-run".starts_with(arg)) {
                push.dry = true;
            } else if arg.starts_with("--no-dr") && "--no-dry-run".starts_with(arg) {
                push.dry = false;
            } else if abbreviated(arg, &["--force"]) {
                push.force = true;
            } else if arg == "--no-force" {
                push.force = false;
            } else if abbreviated(arg, &["--force-with-lease"]) {
                // --force-if-includes only modifies how Git checks leases.
                if let Some((_, value)) = arg.split_once('=') {
                    push.leases.push(value.split(':').next().unwrap_or(value));
                } else {
                    all_leases = true;
                }
            } else if abbreviated(arg, &["--no-force-with-lease"]) {
                push.leases.clear();
                all_leases = false;
            } else if abbreviated(arg, &["--mirror"]) {
                mirror = true;
            } else if abbreviated(arg, &["--no-mirror"]) {
                mirror = false;
            } else if abbreviated(arg, &["--all", "--branches"]) {
                push.all = true;
            } else if matches!(arg, "--prune" | "--prun" | "--pru") {
                push.prune = true;
            } else if matches!(arg, "--no-prune" | "--no-prun" | "--no-pru") {
                push.prune = false;
            } else if abbreviated(arg, &["--delete"]) {
                push.delete = true;
            } else if abbreviated(arg, &["--tags"]) {
                push.tags_only = true;
            } else if abbreviated(arg, &["--no-tags"]) {
                push.tags_only = false;
            } else if abbreviated(arg, &["--recurse-submodules"]) {
                push.recurse = !matches!(
                    arg.split_once('=').map(|(_, value)| value),
                    Some("check" | "no")
                );
            } else if abbreviated(arg, &["--no-recurse-submodules"]) {
                push.recurse = false;
            } else if abbreviated(arg, &["--repo"]) {
                push.remote_option = match arg.split_once('=') {
                    Some((_, value)) => Some(value),
                    None => args.next().map(String::as_str),
                };
            } else if arg == "-o"
                || abbreviated(arg, &["--receive-pack", "--exec", "--push-option"])
            {
                if !arg.contains('=') {
                    args.next();
                }
            } else if let Some(letters) = arg.strip_prefix('-').filter(|s| !s.is_empty()) {
                if !letters.starts_with('-') {
                    let mut letters = letters.bytes();
                    while let Some(letter) = letters.next() {
                        match letter {
                            b'o' => {
                                if letters.len() == 0 {
                                    args.next();
                                }
                                break;
                            }
                            b'n' => push.dry = true,
                            b'f' => push.force = true,
                            b'd' => push.delete = true,
                            _ => {}
                        }
                    }
                }
            } else {
                push.operands.push(arg);
            }
        }
        push.force |= all_leases || mirror;
        push
    }

    fn lease_matches(&self, reference: &str) -> bool {
        self.leases.iter().any(|name| {
            ["", "refs/", "refs/heads/", "refs/tags/", "refs/remotes/"]
                .iter()
                .any(|prefix| reference.strip_prefix(prefix) == Some(name))
        })
    }

    fn risks(
        &self,
        repo: &Repository,
        context: &Context,
        overrides: bool,
        types: &BranchTypes,
        sole: bool,
    ) -> Result<Verdict, String> {
        let mut verdict = Verdict::default();
        // Words added after the push, or another folder, can undo `-n` or name any branch.
        verdict.risks.extend(self.launch_risks());
        if self.dry {
            return Ok(verdict);
        }
        if self.prune {
            verdict
                .risks
                .push("push --prune may delete remote branches or tags".into());
        }
        if self.all {
            verdict.risks.push("push --all includes main/master".into());
        }
        let remote = self.operands.first().copied().or(self.remote_option);
        let refspecs = self.operands.get(1..).unwrap_or_default();
        let common = self.common_directory(repo, types, refspecs)?;
        let destinations = Destinations {
            repo,
            context,
            // What the hook reads (HEAD, refs, configuration, the folder) must be what the push
            // will see, so only a lone `git push` of plain options may skip the window.
            allow: sole && !self.unusual && context.switched.is_empty() && !context.unsure,
            remote,
            push_rules: types.rules(Operation::Push, common.as_deref()),
            force_rules: types.rules(Operation::ForcePush, common.as_deref()),
            delete_rules: types.rules(Operation::Delete, common.as_deref()),
        };
        let implicit = refspecs.is_empty() && !self.tags_only && !self.all;
        if overrides {
            verdict
                .risks
                .push("command-local Git configuration may override push routing".into());
        }
        verdict
            .risks
            .extend(repo.push_config_risks(remote, refspecs, implicit)?);
        // A force push goes without a window only when every destination it rewrites is a
        // branch whose type says `none`; anything unproven keeps the check.
        let mut forced = self.refspec_outcomes(&destinations, refspecs, &mut verdict)?;
        if implicit && let Some(decided) = self.implicit_outcome(&destinations, &mut verdict)? {
            forced.push(decided);
        }
        // It pushes every tag, and the changed rules hold for each one.
        if self.tags_only && destinations.push_rules.customized() {
            verdict.push(Outcome::Checked);
        }
        if self.force || (self.tags_only && !self.leases.is_empty()) || !forced.is_empty() {
            verdict.force(forced, usize::from(self.prune));
        }
        Ok(verdict)
    }

    /// The repository's common folder, read only when the branch rules ask for it: a type
    /// limited to one repository needs to know which one this is.
    fn common_directory(
        &self,
        repo: &Repository,
        types: &BranchTypes,
        refspecs: &[&str],
    ) -> Result<Option<String>, String> {
        let uses_branch_rules = types.has_push_rules()
            || self.force
            || !self.leases.is_empty()
            || self.delete
            || refspecs
                .iter()
                .any(|reference| reference.len() > 1 && reference.starts_with([':', '+']));
        if !(uses_branch_rules && types.has_repository_rules()) {
            return Ok(None);
        }
        let output = repo.query(levels::COMMON_DIRECTORY_ARGS)?;
        if !output.status.success() {
            return Err("Git could not identify the repository for the branch rules.".into());
        }
        let directory = output.stdout.strip_suffix('\n').unwrap_or(&output.stdout);
        Ok(Some(levels::canonical_directory(repo.path, directory)?))
    }

    /// What each refspec named on the command line rewrites, in order. A `tag` word makes the
    /// next refspec a tag's.
    fn refspec_outcomes(
        &self,
        to: &Destinations,
        refspecs: &[&str],
        verdict: &mut Verdict,
    ) -> Result<Vec<Outcome>, String> {
        let mut forced = Vec::new();
        let mut tag = false;
        for &reference in refspecs {
            let forced_ref = reference.strip_prefix('+');
            let force = self.force || forced_ref.is_some();
            let reference = forced_ref.unwrap_or(reference);
            if reference == "tag" {
                tag = true;
                continue;
            }
            let delete = if self.delete {
                Some(reference)
            } else {
                reference.strip_prefix(':')
            };
            if let Some(name) = delete.filter(|name| !name.is_empty()) {
                let decided = if tag {
                    Outcome::Checked
                } else {
                    deleted(to.repo, to.delete_rules, to.allow, to.remote, name)?
                };
                verdict.delete(decided, || deletion(to.repo, to.context, name, tag))?;
            } else if reference == ":" || reference.contains('*') {
                verdict
                    .risks
                    .push("pushes matching branches, main/master included".into());
                if force {
                    forced.push(Outcome::Checked);
                }
            } else if let Some(decided) =
                self.destination_outcome(to, reference, force, tag, verdict)?
            {
                forced.push(decided);
            }
            tag = false;
        }
        Ok(forced)
    }

    /// One refspec that pushes to a destination: the forced rewrite it makes, if it is one;
    /// a plain push is decided into `verdict`.
    fn destination_outcome(
        &self,
        to: &Destinations,
        reference: &str,
        mut force: bool,
        tag: bool,
        verdict: &mut Verdict,
    ) -> Result<Option<Outcome>, String> {
        let destination = reference
            .split_once(':')
            .map_or(
                reference,
                |(source, dest)| {
                    if dest.is_empty() { source } else { dest }
                },
            );
        let local = !reference.contains(':');
        if !force && !self.leases.is_empty() {
            let Some(full) = to.lease_destination(destination, tag, local)? else {
                return Ok(Some(Outcome::Checked));
            };
            force = self.lease_matches(&full);
        }
        let rewrite = |rules: BranchRules<'_>, operation: Operation| {
            rewritten(
                to.repo,
                rules,
                to.allow,
                to.remote,
                local,
                destination,
                operation,
            )
        };
        if force && !self.delete {
            return Ok(Some(if tag {
                Outcome::Checked
            } else {
                rewrite(to.force_rules, Operation::ForcePush)?
            }));
        }
        if to.push_rules.customized() {
            if !(to.allow
                && to
                    .repo
                    .tag_destination(to.remote, destination, tag, local)?)
            {
                let decided = if tag {
                    Outcome::Checked
                } else {
                    rewrite(to.push_rules, Operation::Push)?
                };
                verdict.push(decided);
            }
        } else if protected(destination) {
            verdict.risks.push("push targets main/master".into());
        } else {
            self.plain_destination_risks(to, destination, verdict)?;
        }
        Ok(None)
    }

    /// A destination no branch rule decides: what it may reach that the command does not show.
    fn plain_destination_risks(
        &self,
        to: &Destinations,
        destination: &str,
        verdict: &mut Verdict,
    ) -> Result<(), String> {
        if names_current_branch(destination)
            || destination.contains("$(")
            || destination.contains('`')
        {
            if to.context.unsure {
                verdict.risks.push(UNSURE.into());
            }
            let branch = to.repo.branch(to.context)?;
            if main_branch(&branch) {
                verdict
                    .risks
                    .push(format!("pushes the current branch '{branch}' (protected)"));
            }
        }
        if let Some(reason) = self.unshown(to.repo, to.context, to.remote, Some(destination))? {
            verdict.risks.push(reason);
        }
        Ok(())
    }

    /// A push with no refspec, which goes from the current branch: the forced rewrite it
    /// makes, if it is one.
    fn implicit_outcome(
        &self,
        to: &Destinations,
        verdict: &mut Verdict,
    ) -> Result<Option<Outcome>, String> {
        if !self.leases.is_empty() && !to.allow {
            return Ok(Some(Outcome::Checked));
        }
        if to.context.unsure {
            verdict.risks.push(UNSURE.into());
        }
        let branch = to.repo.branch(to.context)?;
        let force = self.force || self.lease_matches(&format!("refs/heads/{branch}"));
        let rules = if force { to.force_rules } else { to.push_rules };
        if !force
            && !rules.customized()
            && let Some(reason) = self.unshown(to.repo, to.context, to.remote, None)?
        {
            verdict.risks.push(reason);
        }
        self.current_branch(to.repo, &branch, force, rules, to.allow, verdict)
    }
}

/// What every destination of one push is checked against: where it runs, what the command
/// before it left, whether a lone plain push may skip the window, and the rules of each kind
/// of rewrite.
struct Destinations<'a> {
    repo: &'a Repository<'a>,
    context: &'a Context,
    allow: bool,
    remote: Option<&'a str>,
    push_rules: BranchRules<'a>,
    force_rules: BranchRules<'a>,
    delete_rules: BranchRules<'a>,
}

impl Destinations<'_> {
    /// The full name a lease is compared with, or `None` when the hook cannot be sure of it.
    fn lease_destination(
        &self,
        destination: &str,
        tag: bool,
        local: bool,
    ) -> Result<Option<String>, String> {
        if !self.allow {
            return Ok(None);
        }
        if tag && plain(destination) {
            return Ok(Some(format!("refs/tags/{destination}")));
        }
        if destination.starts_with("refs/") && plain(destination) && !local {
            return Ok(Some(destination.to_owned()));
        }
        if !local {
            return Ok(None);
        }
        if let Some(branch) = self.repo.local_ref(destination, "refs/heads/")? {
            return Ok(Some(format!("refs/heads/{branch}")));
        }
        Ok(self
            .repo
            .local_ref(destination, "refs/tags/")?
            .map(|tag| format!("refs/tags/{tag}")))
    }
}

impl Push<'_> {
    /// What the program that starts the push may change: the words Git gets, or its folder.
    fn launch_risks(&self) -> Vec<String> {
        let mut risks = Vec::new();
        if self.filled {
            risks.push(
                "the push runs inside a command that adds its arguments or runs it elsewhere"
                    .into(),
            );
        }
        if self.relocated {
            risks.push("a program in front of git runs the push in another folder".into());
        }
        // The shell can split such a word into a remote and a refspec, or into `--no-dry-run`.
        let rewritten = |word: &&str| shell_works_out(word);
        if self.shell_option {
            risks.push("an option the shell works out may add a remote or a branch".into());
        }
        if let Some(remote) = self.operands.first().copied().filter(rewritten) {
            risks.push(format!(
                "the remote '{remote}' is known only when the command runs"
            ));
        } else if (self.dry || self.tags_only) && self.operands.iter().any(rewritten) {
            risks.push("a word the shell works out may undo -n or --tags".into());
        }
        risks
    }

    /// Why the command does not show where an ordinary push goes, if it does not; `destination`
    /// is `None` for a push without refspecs. With the original settings such a push goes to the
    /// executor, which knows the exact destination (ADR-0045).
    fn unshown(
        &self,
        repo: &Repository,
        context: &Context,
        remote: Option<&str>,
        destination: Option<&str>,
    ) -> Result<Option<String>, String> {
        if context.rerouted {
            return Ok(Some(
                "an earlier Git command may change where the push goes".into(),
            ));
        }
        if self.recurse || !repo.can_push_without_window() {
            return Ok(Some(
                "the push may also push submodules, whose branches the hook does not see".into(),
            ));
        }
        let branches = match destination {
            // Git may read `@` as a branch named `@` before it reads it as HEAD.
            Some("@") => return Ok(Some("Git may read '@' as a branch named '@'".into())),
            Some(name) if !names_current_branch(name) && !current_branch_idiom(name) => {
                if !plain(name) {
                    return Ok(Some(format!(
                        "the destination '{name}' is known only when the command runs"
                    )));
                }
                Vec::new()
            }
            _ => {
                if self.after_unread || context.lost || context.unsure {
                    return Ok(Some(
                        "an earlier part of the command may switch the branch the push goes from \
                         or run it in another checkout"
                            .into(),
                    ));
                }
                // A switch may fail and leave the branch before it, and the hook does not tell
                // whether the push then still runs (ADR-0045).
                let mut branches = vec![repo.branch(&Context::default())?];
                branches.extend(context.targets.iter().cloned());
                // The branch the switches leave is reported on its own.
                let current = repo.branch(context)?;
                if let Some(branch) = branches.iter().find(|b| *b != &current && main_branch(b)) {
                    return Ok(Some(format!(
                        "the push goes from '{branch}' if a branch switch before it fails"
                    )));
                }
                branches
            }
        };
        let remotes = match remote {
            Some(remote) => vec![remote.to_owned()],
            None => branches
                .iter()
                .map(|branch| repo.implicit_remote(branch))
                .collect::<Result<Vec<_>, _>>()?,
        };
        for remote in remotes {
            // Braces, quotes and variables can turn one word into a remote and a refspec.
            if remote.contains(['$', '`', '{', '}', '\\', '*', '?', '['])
                || remote.contains(char::is_whitespace)
            {
                return Ok(Some(format!(
                    "the remote '{remote}' is known only when the command runs"
                )));
            }
            if names_location(&remote) {
                continue;
            }
            if !plain(&remote) {
                return Ok(Some(format!(
                    "the remote '{remote}' is known only when the command runs"
                )));
            }
            if repo.legacy_remote(&remote)? {
                return Ok(Some(format!(
                    "the remote '{remote}' comes from a file in the Git folder, whose push rules \
                     the hook does not read"
                )));
            }
        }
        Ok(None)
    }

    /// A push without refspecs, which goes to the current branch.
    fn current_branch(
        &self,
        repo: &Repository,
        branch: &str,
        force: bool,
        rules: BranchRules<'_>,
        allow: bool,
        verdict: &mut Verdict,
    ) -> Result<Option<Outcome>, String> {
        if !force && !rules.customized() {
            if main_branch(branch) {
                verdict
                    .risks
                    .push(format!("current branch is '{branch}' (protected)"));
            }
            return Ok(None);
        }
        if self.delete {
            return Ok(None);
        }
        let operation = if force {
            Operation::ForcePush
        } else {
            Operation::Push
        };
        let remote = self.operands.first().copied().or(self.remote_option);
        let decided = outcome(
            rules,
            allow,
            Some(branch),
            || {
                let Some(branch) = repo.local_ref("HEAD", "refs/heads/")? else {
                    return Ok(None);
                };
                let remote = match remote {
                    Some(remote) => remote.to_owned(),
                    None => repo.implicit_remote(&branch)?,
                };
                Ok(Some((branch, remote)))
            },
            repo,
            operation,
        )?;
        if force {
            return Ok(Some(decided));
        }
        verdict.push(decided);
        Ok(None)
    }
}

/// How a deletion of `name` is decided.
fn deleted(
    repo: &Repository,
    rules: BranchRules<'_>,
    allow: bool,
    remote: Option<&str>,
    name: &str,
) -> Result<Outcome, String> {
    outcome(
        rules,
        allow,
        Some(name.strip_prefix("refs/heads/").unwrap_or(name)),
        || {
            Ok(remote
                .zip(explicit_branch(name))
                .map(|(remote, branch)| (branch, remote.to_owned())))
        },
        repo,
        Operation::Delete,
    )
}

/// Whether a push destination is the current branch: `@`, or `HEAD` in any case. Git looks
/// `head` up as a file in the repository folder, which macOS finds whatever its case:
/// `git push origin head` in Git 2.54.0 pushes the current branch (measured on macOS 27.2).
fn names_current_branch(destination: &str) -> bool {
    destination == "@" || destination.eq_ignore_ascii_case("HEAD")
}

/// How a force push of `source` to `destination` is decided.
fn rewritten(
    repo: &Repository,
    rules: BranchRules<'_>,
    allow: bool,
    remote: Option<&str>,
    local: bool,
    destination: &str,
    operation: Operation,
) -> Result<Outcome, String> {
    let candidate = (!names_current_branch(destination)).then(|| {
        destination
            .strip_prefix("refs/heads/")
            .unwrap_or(destination)
    });
    outcome(
        rules,
        allow,
        candidate,
        || {
            let Some(remote) = remote else {
                return Ok(None);
            };
            // `name:name` is not a local push: its `<dst>` is matched on the remote.
            let branch = if local {
                repo.local_ref(destination, "refs/heads/")?
            } else {
                explicit_branch(destination)
            };
            Ok(branch.map(|branch| (branch, remote.to_owned())))
        },
        repo,
        operation,
    )
}

/// Why a command is denied: risks go to the confirmation window, forbidden operations go
/// nowhere but a person's terminal.
#[derive(Default)]
pub(super) struct Verdict {
    pub risks: Vec<String>,
    pub forbidden: Vec<String>,
}

impl Verdict {
    /// Takes in what one push found, each reason once however many pushes give it.
    fn absorb(&mut self, found: Verdict, seen: &mut HashSet<String>) {
        for risk in found.risks {
            if seen.insert(risk.clone()) {
                self.risks.push(risk);
            }
        }
        for refusal in found.forbidden {
            if seen.insert(refusal.clone()) {
                self.forbidden.push(refusal);
            }
        }
    }

    /// Adds another reading's verdict, each reason once.
    pub(super) fn merge(&mut self, other: Self) {
        for (mine, theirs) in [
            (&mut self.risks, other.risks),
            (&mut self.forbidden, other.forbidden),
        ] {
            for reason in theirs {
                if !mine.contains(&reason) {
                    mine.push(reason);
                }
            }
        }
    }

    fn forbid(&mut self, action: &str, branch: &str, kind: Option<String>) {
        let rule = kind.map_or(String::new(), |kind| format!(" by branch rule '{kind}'"));
        self.forbidden
            .push(format!("{action} '{branch}' is forbidden{rule}"));
    }

    fn push(&mut self, decided: Outcome) {
        match decided {
            Outcome::Allowed => {}
            Outcome::Forbidden { branch, kind } => self.forbid("push to", &branch, kind),
            Outcome::Checked => self.risks.push("push requires a branch check".into()),
        }
    }

    fn delete(
        &mut self,
        decided: Outcome,
        risk: impl FnOnce() -> Result<String, String>,
    ) -> Result<(), String> {
        match decided {
            Outcome::Allowed => {}
            Outcome::Forbidden { branch, kind } => self.forbid("deleting branch", &branch, kind),
            Outcome::Checked => self.risks.push(risk()?),
        }
        Ok(())
    }

    /// A force push keeps its risk unless every destination it rewrites was allowed.
    fn force(&mut self, forced: Vec<Outcome>, position: usize) {
        let mut checked = forced.is_empty();
        for decided in forced {
            match decided {
                Outcome::Allowed => {}
                Outcome::Forbidden { branch, kind } => self.forbid("force push to", &branch, kind),
                Outcome::Checked => checked = true,
            }
        }
        if checked {
            self.risks.insert(position, "force push".into());
        }
    }
}

fn deletion(repo: &Repository, context: &Context, name: &str, tag: bool) -> Result<String, String> {
    if protected(name) {
        return Ok("push targets main/master".into());
    }
    let short = basename(name);
    if name.starts_with("refs/tags/") || tag || context.deleted_tags.contains(name) {
        return Ok(format!("deletes tag '{short}' on the remote"));
    }
    if name.starts_with("refs/heads/") || context.deleted_branches.contains(name) {
        return Ok(format!("deletes branch '{short}' on the remote"));
    }
    if repo.known_branch(name)? {
        return Ok(format!("deletes branch '{name}' on the remote"));
    }
    if name
        .strip_prefix('v')
        .unwrap_or(name)
        .chars()
        .next()
        .is_some_and(char::is_numeric)
        || repo
            .query(&[
                "show-ref",
                "--verify",
                "--quiet",
                &format!("refs/tags/{name}"),
            ])?
            .status
            .success()
    {
        return Ok(format!("deletes tag '{name}' on the remote"));
    }
    Ok(format!(
        "deletes '{name}' on the remote; it is not a known branch, so it may be a tag"
    ))
}

fn resolve(path: &str, cwd: &Path, home: &Path, drive_paths: bool) -> PathBuf {
    match path {
        "~" => home.to_owned(),
        _ if path.starts_with("~/") => home.join(&path[2..]),
        _ => drive_path(path, drive_paths).map_or_else(|| cwd.join(path), PathBuf::from),
    }
}

/// The Windows folder Git Bash finds at `/c` or `/c/x`: `C:/` or `C:/x`. `None` for any other
/// path, and for every path where Git Bash does not run the command.
fn drive_path(path: &str, drive_paths: bool) -> Option<String> {
    let rest = path.strip_prefix('/').filter(|_| drive_paths)?;
    let mut chars = rest.chars();
    let letter = chars.next().filter(char::is_ascii_alphabetic)?;
    let after = chars.as_str();
    if after.is_empty() {
        Some(format!("{}:/", letter.to_ascii_uppercase()))
    } else {
        after
            .starts_with('/')
            .then(|| format!("{}:{after}", letter.to_ascii_uppercase()))
    }
}

/// A folder a command names that the shell works out only when it runs: a variable, a
/// substitution, `~user`, or `-` for the folder before.
fn known_only_when_run(path: &str) -> bool {
    path.contains('$')
        || path.contains('`')
        || path == "-"
        || (path.starts_with('~') && path != "~" && !path.starts_with("~/"))
}

/// The folder Git works in for this command, or `None` when the command names it through
/// something the shell works out only when it runs.
fn repository(
    here: &Path,
    home: &Path,
    prefix: &[String],
    options: &[String],
    drive_paths: bool,
) -> Option<PathBuf> {
    let mut folder = here.to_owned();
    let mut git_dir = "";
    for word in prefix {
        if let Some(path) = word.strip_prefix("GIT_DIR=") {
            git_dir = path;
        }
    }
    for (i, option) in options.iter().enumerate() {
        let value = options.get(i + 1).filter(|w| !w.is_empty());
        if option == "-C"
            && let Some(path) = value
        {
            if known_only_when_run(path) {
                return None;
            }
            folder = resolve(path, &folder, home, drive_paths);
        } else if option == "--git-dir"
            && let Some(path) = value
        {
            git_dir = path;
        } else if let Some(path) = option.strip_prefix("--git-dir=") {
            git_dir = path;
        }
    }
    if git_dir.is_empty() {
        Some(folder)
    } else if known_only_when_run(git_dir) {
        None
    } else {
        Some(resolve(git_dir, &folder, home, drive_paths))
    }
}

/// The folder `cd`, `pushd` or `popd` leaves the shell in, or `None` when it is unknown.
/// `popd`, and `pushd` without a folder, go back along a stack the hook keeps no record of.
fn left_in(
    program: &str,
    args: &[String],
    here: Option<&Path>,
    home: &Path,
    drive_paths: bool,
) -> Option<PathBuf> {
    match basename(program) {
        "popd" => None,
        "pushd" if !args.iter().any(|w| !w.starts_with(['-', '+'])) => None,
        _ => moved(args, here, home, drive_paths),
    }
}

/// The folder `cd` or `pushd` leaves the shell in, or `None` when it is known only when the
/// command runs: named through the shell, or relative to such a folder. `cd -P dir` and
/// `cd -- dir` name it after their options, and a bare `cd` goes home.
fn moved(args: &[String], here: Option<&Path>, home: &Path, drive_paths: bool) -> Option<PathBuf> {
    let target = args
        .iter()
        .skip_while(|w| w.starts_with('-') && w.len() > 1 && w.as_str() != "--")
        .find(|w| w.as_str() != "--");
    match target {
        None => Some(home.to_owned()),
        Some(path) if known_only_when_run(path) => None,
        Some(path) if drive_path(path, drive_paths).is_some() => {
            Some(resolve(path, home, home, drive_paths))
        }
        Some(path) if path == "~" || path.starts_with("~/") || Path::new(path).is_absolute() => {
            Some(resolve(path, home, home, drive_paths))
        }
        Some(path) => here.map(|here| resolve(path, here, home, drive_paths)),
    }
}

/// The risk of a push whose folder the hook cannot name.
const UNKNOWN_FOLDER: &str = "the push runs in a folder known only when the command runs";

pub(super) fn check(
    parsed: Parsed,
    literal: bool,
    cwd: &Path,
    home: &Path,
    types: &BranchTypes,
    cancel: &Cancellation,
    deadline: Instant,
) -> Result<Verdict, String> {
    // Each scope's folder once a command set it; the inner `None` is a folder known only when
    // the command runs.
    let mut folders: Vec<Option<Option<PathBuf>>> = vec![None; parsed.parents.len()];
    folders[0] = Some(Some(cwd.to_owned()));
    let mut context = Context::default();
    let mut verdict = Verdict::default();
    let mut seen = HashSet::new();
    // ADR-0033: what a reading cannot follow may hide a push anywhere, so a push word is enough.
    if parsed.push_words
        && let Some(reason) = &parsed.unclear
    {
        verdict.risks.push(format!(
            "the hook cannot read this command for certain: {reason}"
        ));
    }
    let alone = literal && parsed.total == 1 && parsed.commands.len() == 1;
    for command in parsed.commands {
        if Instant::now() >= deadline {
            return Err(super::TIMEOUT.into());
        }
        let mut ancestor = command.scope;
        while folders[ancestor].is_none() {
            ancestor = parsed.parents[ancestor];
        }
        let here = folders[ancestor].clone().flatten();
        folders[command.scope] = Some(here.clone());
        let i = command_index(&command.words);
        let args = &command.words[i + 1..];
        if moves_folder(&command.words) {
            // Inside Git's own folder a plain file command can rewrite HEAD.
            if args.iter().any(|w| names_git_folder(w)) {
                context.lost = true;
            }
            folders[command.scope] = Some(left_in(
                &command.words[i],
                args,
                here.as_deref(),
                home,
                command.drive_paths,
            ));
            continue;
        }
        let pos = git_subcommand(args);
        let Some((sub, rest)) = args[pos..].split_first() else {
            continue;
        };
        let exact = command.exact && runs_git_exactly(&command.words);
        // A program in front of it may add words the hook never sees.
        let opaque =
            configured(&args[..pos], &command.words[..i]) || (command.filled && !fixed_route(sub));
        context.note(sub, rest, opaque);
        match sub.as_str() {
            "push" => {
                let prefix = &command.words[..i];
                let options = &args[..pos];
                let path = here
                    .as_deref()
                    .and_then(|here| repository(here, home, prefix, options, command.drive_paths));
                let Some(path) = path else {
                    if seen.insert(UNKNOWN_FOLDER.to_owned()) {
                        verdict.risks.push(UNKNOWN_FOLDER.to_owned());
                    }
                    continue;
                };
                let overrides = overrides(options, prefix);
                let mut push = Push::parse(rest);
                push.filled = command.filled;
                push.after_unread = command.after_unread;
                push.relocated = relocated(prefix);
                let found = push.risks(
                    &Repository {
                        path: &path,
                        cancel,
                        deadline,
                    },
                    &context,
                    overrides,
                    types,
                    alone && i == 0 && pos == 0 && command.words[0] == "git",
                )?;
                verdict.absorb(found, &mut seen);
            }
            "subtree" | "send-pack" if pushes(args) => {
                let risk = format!("git {sub} updates a remote ref the hook does not check");
                if seen.insert(risk.clone()) {
                    verdict.risks.push(risk);
                }
            }
            _ => context.follow(sub, rest, exact),
        }
    }
    Ok(verdict)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_the_shell_works_out_when_it_runs_is_not_named() {
        for path in [
            "$D",
            "$D/work",
            "${D}",
            "$(pwd)",
            "`pwd`/x",
            "-",
            "~someone/x",
        ] {
            assert!(known_only_when_run(path), "{path}");
        }
        for path in ["~", "~/repo", "/work/repo", "repo", "-P", "C:/work"] {
            assert!(!known_only_when_run(path), "{path}");
        }
    }

    #[test]
    fn git_options_naming_the_folder_through_a_variable_leave_it_unknown() {
        let here = Path::new("/work/here");
        let home = Path::new("/home/me");
        let words = |list: &[&str]| list.iter().map(|w| (*w).to_owned()).collect::<Vec<_>>();
        let folder = |prefix: &[&str], options: &[&str]| {
            repository(here, home, &words(prefix), &words(options), false)
        };
        assert_eq!(folder(&[], &["-C", "$D"]), None);
        assert_eq!(folder(&[], &["--git-dir", "$D/.git"]), None);
        assert_eq!(folder(&[], &["--git-dir=`pwd`"]), None);
        assert_eq!(folder(&["GIT_DIR=$D"], &[]), None);
        assert_eq!(folder(&[], &["-C", "repo"]), Some(here.join("repo")));
        assert_eq!(folder(&["GIT_DIR=x.git"], &[]), Some(here.join("x.git")));
        assert_eq!(folder(&[], &[]), Some(here.to_owned()));
    }

    #[test]
    fn git_bash_names_a_drive_by_its_letter_and_nothing_else_does() {
        for (path, drive) in [
            ("/c", "C:/"),
            ("/c/", "C:/"),
            ("/c/work/repo", "C:/work/repo"),
            ("/D/work", "D:/work"),
        ] {
            assert_eq!(drive_path(path, true).as_deref(), Some(drive), "{path}");
            assert_eq!(drive_path(path, false), None, "{path}");
        }
        for path in [
            "//server/share",
            "/cx/y",
            "/1/x",
            "/é/x",
            "c/x",
            "C:/x",
            "/",
            "",
            "~/x",
        ] {
            assert_eq!(drive_path(path, true), None, "{path}");
        }
    }

    #[test]
    fn a_drive_git_bash_names_is_the_folder_only_where_git_bash_runs() {
        let here = Path::new("/work/here");
        let home = Path::new("/home/me");
        let words = |list: &[&str]| list.iter().map(|w| (*w).to_owned()).collect::<Vec<_>>();
        let drive = Some(PathBuf::from("C:/work/repo"));
        // Where the path stays as written it is rooted, so every folder ends there.
        let literal = || PathBuf::from("/c/work/repo");

        for drive_paths in [true, false] {
            let cd = |args: &[&str], here| moved(&words(args), here, home, drive_paths);
            let git = |prefix: &[&str], options: &[&str]| {
                repository(here, home, &words(prefix), &words(options), drive_paths)
            };
            let expected = |literal: PathBuf| {
                if drive_paths {
                    drive.clone()
                } else {
                    Some(literal)
                }
            };
            assert_eq!(cd(&["/c/work/repo"], Some(here)), expected(literal()));
            assert_eq!(cd(&["-P", "/c/work/repo"], Some(here)), expected(literal()));
            assert_eq!(git(&[], &["-C", "/c/work/repo"]), expected(literal()));
            assert_eq!(git(&[], &["--git-dir=/c/work/repo"]), expected(literal()));
            assert_eq!(git(&["GIT_DIR=/c/work/repo"], &[]), expected(literal()));
            assert_eq!(cd(&["repo"], Some(here)), Some(here.join("repo")));
            assert_eq!(cd(&["~/repo"], None), Some(home.join("repo")));
        }
        // After a folder known only when the command runs, a drive is still a place to stand.
        assert_eq!(moved(&words(&["/c/work/repo"]), None, home, true), drive);
        assert_eq!(moved(&words(&["sub"]), None, home, true), None);
    }

    fn words(list: &[&str]) -> Vec<String> {
        list.iter().map(|word| (*word).to_owned()).collect()
    }

    #[test]
    fn a_word_that_may_name_gits_own_folder_is_told_apart() {
        for word in [
            ".git",
            "repo/.git",
            ".git/HEAD",
            ".GIT",
            r".git\HEAD",
            r"C:\repo\.git",
            ".gi?",
            "x/.g*",
        ] {
            assert!(names_git_folder(word), "{word}");
        }
        for word in [".gitignore", ".github", "repo.github/x", "*.md", "src/*.rs"] {
            assert!(!names_git_folder(word), "{word}");
        }
        for word in ["Head", "x/HEAD", "$TMP/x", "`pwd`"] {
            assert!(super::super::commands::may_name_git_files(word), "{word}");
        }
        assert!(!super::super::commands::may_name_git_files("/tmp/aw-log"));
    }

    #[test]
    fn a_checkout_records_every_branch_it_may_leave() {
        let mut context = Context::default();
        context.checkout(&words(&["main"]));
        context.checkout(&words(&["-b", "feature"]));
        assert_eq!(context.targets, ["main", "feature"]);
        assert_eq!(context.switched, "feature");
        for restore in [
            &["main", "--", "file"][..],
            &["origin/main", "package-lock.json"],
        ] {
            let mut context = Context::default();
            context.checkout(&words(restore));
            assert!(
                context.targets.is_empty() && context.switched.is_empty(),
                "{restore:?}"
            );
        }
        let mut switch = Context::default();
        switch.checkout(&words(&["main", "--"]));
        assert_eq!(switch.targets, ["main"]);
        for unknown in [&["-"][..], &["-B"], &["-Bmain"]] {
            let mut context = Context::default();
            context.checkout(&words(unknown));
            assert!(context.lost, "{unknown:?}");
        }
    }

    #[test]
    fn the_usual_ways_to_name_the_current_branch_are_known() {
        assert!(current_branch_idiom("$(git branch --show-current)"));
        assert!(current_branch_idiom(
            "refs/heads/`git rev-parse --abbrev-ref HEAD`"
        ));
        assert!(!current_branch_idiom("$(echo main)"));
        assert!(!current_branch_idiom(
            "$(git branch --show-current; echo main)"
        ));
    }
}
