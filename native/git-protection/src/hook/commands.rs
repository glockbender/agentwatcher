//! Which shell words name a program, and which arguments that program executes as code.

pub(super) fn basename(word: &str) -> &str {
    word.rsplit('/').next().unwrap_or(word)
}

/// The program a word starts, the way the system finds it: macOS and Windows ignore case in
/// file names, and Windows adds `.exe`, `.com`, `.cmd` or `.bat`. So `GIT`, `git.exe` and
/// `C:\Git\cmd\git.exe` all name `git`. Used to find the program a command runs, where a name read too widely only makes the
/// hook look closer. Not used where a wider reading would make it look away: whether a `cd`
/// moves the shell's folder (`moves_folder`), what a Git command leaves behind
/// (`runs_git_exactly`, with `exact` for the commands that started it), and which word inside a
/// container is its shell.
pub(super) fn program(word: &str) -> String {
    let name = word
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(word)
        .to_ascii_lowercase();
    [".exe", ".com", ".cmd", ".bat"]
        .iter()
        .find_map(|suffix| name.strip_suffix(suffix))
        .map_or_else(|| name.clone(), str::to_owned)
}

fn wrapper(name: &str) -> Option<&'static [&'static str]> {
    Some(match name {
        "sudo" => &[
            "-u",
            "--user",
            "-g",
            "--group",
            "-h",
            "--host",
            "-p",
            "--prompt",
            "-C",
            "--close-from",
            "-D",
            "--chdir",
            "-R",
            "--chroot",
            "-r",
            "--role",
            "-t",
            "--type",
            "-T",
            "--command-timeout",
            "-U",
            "--other-user",
        ],
        "doas" => &["-u", "-C"],
        "env" => &[
            "-a",
            "--argv0",
            "-u",
            "--unset",
            "-C",
            "--chdir",
            "-S",
            "--split-string",
            "-P",
            "-L",
            "-U",
        ],
        "exec" => &["-a"],
        "nice" => &["-n", "--adjustment"],
        "timeout" | "gtimeout" => &["-k", "-s", "--kill-after", "--signal"],
        "xargs" => &[
            "-I",
            "-L",
            "-n",
            "--max-args",
            "-P",
            "--max-procs",
            "-s",
            "--max-chars",
            "-E",
            "-d",
            "--delimiter",
            "-a",
            "--arg-file",
            "--process-slot-var",
            "-J",
            "-R",
            "-S",
        ],
        "stdbuf" => &["-i", "--input", "-o", "--output", "-e", "--error"],
        "caffeinate" => &["-t", "-w"],
        "ionice" => &["-c", "--class", "-n", "--classdata", "-p", "--pid"],
        "command" | "builtin" | "nohup" | "time" | "chronic" => &[],
        _ => return None,
    })
}

fn assignment(word: &str) -> bool {
    word.split_once('=').is_some_and(|(name, _)| {
        let mut bytes = name.bytes();
        bytes
            .next()
            .is_some_and(|b| b.is_ascii_alphabetic() || b == b'_')
            && bytes.all(|b| b.is_ascii_alphanumeric() || b == b'_')
    })
}

/// How a word is read as the name of a program: `program`, or `exact`.
pub(super) type Names = fn(&str) -> String;

/// The name exactly as written, the way main read every name before `program`.
pub(super) fn exact(word: &str) -> String {
    basename(word).to_owned()
}

pub(super) fn command_index(words: &[String]) -> usize {
    index(words, program)
}

/// Whether a program in front of this one adds words after it: `xargs`, or `env -S` with the
/// string it splits. The command it starts gets arguments the hook never sees.
pub(super) fn adds_arguments(words: &[String]) -> bool {
    let i = command_index(words);
    words[..i]
        .iter()
        .enumerate()
        .any(|(j, word)| match program(word).as_str() {
            "xargs" => true,
            "env" => words[j + 1..i].iter().any(|option| {
                option.starts_with("-S")
                    || option.starts_with("--split-string")
                    || (option.starts_with('-')
                        && !option.starts_with("--")
                        && option.contains('S'))
            }),
            _ => false,
        })
}

