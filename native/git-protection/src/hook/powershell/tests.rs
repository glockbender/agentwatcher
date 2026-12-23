use super::*;
use crate::hook::{Shells, readings, shells};
use serde_json::{Value, json};
use std::time::Duration;

fn soon() -> Instant {
    Instant::now() + Duration::from_secs(5)
}

fn parsed(text: &str) -> Parsed {
    let mut parsed = Parsed::new(text);
    read_into(text, &mut parsed, 0, 0, true, false, soon()).unwrap();
    parsed
}

fn refused(text: &str) -> bool {
    let parsed = parsed(text);
    parsed.unclear.is_some() && parsed.push_words
}

fn words(parsed: &Parsed) -> Vec<Vec<String>> {
    parsed.commands.iter().map(|c| c.words.clone()).collect()
}

fn element_json(element: &Element) -> Vec<Value> {
    match element {
        Element::Text(value) => vec![json!(["text", value])],
        Element::Parameter { text, .. } => vec![json!(["parameter", text])],
        Element::Dynamic { .. } => vec![json!(["dynamic"])],
        Element::StopParsing(source) => {
            let rest = source.trim_start_matches("--%").trim_start();
            let mut list = vec![json!(["text", "--%"])];
            if !rest.is_empty() {
                list.push(json!(["text", rest]));
            }
            list
        }
    }
}

/// What PowerShell 5.1's own parser makes of every input in the fixture, measured on Windows
/// 10.0.22621, and what this reader makes of it, command by command and element by element.
/// An input PowerShell cannot parse does not run; it is read only to see that nothing breaks.
#[test]
fn the_reader_finds_what_powershell_finds() {
    let rows: Vec<(String, bool, Value)> = serde_json::from_str(include_str!(
        "../../../tests/fixtures/powershell-reading.json"
    ))
    .unwrap();
    let mut failures = Vec::new();
    let mut compared = 0;
    for (input, errors, expected) in rows {
        let reading = read(&input, soon()).unwrap();
        if errors {
            continue;
        }
        compared += 1;
        let mut found: Vec<_> = reading.found.iter().collect();
        found.sort_by_key(|f| f.start);
        let got: Vec<Value> = found
            .iter()
            .map(|f| {
                let elements: Vec<Value> = f.elements.iter().flat_map(element_json).collect();
                json!([format!("{:?}", f.operator), elements])
            })
            .collect();
        if Value::Array(got.clone()) != expected {
            failures.push(format!(
                "{input:?}\n  PowerShell: {expected}\n  reader:     {}",
                Value::Array(got)
            ));
        }
    }
    assert!(compared > 400, "only {compared} inputs compared");
    assert!(
        failures.is_empty(),
        "{}\n{} of {compared} differ",
        failures.join("\n"),
        failures.len()
    );
}

/// Each case of the POSIX decisions that PowerShell reads as the same commands gets the same
/// decision, since the policy sees the same words. The rest are listed with what differs.
#[test]
fn posix_cases_read_the_same_in_powershell() {
    let rows: Vec<(String, String, String)> =
        serde_json::from_str(include_str!("../../../tests/fixtures/guard-decisions.json")).unwrap();
    let mut differ = Vec::new();
    for (i, (_, command, _)) in rows.iter().enumerate() {
        let command = command
            .replace("{feat}", "/r/feat")
            .replace("{main}", "/r/main");
        let posix = shell::parse(&command, soon()).unwrap();
        let ps = parsed(&command);
        let same = ps.unclear.is_none()
            && words(&posix) == words(&ps)
            && posix.total == ps.total
            && posix
                .commands
                .iter()
                .zip(&ps.commands)
                .all(|(a, b)| a.exact == b.exact && (a.scope == 0) == (b.scope == 0));
        if !same {
            differ.push(i);
        }
    }
    let mut expected = PAIRED_EXCEPTIONS.to_vec();
    expected.sort_unstable();
    assert_eq!(differ, expected, "cases PowerShell reads differently");
    assert_eq!(rows.len() - differ.len(), 133);
}

