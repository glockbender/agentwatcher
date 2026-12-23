# Agent Watch development guide

## Architecture invariants

- `AgentWatchApp` owns macOS lifecycle and presentation only.
- `AgentWatchCore` holds deterministic domain state and must not import AppKit. It reads the file
  system only where the file system is the subject — finding an agent's file among file names.
- Lifecycle facts are deterministic; LLM output must never become the source of session state.
- Monitoring failures are fail-open and must not block an agent.
- Avoid polling while there are no active sessions.
- `AgentWatchLookup` and `native/lookup` ask the machine and answer; they send nothing.
  `native/sender` builds a request — asking `native/lookup` about processes and reading the
  agent's own files by the core's rules — and sends it, as `AgentWatchIngress` sends the app's own
  reveal request. No lookup sends, and no sender keeps a lookup of its own beside those.
- `native/core` holds the logic macOS and Windows share (ADR-0030). Its library names no operating
  system, opens no file or socket, reads no clock and never panics; Clippy holds it to that — see
  "Rust packages".

## Required checks

Two gates, both installed by `task setup`:

- **commit** — `task verify`: format, the document checks, tests, debug and release builds, app
  bundle. Does not cover `ide-plugin/`.
- **push** — `task verify-all`: the above plus the IDE plugin (`task plugin-check`) and the
  network probe of the published release (`task probe-update`). The plugin is skipped where no
  JetBrains IDE is installed. A tag or a deletion is pushed without the gate.

"Format" covers Rust too: `task lint` runs `task lint-rust`, which needs two components of the
pinned toolchain — `rustup component add --toolchain 1.98.1 clippy rustfmt`.

**On Windows** there is no `task` and no Swift. `scripts/devtool setup`, run in Git Bash, installs
the same hooks, and both gates run the list in `native/devtool/src/gates.rs` instead: the
formatting of all nine packages, Clippy on `core`, `sender`, `lookup`, `windows-app`,
`windows-shell` and `git-protection`, the tests of `core`, `sender`, `lookup`, `windows-app`, `windows-shell`, `devtool`
and `git-protection` (with its fixture
invocation), and the three document checks. The
push gate adds nothing there: the plugin check needs a JetBrains IDE 2026.1 and the release probe
is Unix only. Git runs the gates in Git Bash, so Cargo has to link there. Where it cannot find the
C runtime on its own, commit from a Developer prompt (`vcvars64.bat`): `scripts/devtool` then
names the Visual Studio linker, because Git Bash puts its own `link` first on `PATH`.

Both gates check the working tree and refuse to run when it is not exactly what goes out: a commit
with unstaged or untracked files beside it, a push with uncommitted changes, or a push of a branch
that is not checked out. They run `task` without the `GIT_DIR` and `GIT_INDEX_FILE` Git hands a
hook in a linked worktree: SwiftPM would read its package tags from this repository instead.

The IDE plugin needs nothing installed: its Gradle wrapper fetches Gradle and a JDK. It compiles
against GoLand or IntelliJ IDEA 2026.1 or newer from this machine, or downloads one when none is
here (`task plugin-download` forces that). Only `task plugin` and `task plugin-download` stage the
ZIP, in `~/Library/Application Support/AgentWatch/ide-plugin/` — the one directory Tooling's
`Open Plugins` offers a plugin from.

Add or update tests for every domain-state transition. Keep UI thin enough that important behaviour
can be tested in `AgentWatchCoreTests` without launching an application.

## Checks that cost money

A check is paid when a real model answers in it: `claude -p`, `claude --bg`, `codex exec`, a new chat
or a message in one. `docs/paid-checks.md` says which checks are paid and which are free.

- **Before every paid run, tell the owner that it is paid, how many prompts it sends and to which
  agent, and wait for a yes to that run.** A yes covers one run. This holds for every agent, and for a
  run started by a script, a terminal panel or another program too.
- **Start a paid check only through `native/windows-shell/paid/paid-check.ps1`.** It starts nothing
  until the command names the agreed number of prompts. Never fill that number in without the yes.
- `.claude/settings.json` makes Claude Code ask about such commands by itself. It sees the text of a
  command, not what a script does: do not put a paid start into another script, where
  `native/windows-app/tests/paid_checks.rs` fails on it.
