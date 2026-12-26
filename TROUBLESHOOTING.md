# Troubleshooting

Situations that look like a bug in Agent Watch, why they happen, and what to do.

Each entry says which version it was checked on. Claude Code, Codex, macOS and Windows change without
notice, so on a newer version an entry may no longer be true.

## A Claude session shows `[still no name]`

**Why:** Claude Code names the session, not Agent Watch. After the first prompt of 10 or more
characters, Claude Code asks a model for a short title; your terminal tab shows the same title.
Shorter prompts, such as `show doc`, and slash commands do not count. Claude Code gives no titles
at all when `CLAUDE_CODE_DISABLE_TERMINAL_TITLE` is `1`, `true`, `yes` or `on`.

**What to do:** Send a prompt of 10 or more characters. Or name the session yourself: `/rename
<name>` in the session, or `claude --name <name>` when you start it. If a session has both names,
Agent Watch shows yours.

**Checked on:** Claude Code 2.1.284. Tested: the 10-character rule. Read in Claude Code's code but
not tested: slash commands and the environment variable.

## A session stays after you closed its Ghostty tab

**Why:** Ghostty sometimes removes a closed tab but keeps the terminal behind it, so the agent in it
keeps running. The tab is gone from every window, so a click has nothing to bring forward.

**What to do:** Click the row. The widget asks whether to end the broken session. Choose **End**
to end the agent and the shell of the closed tab. The row disappears after the agent exits. The
conversation is kept, and `claude --resume` continues it in a new tab.

**Checked on:** Ghostty 1.3.1, Claude Code 2.1.284. Seen once. Why Ghostty keeps the terminal is
not known.

## No session appears, and Tooling says "nothing has arrived yet"

**Why:** The connection is installed, but the agent has not loaded it. Claude Code loads plugins
when a session starts. Codex runs new hooks only after you trust them.

**What to do:** Claude Code: run `/reload-plugins`, or start a new session. Codex: accept its
prompt to trust the hooks, or press **Trust in Codex…** in **Settings… → Tooling**, when
it is there. Then start a new session and send a request.

**Checked on:** Codex 0.180.0-alpha.5 and 0.174.0-alpha.17 on Windows 10.0.22621, for
**Trust in Codex…**; Codex 0.179.0 on macOS 27.2 for its list of hooks only. The rest: not recorded.

## No session appears for an agent started with `CODEX_HOME` or `CLAUDE_CONFIG_DIR`

**Why:** An agent started with one of these variables reads hooks only from the folder it names,
not from `~/.codex` or `~/.claude`. Agent Watch installs its hooks only into the folders it knows:
the default one and the ones you add.

**What to do:** In **Settings… → Tooling**, press **Add Folder…** in that agent's **Other folders**
row, choose the folder, then press **Install** in its new row. Codex: start it with that folder and
accept its prompt to trust the hooks; trust given in `~/.codex` does not count for another folder.
Claude Code: start a new session with that folder.

**Checked on:** Codex 0.153.4, 0.161.0 and 0.162.0, Claude Code 2.1.294 (`claude -p` only). Not
checked: trusting the hooks through Codex's own prompt. The check ran them with
`--dangerously-bypass-hook-trust`.

## No session appears, and Tooling says "Hooks missing" or "Points to a program that is gone"

**Why:** Agent Watch's entries in the agent's configuration are incomplete, or point to a program
that no longer exists.

**What to do:** Press **Repair** or **Point at this build** in Tooling.

**Checked on:** not recorded.

## Tooling says "The file exists but cannot be read"

**Why:** The file has an error, for example invalid JSON. Agent Watch does not change a file it
cannot read, so it cannot damage your settings.

**What to do:** Fix or move the file that **Settings… → Tooling** names, then open that page again.

**Checked on:** not recorded.

## A theme you added is not in the list

**Why:** Agent Watch could not read its file: it is not JSON, a value in it has the wrong type, or
a lamp in it lacks one of its four fields.
A file whose theme is called `Default` is listed as `Default (file)`, because the built-in theme
keeps that name.