/// Whether the command hands the commands it runs arguments the hook never sees (`xargs`,
/// `parallel`, `find -exec`, `forfiles`), or runs them in another repository, on another machine
/// or as another account (`git submodule foreach`, `git bisect run`, `ssh`, `runas`). A push found
/// inside proves nothing by its words.
pub(super) fn fills_arguments(words: &[String]) -> bool {
    if adds_arguments(words) {
        return true;
    }
    let i = command_index(words);
    let Some(name) = words.get(i).map(|word| program(word)) else {
        return false;
    };
    match name.as_str() {
        // `forfiles` fills in `@file` and its kin; `runas` runs as another account, with its
        // own Git configuration.
        "xargs" | "parallel" | "find" | "ssh" | "forfiles" | "runas" => true,
        "git" => {
            let rest = &words[i + 1..];
            matches!(
                &rest[git_subcommand(rest)..],
                [sub, operation, ..]
                    if (sub == "submodule" && operation == "foreach")
                        || (sub == "bisect" && operation == "run")
            )
        }
        _ => false,
    }
}

/// Whether a command the policy does not read leaves the current branch where it was: a
/// program that runs no other program and writes no file of Git's own. Its redirections are
/// checked apart.
pub(super) fn harmless(words: &[String]) -> bool {
    let i = command_index(words);
    let Some(name) = words.get(i).map(|word| program(word)) else {
        return false;
    };
    // `xargs` in front adds file names the hook never sees.
    if words[..i].iter().any(|word| program(word) == "xargs")
        || !embedded(words, program).is_empty()
    {
        return false;
    }
    ONLY_READ.contains(&name.as_str())
        || (WRITE_NAMED.contains(&name.as_str())
            && !words.iter().any(|word| may_name_git_files(word)))
}

/// Programs that read, print, wait or signal, write no file and start no program. `rg --pre` and
/// `sort --compress-program` start one, so they are not here.
const ONLY_READ: [&str; 22] = [
    "true", "false", ":", "echo", "printf", "pwd", "sleep", "date", "ls", "test", "[", "which",
    "cat", "head", "tail", "wc", "grep", "diff", "jq", "kill", "pkill", "killall",
];

/// Programs that write the files their words name, or files inside the folders they name.
const WRITE_NAMED: [&str; 9] = [
    "tee", "rm", "mkdir", "touch", "cp", "mv", "ln", "chmod", "uniq",
];

/// Programs and keywords that may start a program, but never the one their words name: those are
/// patterns, files, topics or values.
const TAKE_TEXT: [&str; 38] = [
    "gh", "glab", "info", "help", "say", "apropos", "whatis", "type", "whereis", "logger",
    "basename", "dirname", "return", "throw", "exit", "rg", "ag", "ack", "egrep", "fgrep", "sed",
    "awk", "sort", "cut", "tr", "less", "more", "man", "tldr", "for", "select", "case", "[[",
    "export", "local", "alias", "set", "read",
];

/// Whether a program may start the command its words name: any program that `embedded` does not
/// read by its own rules and the hook does not know to take its words for something else. So a
/// launcher needs no entry of its own.
///
/// On Windows Codex's PowerShell text is read as POSIX too, so what PowerShell starts a statement
/// with is no launcher: `$out = git push`, `[string]$out = …`, `try { … }`. Without the `=` a
/// variable is a program a POSIX shell still works out: `$SUDO git push`.
fn may_start_its_words(name: &str, rest: &[String]) -> bool {
    let assigns = rest
        .iter()
        .take_while(|word| program(word) != "git")
        .any(|word| matches!(word.as_str(), "=" | "+="));
    !(name.starts_with('[')
        || (name.starts_with('$') && assigns)
        || super::powershell::BLOCK_KEYWORDS.contains(&name)
        || ONLY_READ.contains(&name)
        || WRITE_NAMED.contains(&name)
        || TAKE_TEXT.contains(&name)
        || SHELLS.contains(&name)
        || super::powershell::READS.contains(&name)
        || super::cmd::PRINTS.contains(&name)
        || matches!(
            name,
            "git" | "pwsh" | "powershell" | "cmd" | "forfiles" | "runas" | "eval" | "ssh"
        )
        || matches!(name, "watch" | "parallel" | "find"))
}