- Prefer a free check. Opening an existing chat, pressing a widget's row, listing hooks and asking for
  the plan's limits send no prompt.

## Local development

- **A local bundle loses macOS permissions on every rebuild unless it is signed with a
  certificate.** `scripts/build-app.sh` uses one called `Agent Watch Developer` when the keychain
  holds it. To create it: Keychain Access → Certificate Assistant → Create a Certificate…, Self
  Signed Root, Code Signing. It need not be trusted, so `security find-identity -v` will not list
  it.
- **`task verify` replaces `dist/AgentWatch.app`.** Install hooks from a copy in
  `/Applications` so they keep pointing at the installed bundle.
- **A debug copy that installs hooks needs `AGENT_WATCH_HOME_DIR` beside `AGENT_WATCH_SUPPORT_DIR`.**
  It names the home that holds `.claude` and `.codex`. `HOME` cannot do it: Foundation returns the
  account's home whatever `HOME` says, while both agents follow `HOME`. Give the same value to a
  sender you run by hand, or it reports its default folder as another one.
- **`task dev` runs beside the installed app.** Dev has its own bundle identity, settings and
  socket. Quit the installed app before replacing the copy it is running from.
- **Every worktree runs the gates of its own branch, so `core.hooksPath` stays unset.** `task setup`
  puts a small dispatcher for each hook into the shared `.git/hooks/`; it runs `.githooks/<hook>` of
  the worktree Git is working in. Claude rewrites `core.hooksPath` when it creates a worktree:
  Claude Code turns a relative value into the main checkout's absolute path in the shared
  `.git/config`, and the desktop app writes the same path into the new worktree's
  `config.worktree` (замер: Claude.app 5.11492.5, Claude Code 2.1.325). Every branch then ran the
  main checkout's hooks, uncommitted edits included. With the value unset, Claude Code writes
  nothing, and the desktop app's code clears its pin when it finds hooks in `.git/hooks/`. Run
  `task setup` again when `.githooks/` gains a hook or a commit runs another folder's hooks: it
  removes such pins and stops on anything it did not write.
- **A Swift build outside `task` links whatever Rust core library is already built.** Xcode and a
  bare `swift build` do not build `native/core-ffi`; run `scripts/devtool core-ffi` after a change
  under `native/`, and once in a fresh worktree, where the link fails without it.
- **Xcode and `swift build` build no hook sender:** it is Rust (`native/sender`), and only
  `devtool build-app` puts it in a bundle. A copy run from Xcode leaves the sender link where
  the installed bundle set it — unless an older build left a Swift `AgentWatchSend` in its build
  folder, which it would link to: trash `.build/arm64-apple-macosx/*/AgentWatchSend`, and in
  Xcode use Product → Clean Build Folder. `task build-sender` builds the debug one the Swift
  tests run.
- When Xcode is installed but `xcode-select -p` still points at the Command Line Tools:
  `DEVELOPER_DIR=/Applications/Xcode.app/Contents/Developer task verify`.
- **A click on the widget is checked with a real mouse event, not by calling `mouseDown`:** one
  press can both reach a see-through view and drag the widget, and a test that calls `mouseDown`
  cannot see the drag. Start a debug copy with
  `open --env AGENT_WATCH_SUPPORT_DIR=<scratch directory> -n <bundle>` — started straight from a
  shell, it never registers with Launch Services and Accessibility cannot see its windows — find
  its widget among the process's windows (it is not always window 1) and post the click with
  `CGEventPost`; System Events' `click at` does not reach the row.
- **`task e2e-update` updates a copy in a clean macOS, failures included.** It runs in a throwaway
  clone of the Tart machine `aw-golden` (`.claude/skills/readme-media/vm.md` sets it up) and puts
  nothing on this screen. It takes a few minutes, so the push gate leaves it out and the release
  skill runs it before every tag.
- **The README's pictures are drawn from code; redraw them in the change that alters what they
  show.** `task readme-images` draws them offscreen from the invented sessions in
  `ReadmeShowcase`. `task readme-menu` opens a real menu for a second and takes only its window,
  with Screen Recording permission. Both refuse to run unless a Retina display is the main one.
  The clips (`docs/images/clip-*.avif`) are screen recordings: the `readme-media` skill records and
  cuts them again.