**What to do:** **Settings → Appearance** names the file and what was wrong. Fix it in the Themes
folder (**Your Themes → Show Theme Folder**), or ask whoever shared the theme to export it again,
and use **Import…**. The folder is read again each time the settings window opens and each time it
shows Appearance, Edit Theme or Your Themes.

**Checked on:** macOS 15.3.1.

## The widget is frosted, though its material is Glass

**Why:** Liquid Glass comes with macOS 26. On an older macOS, or in a build made without the
macOS 26 SDK, the widget draws Glass and Clear glass as frosted.

**What to do:** Nothing is broken. On macOS 26 the same theme draws glass. The settings mark both
glass materials `(macOS 26)` where they cannot be drawn.

**Checked on:** macOS 15.3.1; what macOS 26 draws was read in the code, not seen.

## Arrow keys skip the sessions in the menu

**Why:** The sessions in the menu are one scrolling list, and macOS keeps every arrow key that can
move its own highlight. While there is a menu line above or below, the arrow goes there, and the
list never receives it. Agent Watch therefore marks the list as a line the arrows step over, so
they go straight from the line above it to the line below.

**What to do:** Choose a session with the pointer: hover over it and click, or scroll the list with
the trackpad. **Settings… → Menu Bar → Sessions before scrolling** sets how many sessions show
before the list scrolls.

**Checked on:** macOS 15.3.1.

## A part ticked in Rows is missing from a row

**Why:** The widget is too narrow for everything the row was asked to show. It shortens the name
first, then leaves out the words beside it — branch, project, model — and only then symbols, so that
no figure is ever cut in half. A busy session gives up more than a quiet one beside it.

**What to do:** Drag an edge of the widget to make it wider, choose a smaller size, or untick the parts
you need least. Hover over the row: the card does not depend on the width. Memory
and CPU are on it when **Resources** has them switched on for the card.

**Checked on:** not recorded.

## No question mark on the row while an MCP server asks you something

**Why:** Two things have to be in place, and updating Agent Watch brings neither by itself. Claude
Code reports the question only to a hook registered for it, and hooks installed by an earlier
version do not include that one. And a row shows the counters saved in your settings: a kind of
counter added to the app later is not on your saved list until you tick it.

**What to do:** In **Settings… → Tooling**, press **Repair** for Claude Code, then run
`/reload-plugins` in the sessions that are open, or start new ones. In **Settings… → Widget →
Rows**, open the menu beside **Counters** and tick **MCP server questions**.

**Checked on:** Claude Code 2.1.293, with a test MCP server: after Repair and the tick, a new
session's question showed the question mark on its row until it was answered.

## A `claude -p` or `codex exec` run has no row

**Why:** Agent Watch hides headless runs by default: `claude -p`, Agent SDK runs and `codex exec`.
A program usually starts them, and the session that started one shows the work in its own row. A
question such a run asks goes to that program, not to you.

**What to do:** To see them, open Settings → General and turn on **Show headless runs**. Runs that
are already going appear at once. A `codex exec --ephemeral` run has no row even then: it writes no
transcript, and without one Agent Watch cannot tell it from the session Codex runs to name a thread.

**Checked on:** Claude Code 2.1.293, Codex 0.153.4; `--ephemeral`: Codex 0.162.0.

## A click on a Codex session brings Ghostty forward, but not its tab

**Why:** Agent Watch finds a Ghostty tab by the thread's name, which Codex writes into the tab
title, as in `Fix the build | my-project`. Codex names a thread only after its first answer, and
sometimes not at all. Until then the title shows only the project folder, so no tab can be told
apart, and the click brings forward all Ghostty windows instead. A `[tui].terminal_title` setting
in `~/.codex/config.toml` without `thread-name` leaves the name out of the title for good.

**What to do:** Wait for the first answer, then click again. If you set `[tui].terminal_title`,
keep `thread-name` in it; without the setting, Codex includes it.

**Checked on:** Codex 0.161.0.

## A Codex session stays after you quit it, or a click on it does nothing

