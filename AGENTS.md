# Agent Watch development guide

## Architecture invariants

- `AgentWatchApp` owns macOS lifecycle and presentation only.
- `AgentWatchCore` holds deterministic domain state and must not import AppKit. It reads the file
  system only where the file system is the subject — finding an agent's file among file names.
- Lifecycle facts are deterministic; LLM output must never become the source of session state.
- Monitoring failures are fail-open and must not block an agent.
- Avoid polling while there are no active sessions.
- `AgentWatchLookup` and `native/lookup` ask the machine and answer; they send nothing. What an
  answer means is the core's to say, and both ask it (ADR-0072).
  `native/sender` builds a request — asking `native/lookup` about processes and reading the
  agent's own files by the core's rules — and sends it, as `AgentWatchIngress` sends the app's own
  reveal request. No lookup sends, and no sender keeps a lookup of its own beside those.
- `native/core` holds the logic macOS and Windows share (ADR-0030). Its library names no operating
  system, opens no file or socket, reads no clock and never panics; Clippy holds it to that — see
  "Rust packages".

## Required checks

Two gates, both installed by `task setup`:

- **commit** — the parts of `task verify` that the changed files can affect. In full it is the
  format, the document checks, tests, debug and release builds, app bundle.
- **push** — the network probe of the published release (`task probe-update`), and before it
  the same parts when this worktree has not passed them with these very files yet. A tag or a deletion
  is pushed without the gate. `task verify-all`, run by hand, always does both.

A gate that passes writes the Git tree it checked and the versions of the system, Git and, on a
Mac, Swift to `agent-watch-gate` in the worktree's Git folder. One that left something out does so
only when the files under the commit have passed here too, or are a commit of `main` or
`claude/rust-rows-and-transcripts`. A push repeats the checks when any of
them differs: after a rebase, a merge or a commit made past the gate. A commit never relies on the
record. To make a push run them again, for example after an update of Visual Studio, delete the file
that `git rev-parse --git-path agent-watch-gate` names.

The gates of this repository's worktrees run one at a time, but for those that check only
documents: a second one says whose it waits for, and after 30 minutes runs beside it. `task verify` run by hand waits for nobody. A gate can
therefore take longer than a ten-minute limit of an agent's tool: commit and push in the background,
and change nothing in that worktree until it ends: a push stops when its files changed, and a commit
when other files were staged meanwhile.

**What a gate leaves out** is decided by `affected_by` in `native/devtool/src/gates/changes.rs`
(ADR-0077). A commit is compared with `HEAD`; a push with the commit of `main` or
`claude/rust-rows-and-transcripts` its branch grew from, unless it adds only documents to what the
branch has on the remote.

- The document checks always run, and nothing else for documents, `docs/images/` and
  `CHANGELOG.md`.
- The other groups are Rust, Git protection, Swift and the app bundle. A file no rule names, a
  manifest or a lock, `Taskfile.yml` and the gates' own code run everything.
- **A test or a build that starts to read a file of another folder changes the rule for that file in
  the same commit**, with a row in the test beside it. Otherwise a change of the file passes without
  the check that reads it.
- `task verify` run by hand is always complete. Run it when you doubt the choice; a release does.

"Format" covers Rust too: `task lint` runs `task lint-rust`, which needs two components of the
pinned toolchain — `rustup component add --toolchain 1.98.1 clippy rustfmt`.

**On Windows** there is no `task` and no Swift. `scripts/devtool setup`, run in Git Bash, installs
the same hooks, and both gates run the whole list in `native/devtool/src/gates.rs` instead, or for
documents alone (`CHANGELOG.md` and the pictures are none there) only their checks. The list: the
formatting of all nine packages, Clippy on `core`, `sender`, `lookup`, `windows-app`,
`windows-shell` and `git-protection`, the tests of `core`, `sender`, `lookup`, `windows-app`, `windows-shell`, `devtool`
and `git-protection` (with its fixture
invocation), and the three document checks. The
push gate adds nothing there: the release probe is Unix only, so a push of files the record names runs nothing. Git runs the gates in Git Bash, so Cargo has to link there. Where it cannot find the
C runtime on its own, commit from a Developer prompt (`vcvars64.bat`): `scripts/devtool` then
names the Visual Studio linker, because Git Bash puts its own `link` first on `PATH`.

Both gates check the working tree and refuse to run when it is not exactly what goes out: a commit
with unstaged or untracked files beside it, a push with uncommitted changes, or a push of a branch
that is not checked out. They run `task` without the `GIT_DIR` and `GIT_INDEX_FILE` Git hands a
hook in a linked worktree: SwiftPM would read its package tags from this repository instead.