## Rust packages

`native/` holds nine packages and no workspace: each has its own `Cargo.lock` and is built with
`rustup run 1.98.1 cargo … --locked --manifest-path native/<package>/Cargo.toml`. `task test` runs
the tests of all of them but `windows-shell`, which builds on Windows only.

- `core` — the shared logic. `docs/rust-core-plan.md` says which parts are ported and how each
  differs from Swift.
- `sender` — the hook sender over `core`, asking the machine through `lookup`. The macOS bundle
  ships it as `AgentWatchSend`, and the Windows app writes the agents' hooks against it.
- `lookup` — asks the machine about processes and answers, the twin of `AgentWatchLookup`
  (ADR-0039). Windows and macOS are asked; `src/system/windows.rs` with its submodules and
  `src/system/macos.rs` are the only places of the package allowed `unsafe`. The macOS half passed
  its tests on a Mac at `a5a23aa`. On Windows it also watches agent processes for their end (`exit_watcher`), and
  everywhere it holds the resource sampler's pass over a kernel of functions (`resource_sampler`),
  with a live kernel for Windows.
- `windows-app` — the Windows app's own code under its shell (ADR-0034): so far the channel hooks
  send to (ADR-0036), the writer of the agents' hooks, the writer of Git protection's hook and of
  its rules file (`git_rules_file`), what Git says of a branch for the rules' preview
  (`git_preview`), the
  search for the window that shows a process's console, Git run in a job with a time limit
  (`git_command`, the twin of Swift's `GitCommand`), the disk walk of a working copy
  (`disk_usage`), the report of a repository's working copies (`worktree_report`), the working
  copy a folder belongs to (`git_working_copy`), where a desktop chat can be opened
  (`project_sessions`), the global shortcut's registration (`global_shortcut`), the file half
  of the transcript watcher (`transcript_files`), the agents' logos read from their packages
  (`agent_icon`), the writer of the settings file (`settings_file`), the event log's file (`event_log_file`), the session memory's file (`session_memory`), Claude Code asked for the plan's usage (`claude_usage_probe`), Codex asked to trust the app's hooks (`codex_trust`, ADR-0067), the Codex quota of a folder's chats (`codex_profiles`), the writer of the theme
  files, which adds, imports, exports, edits and deletes them to the Recycle Bin (`theme_files`),
  Windows' Open, Save, folder and Color dialogs (`choose_file_to_open`, `choose_file_to_save`,
  `choose_folder`, `choose_colour`), where an agent's program is installed (`agent_programs`), the path of a program written without quotes (`bare_path`), the live agents no hook has spoken for and the process Codex Desktop was started as (`agent_processes`), the Ed25519 signature
  of the update feed (`update_feed`, ADR-0057) with its key tool `agent-watch-feed-key`, and the
  ending of a headless run's process (`run_ending`, ADR-0051). Off Windows it builds to the rules of reading a
  request, of that search, of which logo file a package names and the plain `std::fs` halves, the transcript files and Claude Code's record of a process; `src/system.rs` with its submodules is the only place of
  the package allowed `unsafe`, and its listening thread may not panic. The `#[ignore]`d case in
  `tests/console_window.rs` opens a console for a few seconds: run it by hand.