**Why:** `codex` in a terminal is only a window onto a background server that runs the sessions of
every terminal. When you quit, a turn that is still going runs to its end, and Codex reports the
end of an idle session about a minute later. Codex also does not say which terminal shows a
session. Agent Watch looks for a `codex` started in the session's folder, and a click does nothing
when there is none, or when two different apps each have one.

**What to do:** Wait a minute, or dismiss the row. To make clicks exact, continue a session with
`codex resume <session id>`, or start Codex with `codex --no-daemon`: it then runs the session
itself, and the row ends with it.

**Checked on:** Codex 0.179.0. Older versions, such as 0.161.0, ran the session in the terminal.

## A Claude app session appears as soon as you open it

**Why:** The Claude desktop app runs each of its sessions as a separate Claude Code process, and it
starts that process when you open the session in its sidebar, before you send anything. The session
starts there, so its row appears. When the process stops, the row closes: archiving the session or
quitting the app stops it, and the app can also stop the process of a session you have not used for
a while, even though the session stays in its sidebar.

**What to do:** Nothing. The row is a real session, ready to work. When you send a message in a
session whose row has closed, the app starts the process again under the same session, and the row
comes back.

**Checked on:** Claude.app 2.26454.0 with Claude Code 2.1.289. Tested: opening a session starts it,
archiving ends it, and a continued session keeps its identifier. Read in the app's code but not
seen: the app stopping an unused session on its own.

## A Codex thread in ChatGPT shows a few MB beside Claude sessions of hundreds

**Why:** In ChatGPT.app every Codex thread runs inside one shared `codex app-server` process, and
its MCP servers run under that process too. Nothing in that process says which part belongs to
which thread, so a thread's row counts only the commands that thread started. A Claude session has
an agent process of its own, so its row counts the agent and its MCP servers as well. The thread's
hover card says "Commands only", and its last line, "The app with all its chats", gives the memory
and CPU of the whole desktop app: its windows, the shared process and every thread's commands. A
command is found by the thread id in its environment, and some
programs that come with macOS, `/bin/zsh` and `/bin/sleep` among them, do not show their
environment to other programs. So a command made only of such programs counts in the shared process, and the
thread can show 0 MB while it runs. On Windows the environment of other programs is not read at all,
so there such a thread's row shows no figure and its card has only the line about the whole app.

**What to do:** Nothing is wrong. To see the shared process, open **Settings › Resources**: the
line "Agents" counts every session together with ChatGPT's `app-server` and its MCP servers, and
"Claude and ChatGPT apps" counts the apps' own windows and helpers.

**Checked on:** ChatGPT.app 26.1117.31558.

## Claude's limits under the widget are an hour old, or missing

**Why:** Agent Watch reads the limits Claude Code itself saves after asking the server. Claude Code
asks only when you type `/usage`, about once a day on its own, or when Agent Watch starts it to ask.
Agent Watch does that at most once every 30 minutes, and only while a Claude session is working:
each such run counts as a Claude Code session in your organisation's usage metrics. With no session
working, the figures stay as they were, and "upd" (updated) says when they were taken. Limits are missing
when Claude Code is signed in with an API key, Bedrock or Vertex, which have no plan limits, and
when Agent Watch found no Claude Code it could start.

**What to do:** Type `/usage` in any Claude session: the line updates within 15 seconds while a
session is working.

**Checked on:** Claude Code 2.1.326.

## Settings says "The settings file cannot be opened or written, so changes are not kept."

**Why:** `settings.json` in Agent Watch's folder is there, but the system does not let the app open or
change it: your account may not have the right to, or, on Windows, another program may hold the file
open. Your settings may be in it, so the app leaves the file alone. It works with the settings it had,
or with the default ones after a launch.

**What to do:** On a Mac, in Finder choose **Go → Go to Folder…**, open
`~/Library/Application Support/AgentWatch` and give yourself **Read & Write** for `settings.json`
in **File → Get Info**. Then go back to the settings window: your settings are back. On Windows close
every program that has `settings.json` open, a text editor first of all. If that does not help, press
**Win+R**, open `%APPDATA%\AgentWatch`, and in **Properties → Security** of the file give your account
the right to change it. Then open **Settings** again from the menu of the icon by the clock.