/// The POSIX cases PowerShell reads differently, by index in `guard-decisions.json`.
const PAIRED_EXCEPTIONS: &[usize] = &[
    // A heredoc: PowerShell has no `<<`, and an input with `<` does not run.
    3, 66, 67, 75, 76, 119, 120, 139,
    // `\;` ends the command in PowerShell, and `-exec` starts the next one.
    73, 74,
    // A double quote inside an argument, which 5.1 loses on the way to the program.
    77,  // `$(…)` is known only when it runs; POSIX keeps its text.
    102, // `if … fi`, `{ …; }`, `!` and `for … done` are POSIX grammar.
    121, 122, 123, 124, 125, 126,
    // `( … )` is a subshell in POSIX and the same runspace in PowerShell: a `cd` there is
    // unclear.
    127, 129,
    // A folder named through a variable, a substitution or `-`: `D=…` is a command name in
    // PowerShell, and its `cd -` and `$(…)` mean other things.
    152, 153, 154, 155, 156, 158, 159, 160,
    // A bare `cd` goes home in POSIX and stays in Windows PowerShell 5.1.
    161,
];

#[test]
fn hidden_pushes_are_refused() {
    for text in [
        // A program or subcommand known only when it runs.
        "& $git push --force origin main",
        "& (Get-Command git) push --force origin main",
        "$s = 'push'; git $s --force origin main",
        "$a = 'push', '-f'; git @a",
        "git push,--force origin main",
        // Code PowerShell runs from text.
        "Invoke-Expression $command; # push",
        "iex ([Text.Encoding]::UTF8.GetString($b)) # push",
        "[scriptblock]::Create('git push --force').Invoke()",
        "$ExecutionContext.InvokeCommand.InvokeScript('git push --force')",
        "Start-Process git -ArgumentList 'push','--force'",
        "Set-Alias g git; g push --force origin main",
        "wsl git push --force origin main",
        "git push --% --force origin main",
        "powershell -EncodedCommand !!! # push",
        "pwsh -WorkingDirectory C:/other -c 'git push'",
        "$s = 'git push -f'; pwsh -c $s",
        "$s = 'git push -f'; cmd /c $s",
        // Scripts a started shell reads from where the hook cannot see them.
        "powershell -NoProfile '-x;git push --force origin main'",
        "echo 'git push -f origin main' | powershell -Command -",
        "Get-Content x.ps1 | powershell -File -",
        "Get-Content x.txt | powershell",
        "echo git push --force origin main | cmd",
        "Get-Content x.txt | cmd /d",
        "powershell -EncodedCommand !!!",
        // Joined spellings.
        "git pu$()sh --force origin main",
        "& git ('pu' + 'sh') -f origin main",
        // Folders the hook cannot follow.
        "pushd C:/other; git push; popd",
        "cd $env:REPO; git push",
        "if ($true) { cd C:/other }; git push",
        "cd ~; git push",
        "cmd /c \"cd /d %REPO% && git push\"",
        // Git's own variables.
        "$env:GIT_DIR = 'C:/other/.git'; git push",
        "${env:GIT_CONFIG_PARAMETERS} = \"'push.default=current'\"; git push",
        "Set-Item -Path Env:\\GIT_DIR -Value C:/other/.git; git push",
        // The escapes the readers undo, and a push only the decoded script names.
        "& $g pu''sh",
        "& $g pu`sh",
        "& $g pu^sh",
        "& $g PUSH",
        "powershell -EncodedCommand JgAgACQAZwAgAHAAdQBzAGgA",
    ] {
        assert!(refused(text), "{text:?} was not refused");
    }
}