- `windows-shell` — the Windows app itself on Slint 1.19.1 (ADR-0034), with the probe's features:
  the software renderer, no femtovg. A package of its own because Cargo resolves a whole lock,
  Windows-only entries included, before it builds anything: in `windows-app` Slint's 549 crates
  would have to be in every Mac's cargo cache. macOS only checks its formatting, which resolves no
  lock; on Windows the gates build, lint and test it, and its `target/` grows to about 4 GB.
  Updating Slint is a download of hundreds of crates and needs the owner's yes. So far it is the
  widget fed by the hook channel, whose rows close when their agent's process ends, whose working
  sessions' transcripts it reads on the core's schedule, whose hovered row opens the session's
  card, whose rows end in the core's `×`, whose silent unwatched sessions say "no signal", which stays over an ordinary full-screen window, whose edges light up and resize it, whose waiting beacon stands over a full-screen window, whose list stops at eight rows and scrolls with counters of the rows out of sight, whose place and size is kept between starts (ADR-0048), which is drawn at the size the settings name (`src/style.rs`), whose headless runs hide until asked for and ask before they are ended, whose click raises the agent's console window (`docs/widget-windows.md`) and opens a background session with `claude attach` (`src/background.rs`), and whose shortcut shows and hides it (`src/shortcut.rs`, ADR-0055), and whose rows and cards show what each agent uses while watching is on (`src/resources.rs`), and whose sessions come back after a restart while their agents run (`src/memory.rs`), which gives a row to a live Claude Code no hook has spoken for (`src/discovery.rs`), which ends a wait when Claude Code's own record says the dialog is gone (`src/records.rs`), which closes Codex Desktop's threads when that app quits (`src/desktop_app.rs`), and which shows the accounts' limits under its rows (`src/usage.rs`); the Projects & Recent window (`src/projects.rs`, `docs/projects-windows.md`), which a left click on the icon, the beacon and `agentwatch://` links (`src/links.rs`) open too; and the settings window with its General, Tooling, Git Protection, Working Copies, Appearance, Edit Theme, Timing, Your Themes, Tray Icon, Waiting Beacon, Widget, Rows, Order, Resources and Diagnostics pages and the event log's window, opened from the icon's menu (`docs/settings-windows.md`, checked as
  `docs/settings-windows-check.md` says);
  its updates through Velopack from a signed feed (`src/update.rs`, ADR-0046, ADR-0057), packed by
  `release.ps1` and checked in Windows Sandbox by `update-sandbox.ps1`
  (`docs/distribution-windows.md`); `src/system.rs` is the only place
  of the package allowed `unsafe`. Whether the widget keeps off focus is checked by hand with
  `check.ps1` (`docs/widget-windows-check.md`), a real click included, which also takes the widget's picture. It starts copies of
  `cmd.exe` as stand-in agents, one in a classic console of its own, and touches no terminal. The
  settings window is checked by `settings-check.ps1`, which starts the debug build with `--settings`.
  `projects-check.ps1` checks the Projects & Recent window and runs in Windows Sandbox only: it registers a program for `claude://` links. `sandbox-check.ps1` runs all three in Windows Sandbox, the settings check from an account folder with a space and Cyrillic in its name, where neither a hand on the mouse nor another
  program's window reaches them: run them there. Three cases run only on a desktop with the
  agents' apps and Windows' animation effects on: the two logos and the beacon's turning light.
- `core-ffi` — the C interface through which Swift calls `core` (ADR-0032).
- `git-protection` and `git-protection-e2e` — the executable that checks Git commands, and its
  checks against the real clients.
- `devtool` — everything behind `scripts/devtool`: the gates, `task setup`, builds, releases, the
  document checks.

`native/shell-probe/` is not one of them: it holds the two packages of probe 5.1, `win32` and
`slint`, each with its own `Cargo.lock`; `docs/windows-shell-probe.md` says how to build and check
them. `task test`, `task lint-rust` and the Windows job of `.github/workflows/verify.yml` name
their packages one by one, and the probe is in none of them on purpose: it is not shipped, it
builds on Windows only, and its Slint package alone pulls 241 crates and a 1.4 GB build. Format
it by hand when you change it.

`core`, `sender`, `lookup` and `windows-app` build and test on Windows, and so does the half of `devtool` that checks the
documents, measures sentences, installs the hooks and runs the gates. The rest of `devtool` is Unix only: on Windows such a command
answers that it needs a Unix system. `git-protection` builds and runs on Windows. What it asks the
system goes through its `src/system/`, except two parts that exist only on macOS: the window's watch
on its parent in `window.rs` and the account's folder in `levels.rs`. `src/system/windows.rs` and its
submodules in `src/system/windows/` are the one place of the package allowed `unsafe` (ADR-0031).
The confirmation window of Windows is `windows/dialog.rs`: it takes only input from a device
(ADR-0035), so no test can press it; a person checks it by hand. A setting in the rules file opens it to
program input (ADR-0037); the `#[ignore]`d cases `a_program_press_…` and
`program_input_from_the_rules_file_…` in `tests/cli.rs` press it from a program. The hook reads `git.exe`, PowerShell and `cmd`;
its refusal advises the executor call in the language the command runs in, a pipe into `push -`
for PowerShell (ADR-0033) and a plain call for Codex on Windows (ADR-0038). Its tests
start `tests/programs/helper.rs` in place of Git, a hook or a parent, not shell scripts; that
program is built only with the `mcp-fixture` feature, so the cases that need it run in the fixture
invocation. `tests/git_guard.rs` runs the hook through `git-guard.sh` on Unix and as the
executable itself on Windows, where its decision tables name the rows Codex refuses there
(ADR-0033); its `--check` case and the cases that send a Unix signal run on Unix only. The case
that opens real windows on Windows is `#[ignore]`d: run it by hand with
`cargo test --test cli -- --ignored`.