**Checked on:** not recorded.

## Settings says "The settings file could not be read, so Agent Watch kept it as …"

**Why:** `settings.json` was edited by hand and is no longer valid JSON; one extra comma is enough.
The app cannot tell what the edit meant, so it keeps the file under the name in the message and
writes a new one: from the settings it had, or from the default ones when the edit was made before a
launch.

**What to do:** Open the app's folder. On a Mac, in Finder choose **Go → Go to Folder…** and open
`~/Library/Application Support/AgentWatch`; on Windows press **Win+R** and open
`%APPDATA%\AgentWatch`. Open the copy in a text editor. Quit Agent Watch,
put the values you want from the copy into `settings.json`, and start the app again. The message
goes away at that launch.

**Checked on:** not recorded.

## Claude Code says a hook of the "agent-watch" plugin didn't answer in time

**Why:** Before each action Claude Code starts a small program that tells Agent Watch about it. On a
very busy computer that program may not start or finish within its limit, and Claude Code stops
waiting. The words "didn't check this action" are Claude Code's own for any such hook: this one
checks nothing and blocks nothing. The action goes on, and at worst the widget does not show it.

**What to do:** Nothing, if it is rare. If it repeats, look at what loads the computer. Hooks
installed by version 0.8.0 or earlier have a limit of 3 seconds: press **Remove** and then
**Install** beside the Claude Code hooks in **Settings → Tooling** to get 10 seconds, also for each
Claude folder you added, and start a new session.

**Checked on:** Claude Code 2.1.354.

## Claude still runs the Agent Watch status-line relay

**Why:** A previous version of Agent Watch set `statusLine.command` to run `statusline-relay.sh`.
The relay still runs your original command. Its call to Agent Watch is ignored.

**What to do:** If `statusLine.command` in `~/.claude/settings.json` still points to the relay, find
`original-command.txt` in the same folder as the relay. The usual folder is
`~/Library/Application Support/AgentWatch/`. Set `statusLine.command` to the saved command,
encoded as a JSON string, and keep the other status-line options. If the file is empty, remove the
`statusLine` entry. If the file is missing, recover the original entry from a
`settings.json.agentwatch-backup-*` made before you connected the relay. Restart Claude Code to
apply the edit.

**Checked on:** not recorded.

## Codex still looks as if it waits after you approved a command

**Why:** Codex says when it asks for your approval, but not when you answer. Agent Watch learns that
the wait is over from what comes next: the end of the command or of the turn. A long command you
approved therefore keeps the waiting lamp on while it runs.

**What to do:** nothing. The lamp changes when the command ends.

**Checked on:** Codex 0.174.0-alpha.17 on Windows 11. On macOS only existing
transcripts of the desktop app were read, Codex 0.144.5 and 0.169.0-alpha.11.1: 31 commands that
asked for more rights. They record the end of a command and no answer; whether anybody was asked is
not visible in them.

## The waiting lamp stays on after Skip in Codex

**Why:** Codex can keep working while one of its questions is open. In the checked desktop
version, Skip changes the interface without recording an answer or a dismissal in the session
transcript or updating the question in the local history database. A manual Skip test with
OpenTelemetry logs, metrics and traces enabled produced no separate Skip or dismissal event.
The interface has its own analytics event for skipping a question; that analytics stream was
not intercepted in this test. The installed handler and both outgoing analytics envelope builders
omit the chat and question identifiers. The analytics session identifier belongs to the app,
not the chat, so capturing that event alone cannot identify which row to clear.
The exact chat and question were observed inside the interface handler during a manual Skip,
using a temporary debugger; this is a diagnostic result, not an implemented integration.