/// Each thing a reading cannot follow, alone in an input, with the reason it gives.
#[test]
fn each_unclear_reading_names_its_reason() {
    let folder = "a folder change the hook cannot follow";
    for (text, reason) in [
        ("[Console]::WriteLine('x')", "a method call"),
        ("git push 'abc", "a string that does not end"),
        ("gi\"t push", "a string that does not end"),
        ("git x \"`e\"", "an escape PowerShell 7 reads differently"),
        (
            "git x @'abc\n'@",
            "a here-string with text after its opening",
        ),
        ("git x a`", "a backtick at the end"),
        ("git push < x", "an input redirection"),
        ("cd -; git push", folder),
        ("cd C:/re[p]o; git push", folder),
        ("cd HKLM:/x; git push", folder),
        ("cd D:x; git push", folder),
        ("Set-Location -P C:/x; git push", folder),
        (
            "iex 'cd C:/x'; git push",
            "a folder change inside Invoke-Expression",
        ),
        (
            "env cd C:/x; git push",
            "a folder change through another program",
        ),
        (
            "pwsh -c $script",
            "PowerShell started with an argument known only when it runs",
        ),
        (
            "pwsh -NoProfile $script",
            "PowerShell started with an argument known only when it runs",
        ),
        ("cmd /c $s", "a cmd command line known only when it runs"),
        (
            "pwsh -WorkingDirectory C:/other -c 'git push'",
            "PowerShell started in another folder",
        ),
        ("cmd /c \"(cd C:/x) & git push\"", folder),
        ("cmd /c \"(cd /d C:/x) & git push\"", folder),
        ("cmd /c \"cd /d C:/re*o & git push\"", folder),
        ("cmd /c \"cd C:/x & git push\"", folder),
        (
            "cmd /c git !p! -f",
            "a Git command whose subcommand is known only when it runs",
        ),
        ("cmd /c \"%g% push\"", "a program named only when it runs"),
        (
            "cmd /c \"call git push\"",
            "a cmd construct the hook does not follow",
        ),
        (
            "cmd /c \"popd & git push\"",
            "a return to an earlier folder",
        ),
        ("cd..; git push", folder),
        ("cd\\; git push", folder),
        ("D:; git push", folder),
        ("cmd /c \"cd.. && git push\"", folder),
        ("cmd /c \"cd\\other && git push\"", folder),
        ("cmd /c \"D: & git push\"", folder),
        (
            "New-Item alias:zz -Value git; zz push -f origin feat",
            "an alias or a function made through its drive",
        ),
        (
            "New-Item -Path Env: -Name GIT_DIR -Value C:/other/.git; git push origin HEAD",
            "a Git variable set from PowerShell",
        ),
        (
            "function f { git push origin HEAD }; git checkout main; f",
            "a branch change in a block that runs later or more than once",
        ),
        (
            "foreach ($i in 1, 2) { git push origin HEAD; git checkout main }",
            "a branch change in a block that runs later or more than once",
        ),
        (
            "1, 2 | ForEach-Object { git push origin HEAD; git switch main }",
            "a branch change in a block that runs later or more than once",
        ),
        (
            "powershell -NoProfile '-x;git push'",
            "PowerShell started with an option the hook does not know",
        ),
        (
            "echo 'git push' | powershell -Command -",
            "PowerShell reading its commands from its input",
        ),
        (
            "echo git push | cmd",
            "cmd reading its commands from its input",
        ),
        (
            "cmd /c \"env cd C:/x & git push\"",
            "a folder change through another program",
        ),
    ] {
        assert_eq!(parsed(text).unclear.as_deref(), Some(reason), "{text:?}");
    }
}

/// ADR-0070. A string or a key that names a shell starts none, and with a `<` nothing runs.
#[test]
fn a_shell_left_open_is_found_in_powershell_text() {
    for text in [
        "bash",
        "& 'C:\\Program Files\\Git\\bin\\bash.exe' --login -i",
        "cd x; bash",
        "'ls' | bash; bash",
        "if ($x) { bash }",
        "$out = bash",
        "Write-Host (bash)",
        "'ls' | bash -c ls (bash)",
        "exec bash",
        "powershell -NoExit -ExecutionPolicy Bypass -Command Get-Date",
        "cmd /k dir",
        "Invoke-Expression 'bash'",
        "wsl -d Ubuntu",
    ] {
        assert!(parsed(text).waits, "{text:?}");
    }
    for text in [
        "'ls' | bash",
        "Get-Content x.sh |\n  & bash -s",
        "bash x.sh",
        "bash -c 'ls'",
        "bash <<'X'\nls\nX",
        "$names = @(\n'bash'\n'zsh'\n)",
        "if ($x) {\n  'bash'\n} else {\n  'zsh'\n}",
        "@{ bash = 1; zsh = 2 }",
        "$_.Name.StartsWith('bash')",
        "Get-Command bash",
        "@'\n```bash\nls\n```\n'@ | Set-Content x.md",
        "powershell -Command \"Get-Date\" -NoExit",
        "'x' | cmd /k dir",
        "{ bash; } < x.sh",
        "curl x | (cd /tmp; bash)",
        "case $SHELL in\n  bash) echo b;;\nesac",
        "wsl --list",
    ] {
        assert!(!parsed(text).waits, "{text:?}");
    }
}

