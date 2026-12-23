import AgentWatchCore
import Foundation

// Every word the `Tooling…` window says, and nothing else. Split out of `WidgetText`, where
// it was the largest third of a file named after the widget and read by `ToolingReport`
// alone: a person looking for the wording of an install step had no reason to open a file
// about rows.

/// How far Agent Watch got into one agent's hooks, in one line.
///
/// Six states, six answers, and the ones that mean something is wrong name what rather than
/// only that. Only the states that ask something of a person carry a mark — ! for a problem,
/// ◑ for waiting on the agent — so that a mark in this window always means "look here"; the
/// words stay beside it, since a shape alone is not an answer (ADR-0003). ◑ rather than a
/// clock: the system font has no ◷, and the fallback drew it at half the size of the words.
/// How many hooks there are is left out; it is a fact for the docs, not something a person
/// decides anything by.
func toolingHookStateText(state: ToolingInstallationState) -> String {
    switch state {
    case .absent:
        return "Not installed"
    case .installed:
        return "Installed · events are arriving"
    case .unheard:
        return "◑ Installed · nothing has arrived yet"
    case let .incomplete(missing):
        return "! Hooks missing: \(missing.joined(separator: ", "))"
    case let .stale(senderPaths):
        return "! Points to a program that is gone: \(senderPaths.joined(separator: ", "))"
    case .unreadable:
        return "! The file exists but cannot be read"
    }
}

/// What is left for the person to do, when anything is.
///
/// This is what the menu line had no room for. Both cases are facts about somebody else's
/// product rather than about this app, and both look exactly like a broken installation to
/// the person who does not know them.
///
/// - Parameter folder: a folder a person listed, or `nil` for the agent's default one. Only an
///   agent started with that folder reads these hooks, so the step says how to start it.
func toolingHookNextStep(
    state: ToolingInstallationState,
    source: AgentSource,
    path: String,
    folder: String? = nil
) -> String? {
    switch state {
    case .unheard:
        switch (source, folder) {
        case (.claude, nil):
            return "Claude Code loads a plugin once per session. Run /reload-plugins, or start a new session."
        case let (.claude, folder?):
            return "Claude Code loads a plugin once per session. Start a new session with "
                + "\(AgentFolders.variableName(for: .claude))=\(folder), or run /reload-plugins in one."
        case (.codex, nil):
            return "Open Codex and accept its prompt to trust these hooks. Until then they do not run."
        case let (.codex, folder?):
            // Codex keeps its trust in each folder separately, so approving the default
            // folder's hooks says nothing about these.
            return "Start Codex with \(AgentFolders.variableName(for: .codex))=\(folder) and accept its prompt "
                + "to trust these hooks. Until then they do not run."
        }
    case .unreadable:
        // The one state where the app offers nothing: its only repair is a write, and this is
        // where writing over contents nobody can state is what must not happen.
        return "Agent Watch does not change a file it cannot read. Fix or move \(path), then open this page again."
    case .absent, .installed, .incomplete, .stale:
        return nil
    }
}

/// The row of a folder a person listed, named by the folder: every agent's rows say `Hooks`,
/// and the folder is what tells two of them apart.
func toolingFolderHooksTitle(folder: String) -> String {
    "Hooks in \((folder as NSString).abbreviatingWithTildeInPath)"
}

let toolingMissingFolderText = "The folder is not there. Check the path, or forget the folder."
let toolingForgetFolderTitle = "Forget Folder"
let toolingForgetFolderHint = "Takes Agent Watch's hooks out of this folder too, then takes it off the list."
let toolingOtherFoldersTitle = "Other folders"
let toolingAddFolderTitle = "Add Folder…"

/// Why an agent can need more than one row of hooks. The variable is named because that is
/// what a person typed into their shell, and the folder is where its hooks then have to be.
@MainActor
func toolingOtherFoldersText(source: AgentSource) -> String {
    "\(AgentIcon.name(for: source)) started with \(AgentFolders.variableName(for: source))=<folder> "
        + "reads hooks from that folder only. Add the folder to install them there too."
}

/// The one press a hook row offers, if it offers one.
///
/// Installing over a broken installation repairs it — our entries are replaced, not repeated —
/// so a person fixes one problem with one press. The word changes with the problem, because
/// "Install" over an installation that is already there reads as a mistake.
func toolingHookActionTitle(state: ToolingInstallationState) -> String? {
    switch state {
    case .absent: "Install"
    case .installed, .unheard: "Remove"
    case .incomplete: "Repair"
    case .stale: "Point at this build"
    case .unreadable: nil
    }
}

/// What the widget says when nothing can report to it, and nothing otherwise.
///
/// The only thing Agent Watch asks for is one integration. Without any, it can show nothing
/// at all, and an empty widget with no explanation is the worst state it has. With one, it
/// says nothing about the others ever: running only Claude on a machine that also has Codex
/// is a decision, not a half-finished setup, and an app is not entitled to argue with it.
func toolingComplaint(states: [ToolingInstallationState]) -> String? {
    let canReport = states.contains {
        switch $0 {
        case .installed, .incomplete: true
        case .absent, .unheard, .stale, .unreadable: false
        }
    }
    guard !canReport else {
        return nil
    }
    // Not a reminder but a fact: these entries exist and cannot run, which is a different
    // problem from having none, and has a different answer.
    if states.contains(.unreadable) {
        // Ahead of the others because it is the one the app cannot fix: the rest end in a
        // press, this one ends in a person opening a file.
        return "A hook configuration file cannot be read. See Tooling."
    }
    if states.contains(where: { if case .stale = $0 { true } else { false } }) {
        return "Reinstall from Tooling — Agent Watch moved."
    }
    // Ahead of the advice below, and it replaces it: the hooks are installed, so installing
    // them is the one thing that cannot help. Where to go next differs by agent, and the
    // Tooling page is where that is said.
    if states.contains(.unheard) {
        return "Hooks are installed, but no event has arrived. See Tooling."
    }
    // The action comes first so that it survives a narrow widget: the sentence wraps to two
    // lines and then truncates, and what a person needs is what to do, not a restatement of
    // the empty row they are already looking at.
    return "Install hooks from Tooling in Settings."
}

/// What to say after this agent's hooks are installed.
///
/// Claude Code needs the extra half-sentence and Codex needs a different one, and both are
/// facts about somebody else's product rather than about the menu — so they live here with the
/// rest of the wording instead of inside the action that happens to print them.
func hooksInstalledMessage(for source: AgentSource, folder: String? = nil) -> String {
    // A listed folder's hooks reach only an agent started with that folder, which is the one
    // thing a person who has just pressed Install may not have in mind.
    if let folder {
        let start = "\(AgentFolders.variableName(for: source))=\(folder)"
        switch source {
        case .claude: return "Claude hooks installed in \(folder) — start a new session with \(start)"
        case .codex: return "Codex hooks installed in \(folder) — start Codex with \(start) and approve them"
        }
    }
    return switch source {
    // Not obvious, and it looks like a failure otherwise: a plugin Claude Code has already
    // loaded does not pick up new hooks by itself.
    case .claude: "Claude hooks installed — run /reload-plugins or start a new session"
    // Also not obvious, and it looks the same: Codex skips a hook whose definition it has not
    // been asked to trust, so the records are in place and nothing fires until a person says so.
    case .codex: "Codex hooks installed — approve them in Codex, or nothing will fire"
    }
}
