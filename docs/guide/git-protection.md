[← Agent Watch](../../README.md)

# Git protection

An agent can run `git push` on its own. Git protection checks each Git command of a connected Claude Code or Codex profile and asks you before a risky one.

<img src="../images/git-protection.png" alt="The Git Protection page: the switch, the Claude Code and Codex profiles, and the rules for deleting a remote branch" width="570">

## Set it up

In **Settings… → Git Protection**, check the hook status beside each Claude Code or Codex
profile. Click **Install…** to connect a profile or **Repair…** to fix an outdated hook.
For Codex, press **Trust in Codex…** beside the profile, or approve the hook in Codex in
**Settings → Hooks** or `/hooks`. Then open a new chat. Keep
Agent Watch at the same path when updating.

## Choose the rules

**Protect Git commands** turns checks on or off for all connected profiles. Turning them off
requires confirmation and keeps the hooks and rules. Agent Watch reads the text of each Git
command, and some ways of writing one escape it, such as a Git alias or a shell function. It lowers
the chance of an unwanted push; to make sure no agent pushes to `main`, also protect the branch on
GitHub or GitLab. Under **Branch rules**, select **Push**,
**Force Push**, or **Delete Remote Branch**. In **All repositories**, edit **Default** or
**Protected branches**, then confirm the change. The **Add …** button makes a rule for branch names of
your own. A repository can require a stricter check.

Each rule is one of four checks: **Allow**, **Confirm**, **Confirm + type repository name** or
**Block**. Until you change them, an ordinary push is allowed, a force push asks for the repository's
name, and deleting a remote branch asks for a confirmation. For protected branches all three ask for
the name.

Use **Preview a Branch** to see which check applies.
