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

/// The Tooling page as data, so that what it says can be tested without drawing it.
@MainActor
enum ToolingReport {
    /// The agents' sections alone, by the app's own rules: the page asks the core for them
    /// (`ToolingRules.agentSections`) and this answers when it refuses.
    static func agentSections(
        hookState: (AgentSource) -> ToolingInstallationState,
        hooksPath: (AgentSource) -> String,
        folders: (AgentSource) -> [ToolingFolderReading]
    ) -> [ToolingReportSection] {
        AgentSource.allCases.map { source in
            ToolingReportSection(
                title: AgentIcon.name(for: source),
                rows: [hooksRow(source: source, state: hookState(source), path: hooksPath(source))]
                    + folders(source).filter { !$0.isDefault }.map {
                        folderHooksRow(source: source, reading: $0)
                    }
                    + [otherFoldersRow(source: source)]
            )
        }
    }

    /// The program every entry runs, shown only when the stable link to it could not be made.
    /// In the ordinary case its path is an internal detail; this is the case where it matters,
    /// because the entries stop working when this copy of the app goes away.
    static func senderNote(senderPath: String, isTiedToThisBuild: Bool) -> ToolingReportRow? {
        guard isTiedToThisBuild else { return nil }
        return ToolingReportRow(
            title: "Sender",
            state: "The hooks name this copy of Agent Watch directly.",
            details: [senderPath],
            nextStep: "! They stop working if it is moved or deleted.",
            actions: []
        )
    }

    private static func hooksRow(
        source: AgentSource,
        state: ToolingInstallationState,
        path: String
    ) -> ToolingReportRow {
        ToolingReportRow(
            title: "Hooks",
            state: toolingHookStateText(state: state),
            details: ["Writes \(path)"],
            nextStep: toolingHookNextStep(state: state, source: source, path: path),
            actions: toolingHookActionTitle(state: state).map {
                [
                    ToolingReportAction(
                        title: $0,
                        press: .defaultHooks(source)
                    )
                ]
            } ?? []
        )
    }

    /// Hooks in a folder a person listed: the same states and the same press as the default
    /// folder's row, and a second press to take the folder off the list.
    ///
    /// A folder that is not on disk keeps its row and its buttons. Installing is off, because
    /// it would create a folder no agent reads; forgetting stays on, because that is the repair.
    private static func folderHooksRow(source: AgentSource, reading: ToolingFolderReading) -> ToolingReportRow {
        let install = toolingHookActionTitle(state: reading.state).map {
            ToolingReportAction(
                title: $0,
                press: .folderHooks(source: source, folder: reading.folder),
                isEnabled: reading.exists || !reading.state.wantsInstalling,
                hint: reading.exists ? nil : toolingMissingFolderText
            )
        }
        let forget = ToolingReportAction(
            title: toolingForgetFolderTitle,
            press: .forgetFolder(source: source, folder: reading.folder),
            hint: toolingForgetFolderHint
        )
        return ToolingReportRow(
            title: toolingFolderHooksTitle(folder: reading.folder),
            state: reading.exists ? toolingHookStateText(state: reading.state) : "! \(toolingMissingFolderText)",
            details: ["Writes \(reading.hooksPath)"],
            nextStep: toolingHookNextStep(
                state: reading.state, source: source, path: reading.hooksPath, folder: reading.folder),
            actions: [install].compactMap { $0 } + [forget]
        )
    }

    /// Where a person learns that one agent can have more than one folder, and adds one.
    private static func otherFoldersRow(source: AgentSource) -> ToolingReportRow {
        ToolingReportRow(
            title: toolingOtherFoldersTitle,
            state: toolingOtherFoldersText(source: source),
            details: [],
            nextStep: nil,
            actions: [ToolingReportAction(title: toolingAddFolderTitle, press: .addFolder(source))]
        )
    }
}
