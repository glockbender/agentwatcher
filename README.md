# Agent Watch

[![Verify](https://github.com/glockbender/agentwatcher/actions/workflows/verify.yml/badge.svg)](https://github.com/glockbender/agentwatcher/actions/workflows/verify.yml)
[![Release](https://img.shields.io/github/v/release/glockbender/agentwatcher?include_prereleases&style=flat-square)](https://github.com/glockbender/agentwatcher/releases)

**See which Claude Code or Codex session needs you, without switching between terminals.**

A menu bar app for Apple Silicon Macs with macOS 14 or newer and a tray app for Windows 11. Alpha: used every day on macOS,
new on Windows, still changing.

[Download](https://github.com/glockbender/agentwatcher/releases) · [Install](#install) ·
[Guides](#guides) · [Troubleshooting](TROUBLESHOOTING.md)

<img src="docs/images/clip-start.avif" alt="A terminal fills the screen with the widget in its top right corner. One session starts a long task while another waits to run a command; hovering its row opens a card that says what it waits for, a click on the row opens its terminal tab at the question, and once answered the row turns done" width="800">

Every agent session gets a lamp that says what it is doing: working, waiting for you, done. One look
tells you where you are needed, and one click takes you there.

## What it does

<table>
<tr>
<td width="38%">

**All sessions in one small window**

A row for each session, above your other windows. Click a row to return to its terminal tab; hover it
for details.

[The widget →](docs/guide/watching.md#the-widget)

</td>
<td><img src="docs/images/widget.png" alt="The widget with seven sessions: two need you, three are working, one is done and one is quiet" width="380"></td>
</tr>
<tr>
<td>

**Or only the menu bar**

The icon changes colour as soon as a session waits for you. Its menu lists the sessions, and can show
your account limits and the load on your Mac.

[The menu →](docs/guide/watching.md#the-menu) · [The icon →](docs/guide/watching.md#the-menu-bar-icon)

</td>
<td><img src="docs/images/menu.png" alt="The menu with sessions, Claude and Codex account limits, and Mac memory and CPU" width="380"></td>
</tr>
<tr>
<td>

**A beacon over a full-screen terminal**

Turn it on, and a small ring shows how many chats wait for your reply. Click it to choose one.

[The waiting beacon →](docs/guide/watching.md#the-waiting-beacon)

</td>
<td><img src="docs/images/clip-beacon.avif" alt="A question comes up in another tab of a full-screen terminal: an orange ring with the number 1 appears, a right click opens its menu, a click opens the list of waiting chats, and after the answer the ring is gone" width="440"></td>
</tr>
<tr>
<td>

**Desktop chats by project**

Find an open Claude or Codex desktop chat by project, name or branch.

[Projects & Recent →](docs/guide/projects.md#projects--recent)

</td>
<td><img src="docs/images/projects.png" alt="Projects & Recent: three projects on the left, five chats with their state, branch and folder on the right" width="440"></td>
</tr>
<tr>
<td>

**A question before a risky push**

Choose which pushes, forced pushes and branch deletions an agent may make only after you confirm.

[Git protection →](docs/guide/git-protection.md)

</td>
<td><img src="docs/images/git-protection.png" alt="Git Protection settings: connected agent profiles and the rules for branches" width="380"></td>
</tr>
<tr>
<td>

**Disk space back from old working copies**

See what each Git working copy takes and, on a Mac, move build caches that are safe to remove to the
Trash.

[Working copies →](docs/guide/projects.md#working-copies)

</td>
<td><img src="docs/images/working-copies.png" alt="Three working copies by size: two have caches that can go to the Trash, the third has local changes" width="380"></td>
</tr>
</table>

**Make it yours.** Every colour and animation, what a row shows, the order and the size can be changed.
[See how it looks →](docs/guide/customizing.md)

| Default, dark mode | Default, light mode | A theme of your own |
|---|---|---|
| <img src="docs/images/look-dark.png" alt="Default theme in dark mode: blue panel" width="250"> | <img src="docs/images/look-light.png" alt="Default theme in light mode: light grey panel" width="250"> | <img src="docs/images/look-own.png" alt="A custom theme: dark navy panel and pastel lamps" width="250"> |

## Install

### On a Mac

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

3. Open Agent Watch and click **Connect Agent →** in the empty widget. Choose Claude Code or Codex and
   press **Install Connection**.
4. **Claude Code:** run `/reload-plugins` in a running session, or start a new one.
   **Codex:** press **Continue →**, then **Trust in Codex…**, or accept the trust prompt in Codex itself. Then
   send a short request; the session appears in the widget.

<img src="docs/images/clip-setup.avif" alt="The empty widget offers to connect an agent; the Tooling page finds Claude Code and installs its hooks, and a session started in a terminal appears in the widget" width="800">

Nothing is written into an agent's configuration until you press an install button. Do you start an
agent with `CLAUDE_CONFIG_DIR` or `CODEX_HOME`? [Connect that folder too](docs/guide/connecting.md#more-than-one-agent-folder).

### On Windows

Agent Watch needs Windows 11 on an x64 processor and no administrator rights. Download
`AgentWatch-<version>-windows-x64-Setup.exe` from
[Releases](https://github.com/glockbender/agentwatcher/releases) and run it. The file has no
publisher's signature, so SmartScreen warns about it: choose **More info → Run anyway**. Then connect an
agent as in steps 3 and 4 above. [What differs from the Mac →](docs/guide/windows.md)

<img src="docs/images/windows-widget.png" alt="The bottom right corner of a Windows desktop: the widget with seven sessions and the account limits, the round Agent Watch icon on the taskbar, and its open menu" width="788">

The Windows app is made with Slint:

<a href="https://slint.dev"><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/MadeWithSlint-logo-dark.svg"><img src="docs/images/MadeWithSlint-logo-light.svg" alt="Made with Slint" height="60"></picture></a>

## What it works with

Claude Code and Codex, in a terminal or in their desktop apps. Every session gets its lamp wherever it
runs; what differs on a Mac is where a click on its row takes you:

| Where the session runs | A click opens |
|---|---|
| Ghostty | The exact tab |
| The Claude or ChatGPT desktop app | That chat in the app |
| Any other terminal or IDE | The app, with all its windows, not the exact tab |

[Background sessions, headless runs and closed terminals →](docs/guide/watching.md#where-a-click-takes-you)

## Guides

| Guide | What is in it |
|---|---|
| [Watch your sessions](docs/guide/watching.md) | The widget, every lamp, the menu, the icon, the beacon, and clips of them at work |
| [Make it yours](docs/guide/customizing.md) | Themes, rows, order and size, each with a clip |
| [Connect your agents](docs/guide/connecting.md) | The first connection and more than one agent folder |
| [Projects, working copies and resources](docs/guide/projects.md) | Find a chat, free disk space, see memory and CPU |
| [Git protection](docs/guide/git-protection.md) | Set it up and choose the rules |
| [Agent Watch on Windows](docs/guide/windows.md) | What differs from the Mac |
| [Privacy, files and uninstalling](docs/guide/privacy.md) | What the app reads, writes and sends, and how to remove it |
| [Troubleshooting](TROUBLESHOOTING.md) | A session does not appear, has no name, or a lamp looks stuck |

## Privacy

Agent Watch reads the agents' own files on your computer and hears from them over a local connection only
your user can open. It contacts GitHub for updates, and Git protection contacts your project's own remote.
To refresh plan limits it can start Claude Code with your sign-in, without sending a prompt.
[The full list →](docs/guide/privacy.md)

## Build from source

On a Mac this requires Xcode 16 or newer, [Task](https://taskfile.dev/) and Rust 1.98.1 installed through rustup with its `clippy` and `rustfmt` components. Liquid Glass needs Xcode 26 and its
macOS 26 SDK; with an older Xcode the widget is frosted instead.

```sh
task verify   # formatting, tests, debug and release builds, app bundle
task dev      # build and open Agent Watch Dev beside the installed app
task dev:git  # run Dev with Git protection in fresh local agent profiles
```

Runtime checks use the macOS and Windows versions installed on the development machines.

How to build and check the Windows app, and other development notes, are in [AGENTS.md](AGENTS.md); project documents, in Russian, are in
[docs](docs/).

MIT — see [LICENSE](LICENSE).