/// Whether what the command starts runs in a checkout or a folder the hook does not know: in a
/// container, or through a program it knows nothing of.
pub(super) fn starts_elsewhere(words: &[String]) -> bool {
    let i = command_index(words);
    words.get(i).is_some_and(|word| {
        let name = program(word);
        is_container(&name) || may_start_its_words(&name, &words[i + 1..])
    })
}

/// The push a program the hook does not know starts: the first word that names Git with a push
/// after it, or the `-c` script of the first shell.
fn started_push(rest: &[String], name_of: Names) -> Option<Embedded<'_>> {
    let mut n = 0;
    while let Some(word) = rest.get(n) {
        let args = &rest[n + 1..];
        // Options already read are passed over, so a long command is read once.
        n += 1;
        if name_of(word) == "git" {
            if pushes(args) {
                return Some(Embedded::Command(&rest[n - 1..]));
            }
            n += git_subcommand(args);
        } else if is_shell(word, name_of) {
            let options = shell_options(args);
            n += options.end;
            if let Some(script) = rest.get(n).filter(|_| options.script) {
                return Some(Embedded::Script(script.clone()));
            }
        }
    }
    None
}

/// Whether the arguments of `git` update a remote: `push`, `send-pack` or `subtree push`.
pub(super) fn pushes(args: &[String]) -> bool {
    let Some((subcommand, mut rest)) = args[git_subcommand(args)..].split_first() else {
        return false;
    };
    if subcommand == "subtree" {
        while let Some(option) = rest.first().filter(|w| w.starts_with('-')) {
            let value = matches!(
                option.as_str(),
                "-P" | "--prefix"
                    | "-b"
                    | "--branch"
                    | "-m"
                    | "--message"
                    | "--annotate"
                    | "--onto"
            );
            rest = rest.get(1 + usize::from(value)..).unwrap_or_default();
        }
        return rest.first().is_some_and(|operation| operation == "push");
    }
    matches!(subcommand.as_str(), "push" | "send-pack")
}

/// The words the shell replaces by what a command prints and then runs: a program named by
/// `$(…)` or backticks, and `<(…)` handed to a shell, `source` or `.` as its script.
pub(super) fn printed_code(words: &[String]) -> impl Iterator<Item = &str> {
    let i = command_index(words);
    let runs_file = words
        .get(i)
        .is_some_and(|w| is_shell(w, program) || matches!(w.as_str(), "source" | "."));
    words
        .iter()
        .enumerate()
        .skip(i)
        .filter_map(move |(n, word)| {
            if n == i {
                // What follows the substitution is a path: `$(git rev-parse --show-toplevel)/push.sh`.
                let (open, close) = [("$(", ')'), ("`", '`')]
                    .into_iter()
                    .find(|(open, _)| word.starts_with(open))?;
                let end = word.rfind(close).unwrap_or(word.len());
                word.get(open.len()..end)
            } else {
                (runs_file && word.starts_with("<(")).then_some(word.as_str())
            }
        })
}

/// Whether a word may name a file in Git's own folder: it names `.git` or `HEAD` in any case,
/// as the macOS file system reads them, matches a hidden name by a pattern, or the shell fills
/// it in. `.gitignore` and `.github` do not count.
pub(super) fn may_name_git_files(word: &str) -> bool {
    names_git_folder(word)
        || word.to_ascii_lowercase().contains("head")
        || word.contains('$')
        || word.contains('`')
}

/// Whether a word may name Git's own folder: `.git` itself, a path through it, or a pattern
/// that can match a hidden name. Paths are split by `/` and by `\`, as Windows writes them.
pub(super) fn names_git_folder(word: &str) -> bool {
    let word = word.to_ascii_lowercase();
    word.contains(".git/")
        || word.contains(".git\\")
        || word.rsplit(['/', '\\']).next() == Some(".git")
        || ((word.starts_with('.') || word.contains("/.") || word.contains("\\."))
            && word.contains(['*', '?', '[']))
}

