//! Classify shell pushes and explain which remote references may change.
//! The Git commands in this module only read local references and configuration.

use super::commands::{basename, command_index, git_subcommand, moves_folder, runs_git_exactly};
use super::shell::Parsed;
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
        let output = self.query(&["rev-parse", "--abbrev-ref", "HEAD"])?;
        let branch = output.stdout.trim();
        if !output.status.success() || branch.is_empty() {
            return Err("The current branch could not be determined.".into());
        }
        Ok(branch.to_owned())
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

/// Letter case is ignored: a disk that ignores it keeps `Main` and `main` in one file.
fn protected(name: &str) -> bool {
    let name = name.to_lowercase();
    matches!(
        name.as_str(),
        "main" | "master" | "heads/main" | "heads/master"
    ) || name.ends_with("/heads/main")
        || name.ends_with("/heads/master")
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
    let exact_main = matches!(branch.to_lowercase().as_str(), "main" | "master");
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
    deleted_tags: HashSet<String>,
    deleted_branches: HashSet<String>,
}

impl Context {
    fn checkout(&mut self, args: &[String]) {
        if args.iter().any(|w| w == "--") {
            return;
        }
        let tracking = args.iter().any(|w| matches!(w.as_str(), "-t" | "--track"));
        for (i, word) in args.iter().enumerate() {
            if matches!(word.as_str(), "-b" | "-B" | "-c" | "-C") {
                self.switched = args.get(i + 1).cloned().unwrap_or_default();
                break;
            }
            if !word.starts_with('-') {
                let branch = if tracking {
                    word.split_once('/').map_or(word.as_str(), |(_, tail)| tail)
                } else {
                    word
                };
                branch.clone_into(&mut self.switched);
            }
        }
    }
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
        if self.dry {
            return Ok(verdict);
        }
        // What the hook reads (HEAD, refs, configuration, the folder) must be what the push
        // will see, so only a lone `git push` of plain options may skip the window.
        let allow = sole && !self.unusual && context.switched.is_empty() && !context.unsure;
        let risks = &mut verdict.risks;
        if self.prune {
            risks.push("push --prune may delete remote branches or tags".into());
        }
        if self.all {
            risks.push("push --all includes main/master".into());
        }
        let remote = self.operands.first().copied().or(self.remote_option);
        let refspecs = self.operands.get(1..).unwrap_or_default();
        let customizable_push = types.has_push_rules();
        let uses_branch_rules = customizable_push
            || self.force
            || !self.leases.is_empty()
            || self.delete
            || refspecs
                .iter()
                .any(|reference| reference.len() > 1 && reference.starts_with([':', '+']));
        let common = if uses_branch_rules && types.has_repository_rules() {
            let output = repo.query(levels::COMMON_DIRECTORY_ARGS)?;
            if !output.status.success() {
                return Err("Git could not identify the repository for the branch rules.".into());
            }
            let directory = output.stdout.strip_suffix('\n').unwrap_or(&output.stdout);
            Some(levels::canonical_directory(repo.path, directory)?)
        } else {
            None
        };
        let push_rules = types.rules(Operation::Push, common.as_deref());
        let force_rules = types.rules(Operation::ForcePush, common.as_deref());
        let delete_rules = types.rules(Operation::Delete, common.as_deref());
        let implicit = refspecs.is_empty() && !self.tags_only && !self.all;
        if overrides {
            risks.push("command-local Git configuration may override push routing".into());
        }
        risks.extend(repo.push_config_risks(remote, refspecs, implicit)?);
        // A force push goes without a window only when every destination it rewrites is a
        // branch whose type says `none`; anything unproven keeps the check.
        let mut forced = Vec::new();
        let mut tag = false;
        for &reference in refspecs {
            let forced_ref = reference.strip_prefix('+');
            let mut force = self.force || forced_ref.is_some();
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
                    deleted(repo, delete_rules, allow, remote, name)?
                };
                verdict.delete(decided, || deletion(repo, context, name, tag))?;
            } else if reference == ":" || reference.contains('*') {
                verdict
                    .risks
                    .push("pushes matching branches, main/master included".into());
                if force {
                    forced.push(Outcome::Checked);
                }
            } else {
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
                    let full = if !allow {
                        None
                    } else if tag && plain(destination) {
                        Some(format!("refs/tags/{destination}"))
                    } else if destination.starts_with("refs/") && plain(destination) && !local {
                        Some(destination.to_owned())
                    } else if local {
                        if let Some(branch) = repo.local_ref(destination, "refs/heads/")? {
                            Some(format!("refs/heads/{branch}"))
                        } else {
                            repo.local_ref(destination, "refs/tags/")?
                                .map(|tag| format!("refs/tags/{tag}"))
                        }
                    } else {
                        None
                    };
                    let Some(full) = full else {
                        forced.push(Outcome::Checked);
                        tag = false;
                        continue;
                    };
                    force = self.lease_matches(&full);
                }
                if force && !self.delete {
                    forced.push(if tag {
                        Outcome::Checked
                    } else {
                        rewritten(
                            repo,
                            force_rules,
                            allow,
                            remote,
                            local,
                            destination,
                            Operation::ForcePush,
                        )?
                    });
                } else if push_rules.customized() {
                    if !(allow && repo.tag_destination(remote, destination, tag, local)?) {
                        let decided = if tag {
                            Outcome::Checked
                        } else {
                            rewritten(
                                repo,
                                push_rules,
                                allow,
                                remote,
                                local,
                                destination,
                                Operation::Push,
                            )?
                        };
                        verdict.push(decided);
                    }
                } else if protected(destination) {
                    verdict.risks.push("push targets main/master".into());
                } else if names_current_branch(destination)
                    || destination.contains("$(")
                    || destination.contains('`')
                {
                    if context.unsure {
                        verdict.risks.push(UNSURE.into());
                    }
                    let branch = repo.branch(context)?;
                    if matches!(branch.as_str(), "main" | "master") {
                        verdict
                            .risks
                            .push(format!("pushes the current branch '{branch}' (protected)"));
                    }
                }
            }
            tag = false;
        }
        if implicit && !self.leases.is_empty() && !allow {
            forced.push(Outcome::Checked);
        } else if implicit {
            if context.unsure {
                verdict.risks.push(UNSURE.into());
            }
            let branch = repo.branch(context)?;
            let force = self.force || self.lease_matches(&format!("refs/heads/{branch}"));
            let rules = if force { force_rules } else { push_rules };
            let decided = self.current_branch(repo, branch, force, rules, allow, &mut verdict)?;
            if let Some(decided) = decided {
                forced.push(decided);
            }
        }
        if self.force || (self.tags_only && !self.leases.is_empty()) || !forced.is_empty() {
            verdict.force(forced, usize::from(self.prune));
        }
        Ok(verdict)
    }
}

