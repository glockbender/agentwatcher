[← Agent Watch](../../README.md)

# Privacy, files and uninstalling

What Agent Watch reads, writes and sends, and how to remove all of it.

## What it reads, writes and sends

- Session monitoring sends events over a local socket (a named pipe on Windows) only your user can
  open. When the app is
  closed, monitoring lets the agent continue. Git protection runs on demand and can still ask
  for confirmation while the app is closed.
- For names, branch and context size the app reads the agent's own files on disk, such as the
  Claude transcript and the Codex thread index. **Read transcripts** in
  **Settings… → General** sets how often it reads transcripts, or turns that off.
- It writes `~/.claude/skills/agent-watch/` for Claude, its own entries in `~/.codex/hooks.json`
  for Codex, and the same in every other folder you add. Where you enable Git protection, it writes
  a `PreToolUse` entry in that profile. **Trust in Codex…** starts Codex for a moment, and after
  your yes Codex notes the trust in its own `config.toml`. App state lives in `~/Library/Application Support/AgentWatch/`.
- The updater contacts GitHub to check for and download releases; **Settings… → General** turns the
  automatic checks off. When handling a push, the Git
  tool contacts the project’s configured remote to check its refs and perform an approved change.
- While a Claude session is working, Agent Watch can ask Claude Code for updated plan limits
  using the sign-in for its default profile. It does this at most once every 30 minutes when
  the last reading is stale. The request sends no prompt and counts as a Claude Code session
  in the organisation’s usage metrics.

Details, in Russian: [installing into the agents](../agent-install.md), [architecture](../architecture.md).

## Uninstall

On Windows, see [Agent Watch on Windows](windows.md#uninstall). On a Mac:

1. In **Settings… → Git Protection**, use **Remove…** beside each installed profile.
   In **Settings… → Tooling**, press **Remove** for each agent, **Forget Folder** for every folder
   you added. If you connected the old Claude status-line relay, restore your command before
   moving the support folder to the Trash. [Restore the status-line command](../../TROUBLESHOOTING.md#claude-still-runs-the-agent-watch-status-line-relay).
2. If you turned on **Start at Login**, turn it off in the menu. Choose **Quit Agent Watch Completely** there and move the app to the Trash. To forget
   settings and sessions too, move `~/Library/Application Support/AgentWatch/` to the Trash.
3. If you ever installed the Agent Watch plugin, uninstall it in every JetBrains IDE that has it:
   **Settings → Plugins**. If you keep Agent Watch itself, move `ide-plugin` and `ide-plugins` in
   `~/Library/Application Support/AgentWatch/` to the Trash.