**In CI** a pull request runs the Windows job in full and, when it changes Swift, `swift.yml`: the
app and its tests compile with the runner's Swift, which is older than ours and refuses what ours
takes. After a merge the Windows job runs again; `task verify` runs on the runner's Mac only at a
release. A pull request from a Mac does not wait for `swift.yml` once the local gates passed on the
same files, but an error it reports is fixed at once. **From Windows** no gate has run the Mac's
tests, so before merging a change to `native/`, `Fixtures/` or Swift start them for the branch and
wait: `gh workflow run verify.yml --ref <branch>`. GitHub often has no free Mac and cancels such a
job after 15 minutes without a step: that says nothing about the change. Restart it at once with
`gh run rerun <run> --failed`.

Add or update tests for every domain-state transition. Keep UI thin enough that important behaviour
can be tested in `AgentWatchCoreTests` without launching an application.

## Checks that cost money

Prefer free checks. A run is paid if it can spend money or subscription quota, even through a
script, terminal or another agent. A verified local model needs no spending approval if it
uses no external quota, incurs no external charge and has no paid fallback. Treat an unknown
route as paid. See [paid checks](docs/paid-checks.md).

- Without permission, tell the owner the run is paid, name the agent and maximum prompt count,
  and ask in chat. A yes covers **one run** by default. Explicit permission for this session
  covers matching runs and retries without asking again. It can cover starting a worker,
  but that worker and other chats inherit no spending permission.
- Count runs and retries against the owner's budget. If a run might exceed a limit, ask only
  for what is missing before starting. On refusal or revocation, stop and do not ask again
  for the denied scope unless the owner reopens it.
- Run paid Windows checks only through `native/windows-shell/paid/paid-check.ps1`. Record clips
  only through `readme-media`. Pass the exact count for each paid run. A runner's reminder to
  ask does not cancel valid permission. The first `context-icon` probe is the only paid
  exception to these routes.
- No project hook or `ask` rule enforces consent (ADR-0076). Do not hide a launch in another script.

## Local development

- **A local bundle loses macOS permissions on every rebuild unless it is signed with a
  certificate.** `task build-app` uses the certificate of the releases when the keychain holds it
  (`docs/distribution.md`), and else one called `Agent Watch Developer`. To create that one: Keychain Access → Certificate Assistant → Create a Certificate…, Self
  Signed Root, Code Signing. It need not be trusted, so `security find-identity -v` will not list
  it.
- **`task verify` replaces `dist/AgentWatch.app`.** Install hooks from a copy in
  `/Applications` so they keep pointing at the installed bundle. A gate builds the Rust programs in
  that bundle without the optimisation of a release: before you install a copy, run
  `task build-app`.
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
- **`task e2e-desktop` presses through the app's window in a clean macOS**, in the same kind of
  throwaway clone: hooks of both agents, trust in Codex, the program to start, an agent's update while
  the app runs, the tabs, Quit in the Dock and the start at login. Run it after a change to any of these instead of asking
  a person to press; `docs/window-check.md` says what it needs. It is free, and outside the gates.
- **The pictures of the README and `docs/guide` are drawn from code; redraw them in the change that alters what they
  show.** `task readme-images` draws them offscreen from the invented sessions in
  `ReadmeShowcase`. `task readme-menu` opens a real menu for a second and takes only its window,
  and takes Projects & Recent from a real window past the edge of the screen, with Screen Recording
  permission. Both refuse to run unless a Retina display is the main one.
  The clips (`docs/images/clip-*.avif`) are screen recordings: the `readme-media` skill records and
  cuts them again. The Windows pictures (`docs/images/windows-*.png`) are taken in Windows Sandbox:
  `sandbox-check.ps1 -PicturesOnly` leaves new ones in the run's `out` folder.

## Rust packages

`native/` holds nine packages and no workspace: each has its own `Cargo.lock` and is built with
`rustup run 1.98.1 cargo … --locked --manifest-path native/<package>/Cargo.toml`. `task test` runs
the tests of all of them but `windows-shell`, which builds on Windows only.

- `core` — the shared logic. `docs/rust-core-plan.md` says which parts are ported and how each
  differs from Swift.
  Its tests are one program: name a new file under `native/core/tests/` in `all.rs`, or a case there
  fails. The cases of one file run with `cargo test --test all <file>::`.
- `sender` — the hook sender over `core`, asking the machine through `lookup`. The macOS bundle
  ships it as `AgentWatchSend`, and the Windows app writes the agents' hooks against it.
- `lookup` — asks the machine about processes and answers, the twin of `AgentWatchLookup`
  (ADR-0039). Windows and macOS are asked; `src/system/windows.rs` with its submodules and
  `src/system/macos.rs` are the only places of the package allowed `unsafe`. The macOS half passed
  its tests on a Mac at `a5a23aa`. On Windows it also watches agent processes for their end (`exit_watcher`), and
  everywhere it runs the core's resource sampler over a kernel of functions (`resource_sampler`),
  with a live kernel for Windows.
