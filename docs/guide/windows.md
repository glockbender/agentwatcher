[← Agent Watch](../../README.md)

# Agent Watch on Windows

Agent Watch needs Windows 11 on an x64 processor and no administrator rights.

## Install

1. Download `AgentWatch-<version>-windows-x64-Setup.exe` from
   [Releases](https://github.com/glockbender/agentwatcher/releases) and run it. The file has no
   publisher's signature, so SmartScreen warns about it: choose **More info → Run anyway**.
2. The app starts by itself, and later from the Start menu. Click the empty widget to connect an
   agent, then continue as in [Connect your agents](connecting.md).

## What differs from the Mac

The widget, its themes, the card, the waiting beacon, **Projects & Recent**, account limits, Git
protection, updates and all pages of **Settings…** work as on a Mac. What differs:

- **The icon** is in the notification area, at the right end of the taskbar. It is always the
  sphere, and it does not move. A left click opens **Projects & Recent**, a right click the menu. Its
  settings are on the **Tray Icon** page.
- **`Ctrl+Alt+W`** shows or hides the widget. Opening Agent Watch again also shows it, not
  **Projects & Recent**.
- **Start at Login** is in the tray menu, off until you turn it on.
- **The theme editor** has no panel material, highlight or menu marks and no motion for the icon:
  Windows does not draw them.
- **A click on a row** brings forward the Windows Terminal window or the console the agent runs
  in, but does not choose the tab. A Claude Code session sent to the background (`/bg`) opens in a
  new console with `claude attach`. A desktop chat opens in its app, Claude or Codex. The terminals
  inside VS Code and JetBrains IDEs have not been tried.
- **A closed terminal** takes its agent with it, so the row closes and no question follows.
- **Agent Watch has no** Notification Center widgets on Windows and no cleanup in **Working Copies**: that page shows what takes the space and leaves the removal to you.
- **App state** lives in `%APPDATA%\AgentWatch\`, and the agents' files are the ones named in
  [Privacy and files](privacy.md), in your user folder. Git protection also writes
  `rules\agent-watch-git.rules` into a Codex folder: it lets Codex start Agent Watch's push tool
  outside its sandbox, where the tool can ask you to confirm.
- **Git protection with Claude Code** needs Claude Code 2.1.334 or newer: an older one may run the
  command when the check itself fails.
- **Accept confirmations typed by other programs**, on the **Git Protection** page, lets voice control
  and remote-input tools answer the confirmation window, and with them any program of your account:
  it could then confirm any Git command for an agent. It is off until you turn it on.
- **An agent inside WSL** is not connected: it keeps its own folders there, and Agent Watch writes only
  into those of your Windows account.

## Uninstall

To uninstall, remove **Agent Watch** in **Windows Settings → Apps → Installed apps**. It takes its
hooks out of Claude Code and Codex, also in the folders you added. Your settings stay; to forget
them too, move `%APPDATA%\AgentWatch\` to the Recycle Bin.