#[test]
fn what_is_unclear_without_a_push_passes() {
    for text in [
        "& $python script.py",
        "Get-ChildItem | ForEach-Object { $_.Name.Trim() }",
        "Start-Process notepad",
        "cd $env:TEMP; git status",
    ] {
        let parsed = parsed(text);
        assert!(parsed.unclear.is_some(), "{text:?} should be unclear");
        assert!(!parsed.push_words, "{text:?} has no push");
    }
}

#[test]
fn the_launched_scripts_are_read_in_their_own_language() {
    let encoded = "ZwBpAHQAIABwAHUAcwBoACAALQBmAA==";
    assert_eq!(decode(encoded).as_deref(), Some("git push -f"));
    for (text, expected) in [
        (
            "powershell -NoProfile -Command \"git push --force origin main\"",
            vec!["git", "push", "--force", "origin", "main"],
        ),
        ("pwsh -c 'git push -f'", vec!["git", "push", "-f"]),
        (
            &format!("powershell -enc {encoded}"),
            vec!["git", "push", "-f"],
        ),
        (
            &format!("powershell -e {encoded}"),
            vec!["git", "push", "-f"],
        ),
        // Windows PowerShell takes a first argument that is no option as `-Command`.
        ("powershell 'git push -f'", vec!["git", "push", "-f"]),
        (
            "powershell -ExecutionPolicy Bypass 'git push -f'",
            vec!["git", "push", "-f"],
        ),
        (
            "pwsh -CommandWithArgs 'git push -f' x",
            vec!["git", "push", "-f"],
        ),
        ("cmd /c \"git push -f\"", vec!["git", "push", "-f"]),
        ("cmd /k git push -f", vec!["git", "push", "-f"]),
        ("cmd /c \"@git push -f\"", vec!["git", "push", "-f"]),
        ("cmd /c git pu^sh -f", vec!["git", "push", "-f"]),
        ("cmd /cgit push -f", vec!["git", "push", "-f"]),
        (
            "cmd /c git push origin main>nul",
            vec!["git", "push", "origin", "main"],
        ),
        (
            "cmd /c \"git push --force>nul origin feat 2>&1\"",
            vec!["git", "push", "--force", "origin", "feat"],
        ),
        (
            "cmd /c \"git push origin feat 2>&1 --force\"",
            vec!["git", "push", "origin", "feat", "--force"],
        ),
        (
            "powershell -EncodedCommand 'ZwBpAHQA IABwAHUAcwBoACAALQBmAA=='",
            vec!["git", "push", "-f"],
        ),
        (
            "Microsoft.PowerShell.Utility\\Invoke-Expression 'git push -f origin feat'",
            vec!["git", "push", "-f", "origin", "feat"],
        ),
        ("bash -c 'git push -f'", vec!["git", "push", "-f"]),
        ("Invoke-Expression 'git push -f'", vec!["git", "push", "-f"]),
        ("Start-Job { git push -f }", vec!["git", "push", "-f"]),
        ("& { git push -f }", vec!["git", "push", "-f"]),
    ] {
        let parsed = parsed(text);
        assert_eq!(words(&parsed), std::slice::from_ref(&expected), "{text:?}");
        assert_eq!(parsed.unclear, None, "{text:?}");
    }
    let piped = parsed("cmd /c \"echo x | git push -f\"");
    assert_eq!(words(&piped), [vec!["git", "push", "-f"]]);
    // A script file is not read, and starting one is nothing unclear.
    assert_eq!(parsed("pwsh -File build.ps1 push").unclear, None);
    // From a POSIX shell as well, and a `cd` there stays in the program it runs in.
    let posix = shell::parse(
        "pwsh -c 'cd C:/x; git push'; cmd //c git push -f; cmd //c '\"git push\"'",
        soon(),
    )
    .unwrap();
    assert_eq!(
        words(&posix),
        [
            vec!["cd", "C:/x"],
            vec!["git", "push"],
            vec!["git", "push", "-f"],
            vec!["git", "push"]
        ]
    );
    assert_ne!(posix.commands[1].scope, 0);
    let cmd = parsed("cmd /c \"cd /d C:/x\"; git push");
    assert_eq!(words(&cmd), [vec!["cd", "C:/x"], vec!["git", "push"]]);
    assert_eq!(cmd.unclear, None);
    assert_ne!(cmd.commands[0].scope, 0);
    assert_eq!(cmd.commands[1].scope, 0);
}

