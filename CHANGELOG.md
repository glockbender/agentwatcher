# Changelog

What changed in each release of Agent Watch, for the person updating it. An installed copy shows
the versions newer than itself in its update window.

## [Unreleased]

### Changed

- After updating on a Mac, macOS may ask once more whether Agent Watch may control Ghostty. Allow it: releases are now signed with one certificate, so later updates should keep the answer.

## [0.10.0] - 2026-12-29

### Added

- **Start at Login** on a Mac opens Agent Watch by itself after you log in. Turn it on in the menu bar icon's menu or in **Settings → General**.
- On Windows, **Start at Login** is also at the top of **Settings → General**, not only in the icon's menu.
- **Program to start** in **Settings → Tooling** lets you choose which copy of Claude Code or Codex Agent Watch starts when it finds several.
  ([More than one copy of an agent](https://github.com/glockbender/agentwatcher/blob/v0.10.0/docs/guide/connecting.md#more-than-one-copy-of-an-agent))

### Changed

- **Projects & Recent** and **Settings** are now one window. The clock and the gear at its top switch between them.
- On a Mac, **Quit** in the Dock icon's menu closes the window and leaves Agent Watch running. To end the app, choose **Quit Agent Watch Completely** in the menu bar icon's menu.
- To ask for your plan's limits or for trust in Codex, Agent Watch starts the desktop app's copy of the agent first. Your own sessions are not affected.

### Fixed

- On a Mac, **Trust in Codex…** is offered also when your only Codex is the one inside the ChatGPT app.
- Installing Agent Watch's Codex hooks again keeps their place, so Codex no longer skips them until you trust them again.
- **Trust in Codex…** waits up to a minute for Codex to answer, because its first start after an update can be slow.

## [0.9.0] - 2026-12-26

### Changed

- After updating, press Remove and then Install beside the Claude Code hooks in Settings → Tooling, also for each Claude folder you added, and start a new session. The hooks then get 10 seconds to answer instead of 3, so a busy computer loses fewer events.
- On a Mac, you can edit `settings.json` by hand while Agent Watch runs. The edit takes effect when you open Settings, show or hide the widget, or change a setting.
- On a Mac, the settings window says when your changes cannot be kept, and under which name it kept a settings file it could not read.
- On a Mac, the widget shows Codex limits read from your chats under its rows, not only in the menu.
- On Windows, a widget with no sessions stays on the screen and says that there are none.
- On Windows, Reset Position and Reset Size also show a hidden widget.
- On Windows, the menu of the Agent Watch icon is dark when your apps are dark.

### Fixed

- On Windows, the update window will show the notes of later versions as formatted text, without Markdown marks.
- On Windows, a mistake in a `settings.json` edited by hand no longer resets your other settings.
- On a Mac, a settings file that cannot be opened is left as it is. Your settings come back when it opens again.
- On a Mac, a press on the widget's edge that does not resize it no longer stops the height from following the sessions.
- On a Mac, Git Protection rules for a repository under `/tmp` take effect.

## [0.8.0] - 2026-12-24

### Added

- Agent Watch runs on Windows 11 (x64), with the widget, the waiting beacon, **Projects & Recent**, account limits, Git Protection and **Settings**.
  ([What differs from the Mac](https://github.com/glockbender/agentwatcher/blob/v0.8.0/docs/guide/windows.md#what-differs-from-the-mac))
- On Windows the installer has no publisher's signature, so SmartScreen warns about it: choose **More info → Run anyway**.
- An Agent Watch icon stands in the Dock while **Settings** or **Projects & Recent** is open. A click on it brings back the window you used last.
- A right click on the waiting beacon offers **Reset Beacon**, which clears the open questions of all Codex chats at once.
  ([The waiting beacon](https://github.com/glockbender/agentwatcher/blob/v0.8.0/docs/guide/watching.md#the-waiting-beacon))
- **Trust in Codex…** in **Settings → Tooling** and **Settings → Git Protection** shows Agent Watch's hooks and, after your yes, has Codex trust them.

### Changed

- After updating, uninstall the Agent Watch plugin in your JetBrains IDE if you have it (**Settings → Plugins**): Agent Watch no longer uses it. A click on a session in a JetBrains terminal brings the IDE forward, not the exact tab.
- **Settings → Git Protection** applies the push level you chose to every push an agent makes. If you set **Push → Default** to **Confirm** only to avoid typing the repository name, set it back to **Allow**: ordinary pushes then need no window.
- Git Protection refuses Codex a shell left open for typed commands, because what is typed there cannot be checked. Codex is told to run each command separately.
- The window that confirms a Git operation is in English.
- A narrow widget leaves out whole parts of a row instead of cutting them. The count of hidden sessions stands beside the **Projects** and **Settings** buttons.

### Fixed

- A click on a terminal Codex session finds its application again with recent Codex versions, which run every session in one background server.
- A Codex session stopped by a usage limit or an error no longer looks as if it were working.
- A click on a background Claude Code session opens it when it belongs to an agent folder you added.
- Git Protection sees pushes it used to miss, such as one started inside a container or handed to a shell as text.
- **Forget Folder** also takes the Git Protection hook out of that folder.
- The sample rows in **Settings** are no longer empty on macOS 26.
- **Settings** opens on the desktop you are on instead of taking you back to the one it was last used on.

## [0.7.0] - 2026-12-08

### Added

- **Settings → Git Protection** lets you edit the **Default** and **Protected branches** rules for all repositories, after a confirmation.
- `Reset Beacon` in the waiting chats list turns off the beacon for Codex questions you have already seen. A regular message in that chat does the same.

### Changed

- The beacon ring and the medium widget open **Recent** in **Projects & Recent** with the **Waiting for you** filter, which lists every waiting chat.

### Fixed

- Git Protection refuses a push whose folder is set by a variable or a command, such as `D=<repo>; cd $D && git push`.
- Git Protection recognizes Git spelled in any case, such as `GIT push -f`, and `head` as the current branch.
- Cleaning build caches no longer fails on the whole Mac while a program holds a revoked terminal or device.

## [0.6.0] - 2026-11-28

### Added

- **Projects & Recent** groups Claude Code and Codex chats by repository. Search by branch or chat name and reopen a conversation.
- The Notification Center widget opens **Projects & Recent**. The medium widget also opens the waiting list and Settings.
- **Settings → Working Copies** shows disk use by Git working copy and lets you move eligible build caches to the Trash.
- **Usage profiles** shows recorded account limits and available reset times for the default Claude profile and configured Codex profiles.
- **Settings → Resources** shows memory and CPU use for agents and the Mac. Add **Memory & CPU** to a row for session figures.

### Changed

- After updating, if you connected the Claude status-line relay, restore your original command before deleting the relay or Agent Watch support folder.
  [Restore the status-line command](https://github.com/glockbender/agentwatcher/blob/v0.6.0/TROUBLESHOOTING.md#claude-still-runs-the-agent-watch-status-line-relay).
- **Settings → Git Protection** shows hook status by profile. One switch controls all profiles. Turning protection off requires confirmation and keeps the installed hooks.
- **Force Push** and **Delete Remote Branch** have separate rules. Preview the check for a branch or set a stricter rule for one repository.
- **Settings → Menu Bar** can show Claude and Codex account limits and memory and CPU use for agents and the Mac.

### Removed

- Agent Watch’s Claude status-line integration. Claude Code provides the account limits.

### Fixed

- The settings toolbar stays clear of scrolling text.

## [0.5.0] - 2026-11-22

### Added

- Git protection: **Settings → Git Protection** installs a hook in each Claude and Codex profile
  that asks you before a risky push, such as deleting a protected branch.
- The waiting beacon lists the chats waiting for your reply; click it and choose one to open that
  chat in desktop Claude or Codex.
- The waiting beacon can also show on windowed desktops: choose **All modes** in
  **Settings → Waiting Beacon**.

### Changed

- After updating, if you use Mothership Git protection, install the hook for each profile in
  **Settings → Git Protection** and trust it in Codex before updating Mothership.
- After updating, turn on the waiting beacon in **Settings → Waiting Beacon** if you want it: it
  replaces the full-screen dot and is off by default.
- The waiting beacon lights only while a chat waits for your reply, not while a session works.

## [0.4.0] - 2026-10-10

### Added

- The update window lists what changed in every version since yours, with a progress bar and a
  Cancel button.
- Tooling covers an agent's other folders (`CLAUDE_CONFIG_DIR`, `CODEX_HOME`): Add Folder… installs
  the hooks there, and those sessions show up
  ([how it looks](https://github.com/glockbender/agentwatcher/blob/v0.4.0/README.md#more-than-one-agent-folder)).
- A click on a Codex session running in a terminal brings its tab forward, as it does for Claude.

### Changed

- Tooling is a page in Settings instead of a separate window; Connect Agent → in the empty widget
  opens it.
- Check for updates automatically replaces Check for updates on launch: it checks at launch and
  once a day.

### Fixed

- The full-screen dot shows over a full-screen terminal with tabs, such as Ghostty.
- Text the widget showed before no longer shows faintly through its background.

## [0.3.0] - 2026-10-08

### Added

- The app checks for a newer release at launch and installs it when you agree.
- A disk image for the first install: open it and drag Agent Watch to Applications.
- A guide from an empty widget to a connected agent.
- Themes: colours, the panel, the lamps and their movement, edited in Settings with live
  examples. Liquid Glass on macOS 26.
- A menu bar icon that shows whether anything waits for you.
- The menu lists every session, so you can switch to one without the widget.
- On a full-screen display, where the menu bar hides, a small dot in the top corner shows that a
  session needs you or is working.
- A key combination that shows and hides the widget from anywhere.
- Your choice of the widget's size, what a row shows, and the order of sessions in the widget and
  the menu.
- A Claude session shows the name you gave it; an MCP server's question shows on its row.
- A session whose terminal was closed is marked, and a click on it offers to end its agent.
- A click on a background session attaches it in a Ghostty tab.
- Headless runs (`claude -p`, the Agent SDK, `codex exec`) stay hidden unless Show headless runs
  is on.

### Changed

- Settings is one window with a page per subject, General first.
- A click on a row raises only the window with the session's tab, or opens a desktop client's own
  session.
- A Claude rate limit shows as paused, and a session that sends nothing counts as inactive.

### Fixed

- A resumed session no longer leaves a second row behind.
- The agent's own helper processes no longer show up as sessions.

## [0.1.0] - 2026-09-11

First public build.