**What to do:** Right-click the waiting beacon and choose `Reset Beacon`: it clears the open
questions of all Codex chats. To clear one chat, open the waiting chats list, right-click the chat
and choose `Reset Beacon` there. Permission requests and Claude chats stay. Sending a regular text message in the same chat also clears the signal for
earlier questions. A new question lights the beacon again. Continued work and the end of a
turn leave the beacon on.
The [investigation report](docs/research/codex-question-skip.md) records the completed checks
and links to the [request for a supported event](https://github.com/openai/codex/issues/44648#issuecomment-7149227298).

**Checked on:** Codex Desktop 26.1117.31558 with Codex 0.171.0-alpha.13, and Codex Desktop
26.1120.41243 with Codex 0.171.0-alpha.13.2. Manual Skip, database and OpenTelemetry export:
2026-11-21, on the older version. Analytics functions executed offline and a live manual Skip
captured through a conditional DevTools breakpoint: 2026-11-25, on the newer version.
Database and OpenTelemetry export were not retested on the newer version.

## Every agent push asks for a confirmation

**Why:** **Push → Default** in **Settings… → Git Protection → Branch rules** is **Confirm**.
**Default** covers every branch without a rule of its own, so each push to a working branch asks
for one press. Agent Watch applies the level the settings show; only **Allow** lets an ordinary
push run without a window. No push at **Confirm** asks for the repository name.

**What to do:** To confirm only pushes to `main` and `master`, set **Default** to **Allow** and keep
**Protected branches** at **Confirm**. **Preview a Branch** shows which rule applies to a branch.

**Checked on:** not recorded. Tests with local repositories cover `AgentWatchGit push` with these
settings; a live Claude Code or Codex session has not been tried yet.

## The agent says a Git push is "forbidden by branch rule"

**Why:** The effective rule in **Settings… → Git Protection → Branch rules** is **Block**.
Each operation has its own rules for push, force push and remote deletion. The first matching
pattern applies, with protected-branch defaults and any stricter repository rule also considered.
A blocked operation is refused before a confirmation window opens.

**What to do:** Select the operation and open **Preview a Branch**. Enter the branch and choose
its repository to see which rule applies. You can run the operation yourself in a terminal or
change the applicable rule and retry.

**Checked on:** not recorded. Tests with local repositories cover the hook and `AgentWatchGit
push`; a live Claude Code or Codex session has not been tried yet.

## Agent Watch keeps running after Quit in the Dock

**Why:** the Dock icon is there only while a window of Agent Watch is open, so **Quit** in its menu
closes the window. The widget, the beacon and the menu bar icon stay, and your agents are still
watched.

**What to do:** choose **Quit Agent Watch Completely** in the menu of the menu bar icon.

**Checked on:** macOS 26.6.2.

## The widget hides or shows when I type AltGr+W on Windows

**Why:** Windows reports AltGr as Ctrl and Alt held together, so on a layout with AltGr (French,
German, Polish and others) AltGr+W is the widget's shortcut, Ctrl+Alt+W. Windows hands the press
to Agent Watch, and a character that layout puts on AltGr+W is not typed.

**What to do:** Open **Settings… → General → Shortcut**, click the field and press another
combination, for example Ctrl+Shift+W, or press **Clear** to have none.

**Checked on:** Windows 10.0.22621, keys sent by scan code in Windows Sandbox.

## Windows warns about the installer

**Why:** The installer is not signed by a publisher Windows knows, so SmartScreen says that Windows
protected your PC.

**What to do:** Check that you downloaded the file from the project's
[Releases](https://github.com/glockbender/agentwatcher/releases) page. Then choose **More info → Run
anyway**. Updates the app installs itself are checked against its own signature.

**Checked on:** not recorded.

## The Agent Watch icon is not on the Windows taskbar

**Why:** Windows 11 puts the icon of a new app behind the arrow (`^`) at the right end of the
taskbar.

**What to do:** Click the arrow and drag the icon onto the taskbar. Or turn it on in **Windows
Settings → Personalization → Taskbar → Other system tray icons**.

**Checked on:** not recorded.

## On Windows a click brings the terminal forward, but not the tab

**Why:** Windows Terminal has no way to tell another program which tab an agent runs in. Agent Watch
brings the right window forward and leaves the tab as it was.

**What to do:** Choose the tab yourself. An agent in a window of its own is reached with one click.

**Checked on:** Windows Terminal 1.25.3131.0, Windows 10.0.22621.