/// The command `parallel` runs: its words up to the first `:::`, after the options and their
/// values.
fn parallel_template(rest: &[String]) -> Option<String> {
    let mut pos = 0;
    while let Some(option) = rest.get(pos).filter(|w| w.starts_with('-')) {
        pos += 1 + usize::from(matches!(
            option.as_str(),
            "-j" | "--jobs"
                | "-P"
                | "-S"
                | "--sshlogin"
                | "-n"
                | "-N"
                | "--max-args"
                | "--colsep"
                | "-d"
                | "--delimiter"
                | "-a"
                | "--arg-file"
                | "--timeout"
                | "--delay"
                | "-I"
                | "--joblog"
                | "--results"
                | "--workdir"
                | "--wd"
                | "--tag-string"
        ));
    }
    let template: Vec<&str> = rest[pos.min(rest.len())..]
        .iter()
        .map(String::as_str)
        .take_while(|w| !w.starts_with(":::"))
        .collect();
    (!template.is_empty()).then(|| template.join(" "))
}

/// Whether the command is a `cd` or `pushd` that moves the shell's own folder.
///
/// The words before it are read exactly, not as `program` reads them: a builtin such as
/// `command` or `time` is one only when spelled so. `COMMAND cd x` and `TIME cd x` start
/// `/usr/bin/command` and `/usr/bin/time` instead, and the folder stays where it was, measured
/// on macOS 27.2 in bash and zsh. A `cd` taken to move it would have the hook judge the next push
/// in another repository.
pub(super) fn moves_folder(words: &[String]) -> bool {
    words
        .get(index(words, exact))
        .is_some_and(|word| matches!(basename(word), "cd" | "pushd" | "popd"))
}

/// Whether a `cd` that `moves_folder` finds is this shell's own builtin: spelled bare, with only
/// keywords, assignments or `builtin` before it. In front of anything else it starts another
/// program, which leaves the shell's folder where it was: `env cd x`, `sudo cd x`, `/usr/bin/cd x`.
/// `command cd x` moves it in bash and not in zsh (measured on macOS 27.2). The hook cannot follow
/// such a `cd` either way, so it reads the input as unclear.
pub(super) fn moves_this_shells_folder(words: &[String]) -> bool {
    let i = index(words, exact);
    words
        .get(i)
        .is_some_and(|word| matches!(word.as_str(), "cd" | "pushd" | "popd"))
        && words[..i]
            .iter()
            .all(|word| KEYWORDS.contains(&word.as_str()) || assignment(word) || word == "builtin")
}

/// The words a shell reads before a command without starting a program.
const KEYWORDS: [&str; 12] = [
    "!", "{", "}", "if", "then", "elif", "else", "fi", "do", "done", "while", "until",
];

/// Whether the command runs `git` spelled exactly so, with the words before it read exactly too.
///
/// What a Git command leaves behind — above all the branch a `checkout` switched to — is
/// remembered only then, and only when the commands that started it were read exactly as well
/// (`shell::Command::exact`): `Git.exe checkout` and `EVAL git checkout` find no program
/// (measured on macOS 27.2), and the push after them still goes from the old branch. A checkout
/// read only the wide way is not ignored either: `GIT checkout` does switch, so it makes the
/// policy unsure of the current branch instead.
pub(super) fn runs_git_exactly(words: &[String]) -> bool {
    words
        .get(index(words, exact))
        .is_some_and(|word| basename(word) == "git")
}

fn index(words: &[String], name_of: Names) -> usize {
    let mut i = words
        .iter()
        .take_while(|word| KEYWORDS.contains(&word.as_str()))
        .count();
    while let Some(word) = words.get(i) {
        if assignment(word) {
            i += 1;
            continue;
        }
        let name = name_of(word);
        let Some(options) = wrapper(&name) else {
            break;
        };
        i += 1;
        while let Some(option) = words.get(i).filter(|o| o.starts_with('-')) {
            i += 1;
            if option == "--" {
                break;
            }
            i += usize::from(options.contains(&option.as_str()));
        }
        i += usize::from(matches!(name.as_str(), "timeout" | "gtimeout"));
    }
    i.min(words.len())
}

