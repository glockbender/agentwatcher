import AgentWatchCore
import AgentWatchCoreBridge
import Foundation

/// The Tooling page's rules, asked of the core (`docs/rust-core-tooling.md`, «Через мост на Mac»):
/// the agents' sections, the sender note, the empty widget's complaint and the words about hooks.
/// Without an answer the page offers no press and says nothing (ADR-0071).
enum ToolingRules {
    /// The account's home folder, as `abbreviatingWithTildeInPath` reads it: Foundation's, not
    /// `HOME`. The fixture names another, so that it carries no account's path.
    @TaskLocal static var home = NSHomeDirectory()

    @MainActor static func agentSections(
        hookState: (AgentSource) -> ToolingInstallationState,
        hooksPath: (AgentSource) -> String,
        folders: (AgentSource) -> [ToolingFolderReading],
        codexTrust: [String: CodexTrust.Offer] = [:]
    ) -> [ToolingReportSection] {
        let sections = ToolingCore.agentSections(
            defaultFolders: Dictionary(
                uniqueKeysWithValues: AgentSource.allCases.map {
                    ($0, ToolingCore.DefaultFolder(state: hookState($0), hooksPath: hooksPath($0)))
                }),
            folders: Dictionary(
                uniqueKeysWithValues: AgentSource.allCases.map { source in
                    (
                        source,
                        folders(source).map {
                            ToolingCore.FolderReading(
                                folder: $0.folder, isDefault: $0.isDefault, exists: $0.exists, state: $0.state,
                                hooksPath: $0.hooksPath)
                        }
                    )
                }),
            home: home,
            codexTrust: codexTrust.mapValues(\.rawValue))
        return (sections ?? []).map {
            ToolingReportSection(title: $0.title, rows: $0.rows.map(ToolingReportRow.init))
        }
    }

    /// The program every entry runs, shown only when the stable link to it could not be made:
    /// the entries then stop working when this copy of the app goes away.
    @MainActor static func senderNote(senderPath: String, isTiedToThisBuild: Bool) -> ToolingReportRow? {
        (ToolingCore.senderNote(senderPath: senderPath, isTiedToThisBuild: isTiedToThisBuild) ?? nil)
            .map(ToolingReportRow.init)
    }

    /// What the widget says when nothing can report to it, and nothing otherwise.
    static func complaint(states: [ToolingInstallationState]) -> String? {
        ToolingCore.complaint(states: states) ?? nil
    }

    static func hookStateText(_ state: ToolingInstallationState) -> String {
        ToolingCore.hookStateText(state) ?? ""
    }

    /// The one press a hook row offers, if it offers one.
    static func hookActionTitle(state: ToolingInstallationState) -> String? {
        ToolingCore.hookActionTitle(state) ?? nil
    }

    /// `folder`: a listed folder, `nil` for the agent's default one.
    static func hookNextStep(
        state: ToolingInstallationState, source: AgentSource, path: String, folder: String? = nil
    ) -> String? {
        ToolingCore.hookNextStep(state, source: source, path: path, folder: folder) ?? nil
    }

    /// The log line after a press on Install.
    static func hooksInstalledMessage(for source: AgentSource, folder: String? = nil) -> String? {
        ToolingCore.hooksInstalledMessage(for: source, folder: folder)
    }

    static func agentInstallationText(_ path: String?) -> String {
        ToolingCore.agentInstallationText(path) ?? ""
    }

    /// How the guide says the widget is shown and hidden; `shortcut` only while it works.
    static func setupWidgetToggleText(shortcut: String?) -> String {
        ToolingCore.setupWidgetToggleText(shortcut: shortcut) ?? ""
    }

    static func setupConnectionText(_ state: ToolingInstallationState) -> String {
        ToolingCore.setupConnectionText(state) ?? ""
    }
}

extension ToolingRules {
    /// Where the guide stands after a move, and what the move asked: `press` for `connect`,
    /// `canContinue` and `wantsReading` for the questions of those names.
    struct Guide: Equatable {
        var journey: SetupJourney?
        var press: ToolingPress?
        var canContinue: Bool?
        var wantsReading: Bool?
    }

    /// One move of the guide beside a reading — the fresh one for `pageOpened` and `reread`.
    /// Without an answer the guide stays on its step and presses nothing.
    @MainActor static func guide(
        _ journey: SetupJourney?, reading: ToolingFacts, action: ToolingCore.GuideAction
    ) -> Guide {
        let answer = ToolingCore.guide(
            journey,
            hookStates: Dictionary(uniqueKeysWithValues: AgentSource.allCases.map { ($0, reading.hookState($0)) }),
            receivedSources: reading.receivedSources, action: action)
        return answer.map {
            Guide(
                journey: $0.journey, press: $0.press.map(ToolingPress.init), canContinue: $0.canContinue,
                wantsReading: $0.wantsReading)
        } ?? Guide(journey: journey)
    }
}

extension ToolingReportRow {
    init(_ row: ToolingCore.Row) {
        self.init(
            title: row.title,
            state: row.state,
            details: row.details,
            nextStep: row.nextStep,
            actions: row.actions.map {
                ToolingReportAction(
                    title: $0.title, press: ToolingPress($0.press), isEnabled: $0.isEnabled, hint: $0.hint)
            })
    }
}

extension ToolingPress {
    init(_ press: ToolingCore.Press) {
        self =
            switch press {
            case let .defaultHooks(source): .defaultHooks(source)
            case let .installHooks(source): .installHooks(source)
            case let .folderHooks(source, folder): .folderHooks(source: source, folder: folder)
            case let .addFolder(source): .addFolder(source)
            case let .forgetFolder(source, folder): .forgetFolder(source: source, folder: folder)
            case let .trustCodexHooks(folder): .trustCodexHooks(folder: folder)
            }
    }
}
