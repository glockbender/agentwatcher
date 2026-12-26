[← Agent Watch](../../README.md)

# Connect your agents

How Agent Watch gets its signals from Claude Code and Codex, and what to do when you use more than one agent folder.

## The first connection

<img src="../images/connect-choose.png" alt="The guide in Tooling: Claude Code and Codex are found on this Mac, and each has a Set Up button" width="570">

1. Open Agent Watch. The empty widget offers **Connect Agent →**, which opens a short guide in
   **Settings… → Tooling**. Choose Claude Code or Codex and press **Install Connection**.
2. **Claude Code:** run `/reload-plugins` in a running session, or start a new one.
   **Codex:** press **Continue →**, then **Trust in Codex…**, also in **Tooling** itself, which shows the hooks and
   asks you first, or accept the trust prompt in Codex itself. Then send a short request; the
   session appears in the widget.

Nothing is written into an agent's configuration until you press an install button. Connect the
other agent later in **Settings… → Tooling**. The widget shows input tokens for Claude and can show
the percentage of the context window used for Codex.

## More than one copy of an agent

This part is about macOS. Agent Watch starts Claude Code to ask for your plan's limits, and Codex when you press
**Trust in Codex…**. Neither start sends a prompt. If the desktop app brought its own copy and
you also installed one for the terminal, Agent Watch starts the desktop app's. To use another,
choose it under **Program to start** in the agent's section of **Settings… → Tooling**. The list
is there only when more than one copy was found. The sessions you run are not affected.

## More than one agent folder

If you start an agent with `CLAUDE_CONFIG_DIR` or `CODEX_HOME` — for example, one folder for a work
account and one for a personal account — that agent reads hooks only from the folder it names, not
from `~/.claude` or `~/.codex`. Its sessions do not appear until Agent Watch has hooks there too.

1. In **Settings… → Tooling**, press **Add Folder…** in the agent's **Other folders** row and
   choose the folder. It gets its own row, such as **Hooks in ~/.claude-work**.
2. Press **Install** in that row. Add as many folders as you use, each with its own row.
3. **Claude Code:** start a new session with that folder. **Codex:** start it with that folder and
   accept its prompt to trust the hooks; trust given in one folder does not count for another.

<img src="../images/clip-folders.avif" alt="On the Tooling page, Add Folder adds ~/.claude-work and then ~/.claude-personal as rows of their own, and Install in each row installs the hooks there" width="800">

Agent Watch reads the sessions of every listed folder. **Forget Folder** takes the hooks out of
a folder and removes it from the list.
Details, in Russian: [installing into the agents](../agent-install.md).