pub(super) fn git_subcommand(args: &[String]) -> usize {
    let mut i = 0;
    while let Some(option) = args.get(i).filter(|o| o.starts_with('-')) {
        i += if matches!(
            option.as_str(),
            "-C" | "-c" | "--git-dir" | "--work-tree" | "--namespace" | "--config-env"
        ) {
            2
        } else {
            1
        };
    }
    i.min(args.len())
}

const SHELLS: [&str; 6] = ["sh", "bash", "zsh", "dash", "ksh", "fish"];

/// Files that are the input of the program that opens them.
const STDIN_FILES: [&str; 3] = ["/dev/stdin", "/dev/fd/0", "/proc/self/fd/0"];

fn is_shell(word: &str, name_of: Names) -> bool {
    SHELLS.contains(&name_of(word).as_str())
}

pub(super) fn is_container(name: &str) -> bool {
    matches!(name, "docker" | "podman" | "nerdctl" | "kubectl")
}

/// The commands a container at `i` may start without a shell (`docker run img git push …`):
/// each word that names Git, `cmd` or PowerShell starts one, read like `find -exec`'s. A wrong
/// one, such as a mount ending in `/git`, only makes the hook look closer.
fn container_commands(words: &[String], i: usize) -> impl Iterator<Item = Embedded<'_>> {
    (i + 1..words.len())
        .filter(|&n| {
            matches!(
                program(&words[n]).as_str(),
                "git" | "cmd" | "pwsh" | "powershell"
            )
        })
        .map(|n| Embedded::Command(&words[n..]))
}

/// Where the shells a command starts are named: the command itself, or for a container every
/// word after it that names a shell. A container's own options are not read, so a container or
/// pod called `sh`, or an option whose value is `-c`, is one more candidate rather than the one
/// that hides the real `sh -c` behind it. Names inside a container are read exactly: they are
/// case-sensitive there, unlike a shell this system starts.
fn shell_positions(words: &[String], i: usize, name_of: Names) -> Vec<usize> {
    let Some(name) = words.get(i).map(|word| name_of(word)) else {
        return Vec::new();
    };
    if is_shell(&name, name_of) {
        return vec![i];
    }
    if is_container(&name) {
        return (i + 1..words.len())
            .filter(|&n| SHELLS.contains(&basename(&words[n])))
            .collect();
    }
    Vec::new()
}

/// Where a shell takes its commands from.
enum Source<'a> {
    Script(&'a str),
    Input,
    /// A file, or nothing at all.
    Elsewhere,
}

/// The options in front of what a shell runs.
struct ShellOptions {
    /// `-c`: the word after the options is a script.
    script: bool,
    /// `-s`: the script comes from the input, whatever words follow.
    input: bool,
    end: usize,
}

fn shell_options<T: AsRef<str>>(args: &[T]) -> ShellOptions {
    let mut i = 0;
    let mut script = false;
    let mut input = false;
    while let Some(option) = args.get(i).map(AsRef::as_ref) {
        match option {
            "-o" | "+o" | "-O" | "+O" | "--rcfile" | "--init-file" | "--emulate" => i += 2,
            "--" | "-" => {
                i += 1;
                break;
            }
            _ if option.starts_with("--") => i += 1,
            _ if option.starts_with(['-', '+']) && option.len() > 1 => {
                script |= option.starts_with('-') && option.contains('c');
                input |= option.starts_with('-') && option.contains('s');
                i += 1 + usize::from(option.ends_with(['o', 'O']));
            }
            _ => break,
        }
    }
    ShellOptions {
        script,
        input,
        end: i.min(args.len()),
    }
}

fn shell_source<T: AsRef<str>>(args: &[T]) -> Source<'_> {
    let options = shell_options(args);
    match args.get(options.end).map(AsRef::as_ref) {
        Some(text) if options.script => Source::Script(text),
        None if !options.script => Source::Input,
        Some(word) if STDIN_FILES.contains(&word) => Source::Input,
        Some(word) if may_hold_options(word) => Source::Input,
        _ if options.input => Source::Input,
        _ => Source::Elsewhere,
    }
}