#[test]
fn a_folder_change_moves_the_commands_after_it() {
    for text in [
        "cd C:/repo; git push",
        "Set-Location -Path C:/repo; git push",
        "sl -LiteralPath 'C:/repo'\ngit push",
        "CD C:/repo; git push",
        "Push-Location C:/repo; git push",
        "Microsoft.PowerShell.Management\\Set-Location C:/repo; git push",
    ] {
        let parsed = parsed(text);
        assert!(parsed.unclear.is_none(), "{text:?}: {:?}", parsed.unclear);
        assert_eq!(
            words(&parsed),
            [vec!["cd", "C:/repo"], vec!["git", "push"]],
            "{text:?}"
        );
    }
}

/// Windows PowerShell 5.1 hands a program a changed argument for these, so their word is one
/// the policy cannot read as a ref (measured on Windows 10.0.22621).
#[test]
fn arguments_powershell_changes_on_the_way_are_not_read_as_written() {
    for text in [
        "git push origin '' main",
        "git push origin 'ma\"in' 'x y'",
        "git push origin \"a b\\\" c",
        "git push -C:x origin main",
        "git push origin 0x10",
        "git push origin 0xAB",
    ] {
        let parsed = parsed(text);
        assert!(
            parsed.commands[0].words.iter().any(|w| w == DYNAMIC),
            "{text:?}: {:?}",
            parsed.commands[0].words
        );
    }
}

#[test]
fn checkout_is_followed_only_when_git_is_named_exactly_at_the_top() {
    let exact = |text: &str| {
        parsed(text)
            .commands
            .iter()
            .map(|c| c.exact)
            .collect::<Vec<_>>()
    };
    assert_eq!(exact("git checkout main; git push"), [true, true]);
    assert_eq!(exact("& 'git' checkout main"), [true]);
    assert_eq!(exact("GIT checkout main"), [true]);
    assert_eq!(exact("if ($x) { git checkout main }"), [false]);
    assert_eq!(exact("$null = (git checkout main)"), [false]);
    assert_eq!(exact(". git checkout main"), [false]);
    assert_eq!(exact("if ($x) { iex 'git checkout main' }"), [false]);
    assert_eq!(exact("cmd /c git checkout main"), [true]);
    assert_eq!(exact("cmd /c \"(git checkout main)\""), [false]);
}

/// A `$` that starts no variable is a character, and the reading goes on past it. PowerShell
/// runs the push in each (measured on Windows 10.0.22621).
#[test]
fn a_lone_dollar_does_not_stop_the_reading() {
    for text in [
        "$ ; git push --force origin main",
        "$a = $; git push --force origin main",
        "if ($) {}; git push --force origin main",
        "@{a=$}; git push --force origin main",
        "$x.$; git push --force origin main",
    ] {
        let parsed = parsed(text);
        assert_eq!(parsed.unclear, None, "{text:?}");
        assert!(
            words(&parsed).contains(
                &vec!["git", "push", "--force", "origin", "main"]
                    .into_iter()
                    .map(String::from)
                    .collect()
            ),
            "{text:?}: {:?}",
            words(&parsed)
        );
    }
    assert!(parsed("$").commands.is_empty());
}

/// A command inside another command's argument runs first.
#[test]
fn commands_are_in_the_order_they_run() {
    assert_eq!(
        words(&parsed("git push origin $(git checkout main)")),
        [
            vec!["git", "checkout", "main"],
            vec!["git", "push", "origin", DYNAMIC]
        ]
    );
}

/// The policy turns an unclear reading into a risk only when the input mentions a push, and
/// a verdict from the second reading adds what the first did not say.
#[test]
fn an_unclear_reading_is_refused_when_it_mentions_a_push() {
    let check = |text: &str| {
        crate::hook::policy::check(
            parsed(text),
            false,
            std::path::Path::new("."),
            std::path::Path::new("."),
            &crate::levels::BranchTypes::default(),
            &crate::process::Cancellation::new(),
            soon(),
        )
        .unwrap()
        .risks
    };
    assert_eq!(
        check("& $tool push"),
        ["the hook cannot read this command for certain: a program named only when it runs"]
    );
    assert!(check("& $tool status").is_empty());
    let mut verdict = crate::hook::policy::Verdict {
        risks: vec!["a".into()],
        forbidden: vec![],
    };
    verdict.merge(crate::hook::policy::Verdict {
        risks: vec!["a".into(), "b".into()],
        forbidden: vec!["c".into()],
    });
    assert_eq!(verdict.risks, ["a", "b"]);
    assert_eq!(verdict.forbidden, ["c"]);
}