- `windows-app` — the Windows app's own code under its shell (ADR-0034): the channel hooks send to,
  the agents' files, Git, the disk, the update feed's signature. `src/lib.rs` lists its modules, and
  each says in its first lines what it does.
  - `src/system.rs` with its submodules is the only place allowed `unsafe`; the thread that listens
    for hooks may not panic.
  - It has to build off Windows too: a rule that needs no Windows is tested on every system.
  - The `#[ignore]`d cases open a console or start a signed-in agent: read one before you run it by hand.
- `windows-shell` — the Windows app itself, on Slint with the software renderer (ADR-0034).
  - What it does is written in `docs/widget-windows.md`, `docs/app-window-windows.md`,
    `docs/settings-windows.md`, `docs/projects-windows.md`, `docs/session-focus-windows.md` and `docs/distribution-windows.md`.
  - It is a package of its own because Cargo resolves a whole lock before it builds anything: in
    `windows-app` Slint's 549 crates would have to be in every Mac's cargo cache. macOS only checks
    its formatting; on Windows the gates build, lint and test it, and its `target/` grows to 4 GB.
  - Updating Slint downloads hundreds of crates and needs the owner's yes.
  - `src/system.rs` is the only place allowed `unsafe`.
  - After a change to a window, build the app, the sender and `git-protection` and run
    `sandbox-check.ps1`: it runs the checks of the widget, the settings, Projects & Recent and the
    tray icon in Windows Sandbox, where neither a hand on the mouse nor another program's window
    reaches them. `projects-check.ps1` runs nowhere else, because it registers a program for
    `claude://` links, nor does `tray-check.ps1`, which presses the taskbar.
  - The agents' two logos and the beacon's turning light are checked only by `check.ps1` on a desktop
    with the agents' apps and Windows' animation effects on (`docs/widget-windows-check.md`).
  - `release.ps1` packs a release and `update-sandbox.ps1` installs and updates it in the sandbox.
- `core-ffi` — the C interface through which Swift calls `core` (ADR-0032).
- `git-protection` and `git-protection-e2e` — the executable that checks Git commands, and its
  checks against the real clients.
- `devtool` — everything behind `scripts/devtool`: the gates, `task setup`, builds, releases, the
  document checks.

`core`, `sender`, `lookup` and `windows-app` build and test on Windows, and so does the half of `devtool` that checks the
documents, measures sentences, installs the hooks and runs the gates. The rest of `devtool` is Unix only: on Windows such a command
answers that it needs a Unix system. To see from Windows that a change did not break the macOS half
of `devtool`, `git-protection` or `git-protection-e2e`, type-check the package with
`cargo check --target aarch64-apple-darwin`; its Unix tests run on a Mac only. `git-protection` builds and runs on Windows. What it asks the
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
(ADR-0033); its `--check` case and the cases that send a Unix signal run on Unix only. Four
cases that open real windows on Windows are `#[ignore]`d. Run them by hand with
`cargo test --test cli -- --ignored`: in one of them a person has to press the windows.

- **The library of `core` may not panic or reach the system.** `native/core/src/lib.rs` denies the
  Clippy lints for it, and `native/core/clippy.toml` names the types and functions that are out of
  bounds. An exception is `#[expect(…, reason = "…")]` on the one expression, never `#[allow]`. The
  crate's tests are exempt: they read `Fixtures/`.
- **A shared rule lives in the core alone, and Swift asks it.** Its case is pinned in the crate, and
  a Swift test checks only what crosses the bridge. What each shell still decides for itself is
  listed in `docs/rust-core-shells.md`, «Что решает сама оболочка». Without the core's
  answer the app does nothing or shows what it was given; never write the rule again in Swift as a
  fallback (ADR-0071).
- **A rule about what a row says is checked on recordings of real sessions too.**
  `Fixtures/Recorded` holds them and `native/windows-app/tests/recorded_sessions.rs` plays them on
  every system; `docs/recorded-sessions.md` says how to take a new one.
- **How Swift reads unusual input is settled by a probe on a Mac, not derived from either
  implementation.** The answer becomes a row in `Fixtures/`, which both sides read.
- **`task lint-rust` checks the formatting of all nine packages and runs Clippy on `core`,
  `sender`, `lookup`, `windows-app`, `core-ffi` and `git-protection`.** It is part of `task lint`, so every
  full gate runs it. Format with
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
  version numbers, no "coming in the next release". One clip and one picture per feature, each with
  a link to its guide. Developer notes belong in this file.
- **`docs/guide/`** is for the same reader, in English: how to use each feature, with its clips.
  A new setting or window goes there; the README names it only when it is a reason to install.
- **`TROUBLESHOOTING.md`** is for the same reader: something that looks wrong while the app works as
  designed. Add an entry whenever an investigation ends in "this is how the agent or macOS
  behaves". An entry is `## <what the person sees>` and three paragraphs: **Why:**, **What to do:**
  and **Checked on:** (the version, or `not recorded`). `task lint` checks the shape; whether an
  entry is missing, you decide.