/// Whether the command leaves a shell of this machine open that runs what is typed into it later:
/// `bash`, `sudo -s`, `wsl`, `cmd /k dir` (ADR-0070). Unlike `reads_stdin`, where a guess only
/// makes the hook look closer, this decides a refusal, so it holds only when the words say so:
/// `bash "$f"` runs a file. A `cmd` or PowerShell with no command is refused before this
/// (ADR-0033). Whether the command is given its input is the reader's to know.
pub(super) fn waits(words: &[String]) -> bool {
    let i = command_index(words);
    let (before, rest) = words.split_at(i);
    // `command -v bash` prints where bash is, and `xargs bash` gives it file names.
    let asks = before.iter().enumerate().any(|(n, word)| {
        program(word) == "command"
            && before[n + 1..]
                .iter()
                .take_while(|option| option.starts_with('-'))
                .any(|option| option.contains(['v', 'V']))
    });
    if asks || adds_arguments(words) {
        return false;
    }
    let Some((word, args)) = rest.split_first() else {
        return is_sudo_shell(words, program);
    };
    if matches!(word.as_str(), "$SHELL" | "${SHELL}") || word.starts_with("${SHELL:-") {
        return waits_for_text(args);
    }
    match program(word).as_str() {
        "wsl" => wsl_waits(args),
        "su" => su_waits(args),
        "cmd" => super::cmd::stays_open(args),
        "pwsh" | "powershell" => super::powershell::stays_open(args),
        // For the other shells `-v` prints what they run.
        "fish" if args.iter().any(|arg| arg == "-v") => false,
        name => SHELLS.contains(&name) && waits_for_text(args),
    }
}

/// Whether a shell with these arguments has nothing to run but its input.
fn waits_for_text(args: &[String]) -> bool {
    let options = shell_options(args);
    let answers = args[..options.end].iter().any(|option| {
        matches!(option.as_str(), "--version" | "--help") || option.starts_with("--command=")
    });
    !answers
        && !options.script
        && (options.input
            || args
                .get(options.end)
                .is_none_or(|word| STDIN_FILES.contains(&word.as_str())))
}

/// `wsl` opens the shell of its Linux when no command follows its options. Its other options
/// manage the installed systems.
fn wsl_waits(args: &[String]) -> bool {
    let mut i = 0;
    while let Some(arg) = args.get(i) {
        match arg.as_str() {
            "-d" | "--distribution" | "--distribution-id" | "-u" | "--user" | "--cd"
            | "--shell-type" => i += 2,
            "--system" | "~" => i += 1,
            "-e" | "--exec" | "--" => return waits(&args[i + 1..]),
            option if option.starts_with('-') => return false,
            _ => return waits(&args[i..]),
        }
    }
    true
}

/// `su` opens a shell of the account it names, `root` when none, unless it is given a command, or
/// a script after the account.
fn su_waits(args: &[String]) -> bool {
    let named = args.iter().filter(|arg| !arg.starts_with('-')).count();
    named <= 1
        && !args.iter().any(|arg| {
            arg == "-c"
                || ["--command", "--session-command", "--version", "--help"]
                    .iter()
                    .any(|option| arg.starts_with(option))
        })
}

/// `sudo -s` and `sudo -i` with no command after them.
fn is_sudo_shell(words: &[String], name_of: Names) -> bool {
    index(words, name_of) == words.len()
        && words.iter().any(|w| name_of(w) == "sudo")
        && words.iter().any(|w| matches!(w.as_str(), "-s" | "-i"))
}

/// Whether the shell works out the word and may get options or nothing: `$OPTS`, `"$@"`. A path
/// after the unknown part names a file, `$ROOT/check.sh`.
fn may_hold_options(word: &str) -> bool {
    let known = word.rfind([')', '}', '`']).map_or(0, |end| end + 1);
    word.starts_with(['$', '`']) && !word[known..].contains('/')
}

fn shell_script<T: AsRef<str>>(args: &[T]) -> Option<&str> {
    match shell_source(args) {
        Source::Script(text) => Some(text),
        _ => None,
    }
}

fn remote_script(args: &[String]) -> String {
    let mut i = 0;
    while let Some(option) = args.get(i).filter(|w| w.starts_with('-')) {
        i += 1 + usize::from(
            option.len() == 2 && b"bcDEeFIiJLlmOopQRSWw".contains(&option.as_bytes()[1]),
        );
    }
    args.get(i + 1..).unwrap_or_default().join(" ")
}

