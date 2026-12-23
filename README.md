# Agent Watch

[![Verify](https://github.com/glockbender/agentwatcher/actions/workflows/verify.yml/badge.svg)](https://github.com/glockbender/agentwatcher/actions/workflows/verify.yml)
[![Release](https://img.shields.io/github/v/release/glockbender/agentwatcher?include_prereleases&style=flat-square)](https://github.com/glockbender/agentwatcher/releases)

**See which Claude Code or Codex session needs you, without switching between terminals.**

A menu bar app for Apple Silicon Macs and a tray app for Windows 11. Alpha: used every day on macOS,
new on Windows, still changing. Runtime checks use the macOS and Windows versions installed on the
development machines. The pictures here show macOS; [On Windows](#on-windows) says what differs.
[Download](https://github.com/glockbender/agentwatcher/releases) · [Install](#install) ·
[What it works with](#what-it-works-with) · [Troubleshooting](TROUBLESHOOTING.md)

<img src="docs/images/clip-start.avif" alt="A terminal fills the screen with the widget in its top right corner, seven sessions in room for four. The list scrolls down and back; one session starts a long task while another waits to run a command; hovering its row opens a card that says what it waits for, a click on the row opens its terminal tab at the question, and once answered the row turns done" width="800">

Every agent session gets a lamp that says what it is doing: working, waiting for you, done. A small
floating widget lists the sessions with their lamps, the menu bar icon sums them up, and its menu
lists the sessions too, so one look tells you where you are needed, and one click takes you there.

## Two ways to watch your sessions

### The widget

<img src="docs/images/widget.png" alt="The widget with seven sessions: two need you, three are working, one is done and one is quiet" width="380">

Every session is one row in a small floating window that stays above your other windows. Click a
row to go back to that session's terminal tab; hover it for details. `⌥⌘W` shows or hides the
widget.

#### What the lamps mean

<img src="docs/images/lamps.gif" alt="One row per lamp, each blinking at its real speed: working, planning, waiting for a subagent, needs your answer, done, started, failed, usage limit reached, no signal, terminal closed, closed" width="324">

The lamps fall into the four groups the menu bar counts:

| Group | Lamps |
|---|---|
| **Needs you** | Orange and yellow, alternating fast: a permission, a choice or a question. Red: failed, or the terminal was closed and the agent stayed behind |
| **Working** | Green pulse: working. Cyan: planning. Light blue: the turn is over, a subagent still works |
| **Done** | Steady light grey: the last turn finished |
| **Idle** | Grey: started, nothing asked yet. Ring: no signal for a while. Pause sign: usage limit reached |

A black ring means the session closed; it leaves the list after the time set in **Settings… →
General**. Colour is never the only sign: the ring, the pause sign and the menu's marks differ by
shape.

### The menu

<img src="docs/images/menu.png" alt="Agent Watch menu with sessions, Claude and Codex account limits and Mac memory and CPU" width="505">

If you would rather not have a window on screen, hide the widget: the menu bar icon's menu lists the
sessions in the widget's order — by default only those that need you and the finished ones — and
choosing one is the same as clicking its row. **Show Widget** or **Hide Widget** stays at the same
place in the menu. In **Settings… → Menu Bar**, choose which sessions to list and which optional
details to show. Available account limits for the default Claude and Codex profiles share one
line below the status counts. Agent and Mac memory and CPU use the readings from **Resources**.

<img src="docs/images/clip-menu.avif" alt="The menu shows who needs you; choosing that session opens its terminal tab, and after the answer the menu shows it done" width="800">

## The menu bar icon

The icon changes colour as soon as a session starts waiting for you, so you notice it even with
the widget hidden.

<img src="docs/images/clip-icon.avif" alt="A terminal right below the menu bar: the sphere turns blue while the session works, orange while it asks for approval, and green once it is done" width="640">

It comes in two styles, chosen in **Settings… → Menu Bar**:

| Sphere (default) | Counts |
|---|---|
| <img src="docs/images/menubar-sphere.png" alt="Sphere icon with a patch of colour for each state" width="38"> | <img src="docs/images/menubar-counts.png" alt="Counts icon: 2 need you, 3 working, 1 done, 1 idle" width="67"> |

<img src="docs/images/clip-counts.avif" alt="The same scene with the Counts icon: the one session moves from done to working, to needs you, and back to done" width="640">

Click the date and time to open Notification Center, choose **Edit Widgets**, and add **Agent Watch**.
The small widget opens **Projects & Recent**. The medium widget also has shortcuts to
the **Waiting for you** filter in **Recent** and to **Settings**. Both widgets work when the menu bar icon is hidden.

An optional orange beacon appears when a chat is waiting for your reply. Choose **Full screen only** or **All modes** to show it on windowed desktops too.
Click the ring to open **Recent** with the **Waiting for you** filter selected, then choose a chat.
Right-click the ring to open **Waiting Beacon Settings…**.
You can also open **Settings → Waiting Beacon** to turn it on, resize it, or choose its position.

<img src="docs/images/full-screen-beacon.png" alt="An orange light on the rim of the waiting-chat beacon" width="56">

## What it works with

Claude Code and Codex, in a terminal or in their desktop apps. Every session gets its lamp wherever
it runs; what differs is where a click on its row takes you.

| Where the session runs | A click on its row |
|---|---|
| **Claude Code or Codex in Ghostty** | Brings forward the exact tab. macOS asks once for Automation permission. A Codex tab is found once Codex has named the thread, after its first answer |
| **Claude Code or Codex in a JetBrains IDE terminal**, with the [plugin](#jetbrains-ide-plugin) | Brings forward the exact terminal tab |
| **Claude desktop app** | Opens that session in the app |
| **Codex in the ChatGPT desktop app** | Opens that thread in the app |
| **Claude Code sent to the background** (`/bg`) | Opens `claude attach` for it in a new Ghostty tab |
| **Claude Code or Codex in any other terminal or IDE**: Terminal, iTerm2, VS Code, a JetBrains IDE without the plugin | Brings that app forward with all its windows, not the exact tab |

If a terminal was closed and its agent kept running, the click asks whether to end that agent.

Runs without a window — `claude -p`, Agent SDK runs and `codex exec` — are hidden by default,
because the program that started one usually shows it already. **Settings… → General → Show
headless runs** lists them; a click on one offers to end it.

## Install

On Windows, see [On Windows](#on-windows). On a Mac:

> [!NOTE]
> Alpha builds are signed ad hoc, not with an Apple Developer ID, so macOS blocks them until
> step 2 below.

1. Download `AgentWatch-<version>.dmg` from [Releases](https://github.com/glockbender/agentwatcher/releases),
   open it and drag Agent Watch to Applications.
2. Remove the quarantine flag, so macOS lets the app open:

   ```sh
   xattr -dr com.apple.quarantine /Applications/AgentWatch.app
   ```

   **System Settings → Privacy & Security → Open Anyway** also exists, but does not work on every
   Mac for such apps; the command above always does.

3. Open Agent Watch. The empty widget offers **Connect Agent →**, which opens a short guide in
   **Settings… → Tooling**. Choose Claude Code or Codex and press **Install Connection**.
4. **Claude Code:** run `/reload-plugins` in a running session, or start a new one.
   **Codex:** press **Trust in Codex…** in the guide or in **Tooling**, which shows the hooks and
   asks you first, or accept the trust prompt in Codex itself. Then send a short request; the
   session appears in the widget.

Nothing is written into an agent's configuration until you press an install button. Connect the
other agent later in **Settings… → Tooling**. The widget shows input tokens for Claude and can show
the percentage of the context window used for Codex.

### More than one agent folder

If you start an agent with `CLAUDE_CONFIG_DIR` or `CODEX_HOME` — for example, one folder for a work
account and one for a personal account — that agent reads hooks only from the folder it names, not
from `~/.claude` or `~/.codex`. Its sessions do not appear until Agent Watch has hooks there too.

1. In **Settings… → Tooling**, press **Add Folder…** in the agent's **Other folders** row and
   choose the folder. It gets its own row, such as **Hooks in ~/.claude-work**.
2. Press **Install** in that row. Add as many folders as you use, each with its own row.
3. **Claude Code:** start a new session with that folder. **Codex:** start it with that folder and
   accept its prompt to trust the hooks; trust given in one folder does not count for another.

<img src="docs/images/tooling-folders.png" alt="Tooling shows the Claude Code hooks, an Install button for ~/.claude-work, and an Add Folder button" width="640">

Agent Watch reads the sessions of every listed folder. **Forget Folder** takes the hooks out of
a folder and removes it from the list.
Details: [installing into the agents](docs/agent-install.md).

## On Windows

Agent Watch needs Windows 11 on an x64 processor and no administrator rights.

1. Download `AgentWatch-<version>-windows-x64-Setup.exe` from
   [Releases](https://github.com/glockbender/agentwatcher/releases) and run it. The file has no
   publisher's signature, so SmartScreen warns about it: choose **More info → Run anyway**.
2. The app starts by itself, and later from the Start menu. Click the empty widget to connect an
   agent, then continue as in steps 3 and 4 [above](#install).

The widget, its themes, the card, the waiting beacon, **Projects & Recent**, account limits, Git
protection, updates and all pages of **Settings…** work as on a Mac. What differs:

- **The icon** is in the notification area, at the right end of the taskbar. It is always the
  sphere, and it does not move. A left click opens **Projects & Recent**, a right click the menu. Its
  settings are on the **Tray Icon** page.
- **`Ctrl+Alt+W`** shows or hides the widget. Opening Agent Watch again also shows it, not
  **Projects & Recent**.
- **The theme editor** has no panel material, highlight or menu marks and no motion for the icon:
  Windows does not draw them.
- **A click on a row** brings forward the Windows Terminal window or the console the agent runs
  in, but does not choose the tab. A Claude Code session sent to the background (`/bg`) opens in a
  new console with `claude attach`. A desktop chat opens in its app, Claude or Codex. The terminals
  inside VS Code and JetBrains IDEs have not been tried.
- **A closed terminal** takes its agent with it, so the row closes and no question follows.
- **Agent Watch has no** JetBrains plugin on Windows yet, no Notification Center widgets, and no
  cleanup in **Working Copies**: that page shows what takes the space and leaves the removal to you.
- **App state** lives in `%APPDATA%\AgentWatch\`, and the agents' files are the ones named in
  [Privacy](#privacy), in your user folder. Git protection also writes
  `rules\agent-watch-git.rules` into a Codex folder: it lets Codex start Agent Watch's push tool
  outside its sandbox, where the tool can ask you to confirm.
- **Git protection with Claude Code** needs Claude Code 2.1.334 or newer: an older one may run the
  command when the check itself fails.
- **An agent inside WSL** is not connected: it keeps its own folders there, and Agent Watch writes only
  into those of your Windows account.

To uninstall, remove **Agent Watch** in **Windows Settings → Apps → Installed apps**. It takes its
hooks out of Claude Code and Codex, also in the folders you added. Your settings stay; to forget
them too, move `%APPDATA%\AgentWatch\` to the Recycle Bin.

The Windows app is made with Slint:

<a href="https://slint.dev"><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/MadeWithSlint-logo-dark.svg"><img src="docs/images/MadeWithSlint-logo-light.svg" alt="Made with Slint" height="60"></picture></a>

## Make it yours

Everything Agent Watch draws can be changed: every colour and every animation of the widget, the
menu bar icon and the menu, separately for light and dark mode — and what a row shows, the order
of the rows and the size. It is all in one window: **Settings…** in the menu, or `⌘,` while the
menu is open. Every change shows at once, on the widget itself.

### Themes

A theme holds every colour and animation. The built-in one is called Default; the first change
you make copies it into a theme of your own, so Default stays as it was.

<img src="docs/images/clip-theme.avif" alt="In the theme editor, the waiting lamp's second colour is set to red and the working lamp's cycle to the shortest; the widget's two lamps change at once" width="800">

The theme editor changes:

- **The widget's panel:** background colour, material — glass or clear glass on macOS 26, frosted
  or solid — and opacity.
- **Each of the eleven lamps:** its colour, its motion (none, dim, or a fade into a second colour)
  and how long one cycle takes.
- **The menu bar icon and the menu's marks:** their own colours and motion, or matched to the
  lamps; for the sphere, its halo, sway and swell.
- **Other colours:** the timers, the highlight outline, secondary text and warnings.
- **Timing:** how long the highlight lasts, how soon a row's card opens, how far lamps dim, and
  the waiting beacon’s size and position.

A change goes into light mode, dark mode, or both. A theme is a JSON file: **Export…** one to
share it, **Import…** one somebody shared, or edit the file by hand. Glass chosen on an older macOS
is drawn frosted.

| Default, dark mode | Default, light mode | A theme of your own |
|---|---|---|
| <img src="docs/images/look-dark.png" alt="Default theme in dark mode: blue panel" width="250"> | <img src="docs/images/look-light.png" alt="Default theme in light mode: light grey panel" width="250"> | <img src="docs/images/look-own.png" alt="A custom theme: dark navy panel and pastel lamps" width="250"> |

<img src="docs/images/clip-light.avif" alt="Choosing Light in Appearance recolours the widget at once, and choosing a theme of one's own turns it pink" width="800">

### Rows

Choose and reorder what a row shows: elapsed time, lamp, agent, a problem mark, name, project,
branch, model, where it runs, which Codex subagent it is, running work and context size. In **Settings… → Widget →
Rows**, tick a part and drag it into place. Drag an edge of the widget to make it wider or
narrower; a name too long for its row is shortened in the middle. When that is not enough, the row
leaves out the words beside the name first and symbols last.

<img src="docs/images/clip-resize.avif" alt="Dragging the widget's left edge widens it until every name fits; dragging it back shortens the long names again" width="800">

<img src="docs/images/clip-rows.avif" alt="Unticking row parts one by one leaves every row with a lamp and a name; ticking Branch and Model then adds the branch and the model" width="800">

### Order

Three orders are ready to use: arrival (rows never move by themselves), by state, and by recent
activity. **By blocks** is the one you arrange: drag the Active, Inactive, Broken and Closed blocks
into the order you want.

<img src="docs/images/clip-order.avif" alt="Choosing By state puts the session that needs you first; choosing By blocks and dragging the Closed block above Active puts the closed session at the top" width="800">

### Size

From 50% to 200%, in **Settings… → Appearance**.

<img src="docs/images/clip-size.avif" alt="Choosing 125% makes the widget bigger at once, 75% smaller, and 100% brings it back" width="800">

## JetBrains IDE plugin

Optional. It takes a click to the **exact terminal tab** in a JetBrains IDE (platform 2025.1 or
newer, classic and reworked terminals), and needs the Agent Watch app.

1. Download `agent-watch-ide-<version>.zip` from the same
   [Releases](https://github.com/glockbender/agentwatcher/releases) page.
2. In the IDE: **Settings → Plugins → ⚙ → Install Plugin from Disk**, select the ZIP, restart if asked.
3. In Agent Watch: **Settings… → Tooling**, press **Check** beside the IDE.

## Manage projects and Git rules

Open **Projects & Recent…** from the menu bar to find an observed Claude or Codex desktop chat.
Opening Agent Watch again from Finder or Spotlight opens the same window, even with the menu bar
icon hidden.
Linked Git working folders appear under the same project. Filter by activity, search by branch or
chat name, and open the matching conversation. **Waiting for you** lists all chats waiting for a
reply. The other **Recent** filters show up to 20 chats. **Usage profiles** shows the last observed
limits and their time for the default Claude profile and configured Codex folders.

In **Settings… → Git Protection**, check the hook status beside each Claude Code or Codex
profile. Click **Install…** to connect a profile or **Repair…** to fix an outdated hook.
For Codex, press **Trust in Codex…** beside the profile, or approve the hook in Codex in
**Settings → Hooks** or `/hooks`. Then open a new chat. Keep
Agent Watch at the same path when updating.

**Protect Git commands** turns checks on or off for all connected profiles. Turning them off
requires confirmation and keeps the hooks and rules. Agent Watch reads the text of each Git
command, and some ways of writing one escape it, such as a Git alias or a shell function. It lowers
the chance of an unwanted push; to make sure no agent pushes to `main`, also protect the branch on
GitHub or GitLab. Under **Branch rules**, select **Push**,
**Force Push**, or **Delete Remote Branch**. In **All repositories**, edit **Default** or
**Protected branches**, then confirm the change. A repository can require a stricter check.
Use **Preview a Branch** to see which check applies.

In **Settings… → Working Copies**, scan a repository to see its working copies, largest first.
Expand a copy to see local changes, build folders and what Agent Watch can safely move to the
Trash. Each proposed action names the folder and explains why it qualifies.

## Privacy

- Session monitoring sends events over a local socket (a named pipe on Windows) only your user can
  open. When the app is
  closed, monitoring lets the agent continue. Git protection runs on demand and can still ask
  for confirmation while the app is closed.
- For names, branch and context size the app reads the agent's own files on disk, such as the
  Claude transcript and the Codex thread index. **Settings… → General** sets how often.
- It writes `~/.claude/skills/agent-watch/` for Claude, its own entries in `~/.codex/hooks.json`
  for Codex, and the same in every other folder you add. Where you enable Git protection, it writes
  a `PreToolUse` entry in that profile. **Trust in Codex…** starts Codex for a moment, and after
  your yes Codex notes the trust in its own `config.toml`. App state lives in `~/Library/Application Support/AgentWatch/`.
- The updater contacts GitHub to check for and download releases. When handling a push, the Git
  tool contacts the project’s configured remote to check its refs and perform an approved change.
- While a Claude session is working, Agent Watch can ask Claude Code for updated plan limits
  using the sign-in for its default profile. It does this at most once every 30 minutes when
  the last reading is stale. The request sends no prompt and counts as a Claude Code session
  in the organisation’s usage metrics.

Details: [installing into the agents](docs/agent-install.md), [architecture](docs/architecture.md).

## Uninstall

On Windows, see [On Windows](#on-windows). On a Mac:

1. In **Settings… → Git Protection**, use **Remove…** beside each installed profile.
   In **Settings… → Tooling**, press **Remove** for each agent, **Forget Folder** for every folder
   you added. If you connected the old Claude status-line relay, restore your command before
   moving the support folder to the Trash. [Restore the status-line command](TROUBLESHOOTING.md#claude-still-runs-the-agent-watch-status-line-relay).
2. Quit Agent Watch and move it to the Trash. To forget settings and sessions too, move
   `~/Library/Application Support/AgentWatch/` to the Trash.
3. If you installed the IDE plugin, uninstall it in the IDE: **Settings → Plugins**.

## If something looks wrong

A session does not appear, has no name, or a lamp looks stuck: see [Troubleshooting](TROUBLESHOOTING.md).

## Build from source

On a Mac this requires Xcode 16 or newer, [Task](https://taskfile.dev/) and Rust 1.98.1 installed through rustup with its `clippy` and `rustfmt` components. Liquid Glass needs Xcode 26 and its
macOS 26 SDK; with an older Xcode the widget is frosted instead.

```sh
task verify   # formatting, tests, debug and release builds, app bundle
task dev      # build and open Agent Watch Dev beside the installed app
task dev:git  # run Dev with Git protection in fresh local agent profiles
```

How to build and check the Windows app, and other development notes, are in [AGENTS.md](AGENTS.md); project documents, in Russian, are in
[docs](docs/).

MIT — see [LICENSE](LICENSE).
