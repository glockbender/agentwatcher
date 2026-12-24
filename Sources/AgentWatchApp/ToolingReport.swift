import AgentWatchCore

/// One integration, as the Tooling page describes it.
struct ToolingReportRow: Equatable {
    let title: String
    /// Where this integration stands, in one sentence.
    let state: String
    /// What is on disk: the file this app writes into. A path and
    /// nothing else — this is the half of the answer the menu had no room for, and the half a
    /// person needs before they trust an app that edits somebody else's configuration.
    let details: [String]
    /// What is left for the person to do, when anything is.
    let nextStep: String?
    /// The presses this row offers, in the order they would be used.
    let actions: [ToolingReportAction]
}

struct ToolingReportAction: Equatable {
    let title: String
    let press: ToolingPress
    /// Off when the press cannot do its work — a listed folder that is not there. The button stays in place rather than vanishing: a button
    /// that is not there says nothing, and a row that loses one moves under the hand.
    let isEnabled: Bool
    /// Why it is off, as the button's help tag.
    ///
    /// Never the only place a reason is given for something a person has to act on: a pointer
    /// resting on a button is not how anybody discovers anything.
    let hint: String?

    init(title: String, press: ToolingPress, isEnabled: Bool = true, hint: String? = nil) {
        self.title = title
        self.press = press
        self.isEnabled = isEnabled
        self.hint = hint
    }
}

/// What a button on the Tooling page does.
enum ToolingPress: Hashable {
    case defaultHooks(AgentSource)
    /// Installation-only action: a stale guide button must never remove a connection.
    case installHooks(AgentSource)
    /// Install or remove an agent's hooks in a folder a person listed beside its default one.
    case folderHooks(source: AgentSource, folder: String)
    /// Choose another folder this agent is started with, and list it.
    case addFolder(AgentSource)
    /// Take a listed folder off the list, and Agent Watch's hooks out of it.
    case forgetFolder(source: AgentSource, folder: String)
    /// Ask Codex about Agent Watch's hooks in this folder, and after a yes have it trust them.
    case trustCodexHooks(folder: String)
}

/// One of an agent's folders and where its hooks stand there, read in one go.
struct ToolingFolderReading: Equatable {
    let folder: String
    let isDefault: Bool
    /// Whether the folder is on disk at all. A listed folder that is not is a mistyped or
    /// removed path, and installing would create a folder no agent reads.
    let exists: Bool
    let state: ToolingInstallationState
    let hooksPath: String
}

struct ToolingReportSection: Equatable {
    let title: String
    let rows: [ToolingReportRow]
}