impl Push<'_> {
    /// A push without refspecs, which goes to the current branch.
    fn current_branch(
        &self,
        repo: &Repository,
        branch: String,
        force: bool,
        rules: BranchRules<'_>,
        allow: bool,
        verdict: &mut Verdict,
    ) -> Result<Option<Outcome>, String> {
        if !force && !rules.customized() {
            if matches!(branch.as_str(), "main" | "master") {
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
            Some(&branch),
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
            folders[command.scope] = Some(moved(args, here.as_deref(), home, command.drive_paths));
            continue;
        }
        let pos = git_subcommand(args);
        let Some((sub, rest)) = args[pos..].split_first() else {
            continue;
        };
        let exact = command.exact && runs_git_exactly(&command.words);
        match sub.as_str() {
            "checkout" | "switch" if exact => context.checkout(rest),
            "checkout" | "switch" => context.unsure = true,
            "branch"
                if exact
                    && rest
                        .iter()
                        .any(|w| matches!(w.as_str(), "-d" | "-D" | "--delete")) =>
            {
                context
                    .deleted_branches
                    .extend(rest.iter().filter(|w| !w.starts_with('-')).cloned());
            }
            "tag" if exact && rest.iter().any(|w| matches!(w.as_str(), "-d" | "--delete")) => {
                context
                    .deleted_tags
                    .extend(rest.iter().filter(|w| !w.starts_with('-')).cloned());
            }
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
                let overrides = options.iter().any(|word| {
                    word.starts_with("-c")
                        || word == "--config-env"
                        || word.starts_with("--config-env=")
                }) || prefix.iter().any(|word| {
                    word.starts_with("GIT_CONFIG") || word.starts_with("GIT_NAMESPACE=")
                });
                let found = Push::parse(rest).risks(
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
                for risk in found.risks {
                    if seen.insert(risk.clone()) {
                        verdict.risks.push(risk);
                    }
                }
                for refusal in found.forbidden {
                    if seen.insert(refusal.clone()) {
                        verdict.forbidden.push(refusal);
                    }
                }
            }
            _ => {}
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
}