/// The push in `text`: whether a command the policy does not read ran before it, and whether
/// a program fills in what it runs (`shell::Command`).
fn marks(parsed: &Parsed, text: &str) -> (bool, bool) {
    let push = parsed
        .commands
        .iter()
        .find(|c| c.words.iter().any(|w| w == "push"))
        .unwrap_or_else(|| panic!("no push in {text}"));
    (push.after_unread, push.filled)
}

/// As in the POSIX reading, a push after a command the policy does not read, or after a write
/// that may reach Git's own files, may go from another branch; one in a block handed to a
/// command gets what that command gives it, or runs where it decides.
#[test]
fn a_push_after_unread_commands_or_in_a_handed_block_is_marked() {
    for (text, after_unread, filled) in [
        ("git push", false, false),
        ("make; git push", true, false),
        ("./switch.ps1; git push origin HEAD", true, false),
        (
            "Set-Content .git/HEAD 'ref: refs/heads/main'; git push",
            true,
            false,
        ),
        ("'ref: refs/heads/main' > .git/HEAD; git push", true, false),
        ("echo x > .git\\HEAD; git push", true, false),
        ("echo x >> $log; git push", true, false),
        ("foreach ($b in 'x') { git push }; make", true, false),
        ("Write-Host done; git push", false, false),
        ("git fetch; cat x > out.txt; git push", false, false),
        ("npm test 2>&1 > $null; git push", true, false),
        ("echo x > $null; Start-Sleep 1; git push", false, false),
        ("& { git push }", false, false),
        // The command a block is handed to is one the policy does not read, and the block may
        // run after it, so these are both.
        ("1..2 | ForEach-Object { git push origin HEAD }", true, true),
        ("Invoke-Command -ComputerName s { git push }", true, true),
        ("Start-Job { git push } | Wait-Job", true, true),
        ("Start-Job { Set-Location x; git push }", true, true),
    ] {
        assert_eq!(marks(&parsed(text), text), (after_unread, filled), "{text}");
    }
}

/// The marks cross from one reader to another: a launcher in a POSIX shell fills in what the
/// PowerShell or `cmd` it starts runs, and `cmd` counts what it does not read.
#[test]
fn the_marks_cross_between_the_readers() {
    for (text, after_unread, filled) in [
        ("xargs pwsh -c 'git push'", false, true),
        ("xargs cmd /c \"git push\"", false, true),
        ("pwsh -c 'git push'", false, false),
        ("cmd /c \"make & git push\"", true, false),
        ("cmd /c \"echo x > .git\\HEAD & git push\"", true, false),
        ("cmd /c \"> .git\\HEAD & git push\"", true, false),
        ("cmd /c \"echo x > nul & type x & git push\"", false, false),
    ] {
        let parsed = shell::parse(text, soon()).unwrap();
        assert_eq!(marks(&parsed, text), (after_unread, filled), "{text}");
    }
    // PowerShell hands `cmd` the line as written.
    let text = "cmd /c 'make & git push'";
    assert_eq!(marks(&parsed(text), text), (true, false));
}

#[test]
fn the_shell_follows_the_tool_and_the_system() {
    let payload = |tool: Option<&str>| {
        let mut map = serde_json::Map::new();
        if let Some(tool) = tool {
            map.insert("tool_name".into(), tool.into());
        }
        map
    };
    for (tool, host, windows, expected) in [
        (Some("PowerShell"), None, false, Shells::PowerShell),
        (Some("PowerShell"), Some("codex"), true, Shells::PowerShell),
        (Some("Bash"), Some("claude"), true, Shells::Posix),
        (Some("Bash"), None, true, Shells::Posix),
        (Some("Bash"), Some("codex"), true, Shells::Both),
        (Some("Bash"), Some("codex"), false, Shells::Posix),
        (None, None, true, Shells::Both),
        (Some("exec_command"), Some("codex"), true, Shells::Both),
        (None, None, false, Shells::Posix),
    ] {
        assert_eq!(
            shells(&payload(tool), host, windows),
            expected,
            "{tool:?} {host:?} {windows}"
        );
    }
    assert_eq!(readings(Shells::Both), [Shells::Posix, Shells::PowerShell]);
    assert_eq!(readings(Shells::PowerShell), [Shells::PowerShell]);
}