- **The library of `core` may not panic or reach the system.** `native/core/src/lib.rs` denies the
  Clippy lints for it, and `native/core/clippy.toml` names the types and functions that are out of
  bounds. An exception is `#[expect(…, reason = "…")]` on the one expression, never `#[allow]`. The
  crate's tests are exempt: they read `Fixtures/`.
- **A ported part exists twice until the app is bound to the core.** Change the Swift side, the
  Rust side and `docs/rust-core-plan.md` in one commit. A case that pins a rule is written for
  `AgentWatchCoreTests` and for the crate under the same name; one that exists on one side only is
  listed in the plan with the reason.
- **A rule about what a row says is checked on recordings of real sessions too.**
  `Fixtures/Recorded` holds them and `native/windows-app/tests/recorded_sessions.rs` plays them on
  every system; `docs/recorded-sessions.md` says how to take a new one.
- **How Swift reads unusual input is settled by a probe on a Mac, not derived from either
  implementation.** The answer becomes a row in `Fixtures/`, which both sides read.
- **`task lint-rust` checks the formatting of all nine packages and runs Clippy on `core`,
  `sender`, `lookup`, `windows-app`, `core-ffi` and `git-protection`.** It is part of `task lint`, so both
  gates run it. Format with
  `rustup run 1.98.1 cargo fmt --manifest-path native/<package>/Cargo.toml`.

## Documentation

Keep documents current as part of the change, not after it. Read `docs/implementation-plan.md`
before implementing: it holds status, next milestones and deferred decisions.

`docs/` holds one document per subject, and each says in its opening lines what it holds and what
it leaves out — find the owner of a subject there, not in a list. `task lint` checks the links
between documents, the opening, a limit of 500 lines (not for the generated `docs/measurements.md`)
and the status line of every ADR.

- **Behaviour** goes into the document that owns the subject, in the present tense. History stays
  in git. A document past 500 lines holds several subjects: split it.
- **Plans and open work** go into the plan documents, not into the ones that describe behaviour.
- **A decision** that is hard to reverse, surprising without the reason, and the result of a real
  trade-off gets an ADR in `docs/adr/` — including the deliberate no-s, which stop the next review
  from suggesting them again. One decision per file, numbered and never renumbered, with a status
  line. Code cites `ADR-0001`; a passage is cited by its heading, never by a section number.
- **A measured fact** about Claude Code, Codex, an IDE or macOS carries its version where it is
  stated: `(замер: Claude Code 2.1.272)` in a document, `Measured on Claude Code 2.1.272` in a code
  comment. `docs/measurements.md` is generated from these by `task measurements`; never edit it.
- **A closed study** moves to `docs/research/` with an archive banner. An article in
  `docs/articles/` is a snapshot of its date. Neither is updated afterwards.
- **`CHANGELOG.md`** is written at release time by the `release` skill, from the commits since the
  last tag. Only a change the person has to act on after updating goes into `[Unreleased]` at once,
  in the commit that makes it.
- **`README.md`** is for somebody installing the app: short, describing the latest commit — no
  version numbers, no "coming in the next release". Developer notes belong in this file.
- **`TROUBLESHOOTING.md`** is for the same reader: something that looks wrong while the app works as
  designed. Add an entry whenever an investigation ends in "this is how the agent or macOS
  behaves". An entry is `## <what the person sees>` and three paragraphs: **Why:**, **What to do:**
  and **Checked on:** (the version, or `not recorded`). `task lint` checks the shape; whether an
  entry is missing, you decide.