/// Whether the command runs what reaches its standard input as code, such as `bash <<X`. A shell
/// that runs a file, `bash script.sh`, only hands it on.
pub(super) fn reads_stdin(words: &[String], name_of: Names) -> bool {
    let i = index(words, name_of);
    let shells = shell_positions(words, i, name_of);
    if words.get(i).is_some_and(|w| is_container(&name_of(w))) {
        // The image or the pod may stand between the shell and its words, and looks like a file.
        return shells
            .iter()
            .any(|&shell| shell_script(&words[shell + 1..]).is_none());
    }
    if !shells.is_empty() {
        return shells
            .iter()
            .any(|&shell| matches!(shell_source(&words[shell + 1..]), Source::Input));
    }
    if words.get(i).is_some_and(|w| name_of(w) == "ssh") {
        let remote = remote_script(&words[i + 1..]);
        let args: Vec<_> = remote.split_whitespace().collect();
        return args.is_empty()
            || (is_shell(args[0], name_of) && matches!(shell_source(&args[1..]), Source::Input));
    }
    is_sudo_shell(words, name_of)
}

#[derive(PartialEq, Eq)]
pub(super) enum Embedded<'a> {
    Script(String),
    Command(&'a [String]),
    /// The commands `pwsh` or `powershell` runs, or why they cannot be read.
    PowerShell(Result<String, &'static str>),
    /// The command line `cmd /c` runs, or why it cannot be read.
    Cmd(Result<String, &'static str>),
}

/// A Windows switch without its `/`, `-` or Git Bash's `//`.
fn switch(word: &str) -> Option<&str> {
    word.strip_prefix("//")
        .or_else(|| word.strip_prefix('/'))
        .or_else(|| word.strip_prefix('-'))
}

/// The command lines `forfiles /c` runs, with its `0xHH` character codes undone: `0x70ush` runs
/// `push`. The value may follow the switch or be joined to it. Without `/c` it runs
/// `cmd /c echo @file`.
fn forfiles_commands(args: &[String]) -> impl Iterator<Item = String> + '_ {
    args.iter().enumerate().filter_map(|(i, word)| {
        let option = switch(word)?;
        let (letter, joined) = option.split_at(option.chars().next()?.len_utf8());
        if !letter.eq_ignore_ascii_case("c") {
            return None;
        }
        let line = if joined.is_empty() {
            args.get(i + 1)?.as_str()
        } else {
            joined
        };
        Some(character_codes(line))
    })
}

/// `0xHH` replaced by the character it codes, as `forfiles` does before it runs a command line.
fn character_codes(line: &str) -> String {
    let mut result = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(at) = rest
        .as_bytes()
        .windows(2)
        .position(|pair| pair[0] == b'0' && pair[1].eq_ignore_ascii_case(&b'x'))
    {
        result.push_str(&rest[..at]);
        let code = rest
            .get(at + 2..at + 4)
            .filter(|digits| digits.bytes().all(|b| b.is_ascii_hexdigit()))
            .and_then(|digits| u8::from_str_radix(digits, 16).ok());
        if let Some(code) = code {
            result.push(char::from(code));
            rest = &rest[at + 4..];
        } else {
            result.push_str(&rest[at..at + 2]);
            rest = &rest[at + 2..];
        }
    }
    result.push_str(rest);
    result
}

/// The string `env -S` splits into a command, in every spelling `env` accepts: `-S <text>`,
/// `-S<text>`, `-iS <text>`, `--split-string <text>` and `--split-string=<text>`.
fn split_string(words: &[String], position: usize) -> Option<String> {
    let word = &words[position];
    let next = || words.get(position + 1).cloned();
    if word == "--split-string" {
        return next();
    }
    if let Some(value) = word.strip_prefix("--split-string=") {
        return Some(value.to_owned());
    }
    let flags = word
        .strip_prefix('-')
        .filter(|flags| !flags.starts_with('-'))?;
    for (at, flag) in flags.char_indices() {
        match flag {
            'S' => {
                let value = &flags[at + 1..];
                return if value.is_empty() {
                    next()
                } else {
                    Some(value.to_owned())
                };
            }
            // The rest of the word is this option's value.
            'u' | 'C' | 'P' | 'L' | 'U' => return None,
            _ => {}
        }
    }
    None
}

/// The scripts and commands a command runs inside itself, its programs named as `name_of` reads
/// them.
pub(super) fn embedded(words: &[String], name_of: Names) -> Vec<Embedded<'_>> {
    let mut result = Vec::new();
    let i = index(words, name_of);
    let mut has_env = false;
    for (position, word) in words[..i].iter().enumerate() {
        has_env |= name_of(word) == "env";
        if has_env && let Some(value) = split_string(words, position) {
            result.push(Embedded::Script(value));
        }
    }
    let Some(name) = words.get(i).map(|w| name_of(w)) else {
        return result;
    };
    let rest = &words[i + 1..];
    if is_container(&name) {
        result.extend(container_commands(words, i));
    }
    let shells = shell_positions(words, i, name_of);
    if !shells.is_empty() {
        result.extend(
            shells
                .iter()
                .filter_map(|&shell| shell_script(&words[shell + 1..]))
                .map(|script| Embedded::Script(script.to_owned())),
        );
        return result;
    }
    match name.as_str() {
        "pwsh" | "powershell" => {
            if let Some(script) = super::powershell::launched_script(rest) {
                result.push(Embedded::PowerShell(script));
            }
        }
        "cmd" => result.push(Embedded::Cmd(super::cmd::launched_script(rest))),
        // Windows' own `find -exec` and `sudo`: each runs a command line, which is read as `cmd`
        // reads one.
        "forfiles" => result.extend(forfiles_commands(rest).map(|line| Embedded::Cmd(Ok(line)))),
        "runas" => {
            if let Some(line) = rest.iter().find(|word| switch(word).is_none()) {
                result.push(Embedded::Cmd(Ok(line.clone())));
            }
        }
        "eval" => result.push(Embedded::Script(rest.join(" "))),
        "ssh" => result.push(Embedded::Script(remote_script(rest))),
        "watch" => {
            let mut pos = 0;
            while let Some(option) = rest.get(pos).filter(|w| w.starts_with('-')) {
                pos += 1 + usize::from(matches!(
                    option.as_str(),
                    "-n" | "--interval" | "-q" | "--equexit"
                ));
            }
            if let Some(script) = rest.get(pos..) {
                result.push(Embedded::Script(script.join(" ")));
            }
        }
        "parallel" => {
            if let Some(template) = parallel_template(rest) {
                result.push(Embedded::Script(template));
            }
        }
        "git" => {
            let pos = git_subcommand(rest);
            if let [subcommand, operation, args @ ..] = &rest[pos..] {
                if subcommand == "submodule" && operation == "foreach" {
                    let script = args
                        .iter()
                        .map(String::as_str)
                        .filter(|w| !matches!(*w, "--recursive" | "-q" | "--quiet"))
                        .collect::<Vec<_>>()
                        .join(" ");
                    result.push(Embedded::Script(script));
                } else if subcommand == "bisect" && operation == "run" {
                    result.push(Embedded::Command(args));
                }
            }
        }
        "find" => {
            for (j, word) in rest.iter().enumerate() {
                if !matches!(word.as_str(), "-exec" | "-execdir" | "-ok" | "-okdir") {
                    continue;
                }
                if rest.get(j + 1).is_some_and(|w| is_shell(w, name_of)) {
                    if let Some(script) = shell_script(&rest[j + 2..]) {
                        result.push(Embedded::Script(script.to_owned()));
                    }
                } else {
                    // A program run directly, up to the `;` or `+` that ends its words.
                    let end = rest[j + 1..]
                        .iter()
                        .position(|w| matches!(w.as_str(), ";" | "+"))
                        .map_or(rest.len(), |k| j + 1 + k);
                    if end > j + 1 {
                        result.push(Embedded::Command(&rest[j + 1..end]));
                    }
                }
            }
        }
        name if may_start_its_words(name, rest) => result.extend(started_push(rest, name_of)),
        _ => {}
    }
    result
}
