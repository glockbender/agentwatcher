[← Agent Watch](../../README.md)

# Watch your sessions

The widget, the menu, the menu bar icon and the waiting beacon show the same sessions. Use the ones that suit you: the widget can be hidden, and the beacon is off until you turn it on. The
pictures in the guides show macOS; [Agent Watch on Windows](windows.md) says what differs.

## The widget

<img src="../images/widget.png" alt="The widget with seven sessions: two need you, three are working, one is done and one is quiet" width="380">

Every session is one row in a small floating window that stays above your other windows. Click a
row to go back to that session's terminal tab; hover it for details. `⌥⌘W` shows or hides the
widget; change the shortcut in **Settings… → General**.

### What the lamps mean

<img src="../images/lamps.gif" alt="One row per lamp, each blinking at its real speed: working, planning, waiting for a subagent, needs your answer, done, started, failed, usage limit reached, no signal, terminal closed, closed" width="324">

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

## The menu

<img src="../images/menu.png" alt="Agent Watch menu with sessions, Claude and Codex account limits and Mac memory and CPU" width="505">

If you would rather not have a window on screen, hide the widget: the menu bar icon's menu lists the
sessions in the widget's order — by default only those that need you and the finished ones — and
choosing one is the same as clicking its row. **Show Widget** or **Hide Widget** stays at the same
place in the menu. In **Settings… → Menu Bar**, choose which sessions to list and which optional
details to show. **Start at Login**, in the menu and in **Settings… → General**, opens Agent Watch by
itself after you log in; it is off until you turn it on. Available account limits for the default Claude and Codex profiles share one
line below the status counts; the widget writes the same limits under its rows, a line for each. Agent and Mac memory and CPU use the readings from **Settings… →
Resources** and stay unavailable until you turn on **Watch what agents use** there.

<img src="../images/clip-menu.avif" alt="The menu shows who needs you; choosing that session opens its terminal tab, and after the answer the menu shows it done" width="800">

## The menu bar icon

The icon changes colour as soon as a session starts waiting for you, so you notice it even with
the widget hidden.

<img src="../images/clip-icon.avif" alt="A terminal right below the menu bar: the sphere turns blue while the session works, orange while it asks for approval, and green once it is done" width="640">

It comes in two styles, chosen in **Settings… → Menu Bar**:

| Sphere (default) | Counts |
|---|---|
| <img src="../images/menubar-sphere.png" alt="Sphere icon with a patch of colour for each state" width="38"> | <img src="../images/menubar-counts.png" alt="Counts icon: 2 need you, 3 working, 1 done, 1 idle" width="67"> |

<img src="../images/clip-counts.avif" alt="The same scene with the Counts icon: the one session moves from done to working, to needs you, and back to done" width="640">

## The waiting beacon

An orange beacon appears when a chat is waiting for your reply. It is off until you turn it on in
**Settings… → Waiting Beacon**, where you also resize it and choose its position. **Full screen only**
shows it over full-screen apps; **All modes** shows it on windowed desktops too.

Click the ring to open **Recent** with the **Waiting for you** filter selected, then choose a chat.
Right-click the ring for its menu: **Reset Beacon** puts out the signal of Codex questions you have
skipped, and **Waiting Beacon Settings…** opens its settings.

<img src="../images/clip-beacon.avif" alt="A question comes up in another tab of a full-screen terminal: an orange ring with the number 1 appears, a right click opens its menu, a click opens the list of waiting chats, and after the answer the ring is gone" width="640">

## Notification Center widgets

Click the date and time to open Notification Center, choose **Edit Widgets**, and add **Agent Watch**.
The small widget opens **Projects & Recent**. The medium widget also has shortcuts to
the **Waiting for you** filter in **Recent** and to **Settings**. Both widgets work when the menu bar icon is hidden.

## Where a click takes you

Claude Code and Codex, in a terminal or in their desktop apps. Every session gets its lamp wherever
it runs; what differs is where a click on its row takes you.

| Where the session runs | A click on its row |
|---|---|
| **Claude Code or Codex in Ghostty** | Brings forward the exact tab. macOS asks once for Automation permission. A Codex tab is found once Codex has named the thread, after its first answer |
| **Claude desktop app** | Opens that session in the app |
| **Codex in the ChatGPT desktop app** | Opens that thread in the app |
| **Claude Code sent to the background** (`/bg`) | Opens `claude attach` for it in a new Ghostty tab |
| **Claude Code or Codex in any other terminal or IDE**: Terminal, iTerm2, VS Code, a JetBrains IDE | Brings that app forward with all its windows, not the exact tab |

A click on a Codex row can also do nothing, when Agent Watch cannot tell which terminal shows the
session: see [Troubleshooting](../../TROUBLESHOOTING.md#a-codex-session-stays-after-you-quit-it-or-a-click-on-it-does-nothing).

If a terminal was closed and its agent kept running, the click asks whether to end that agent.

Runs without a window — `claude -p`, Agent SDK runs and `codex exec` — are hidden by default,
because the program that started one usually shows it already. **Settings… → General → Show
headless runs** lists them; a click on one offers to end it.
