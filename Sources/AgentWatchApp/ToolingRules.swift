import AgentWatchCore
import AgentWatchCoreBridge
import Foundation

/// The Tooling page's rules, asked of the core first (`docs/rust-core-tooling.md`, «Через мост
/// на Mac»): the agents' sections, the sender note, the empty widget's complaint and the words
/// about hooks. When the core refuses, a release build answers with the Swift rules; a debug
/// build stops, as on any refusal of the bridge. The IDE section stays the app's (step 5.6).
enum ToolingRules {
    /// The rules the fixture is recorded with (`ToolingRulesFixtureTests`).
    @TaskLocal static var usesSwiftRules = false

    /// The account's home folder, as `abbreviatingWithTildeInPath` reads it: Foundation's, not
    /// `HOME`. The fixture names another, so that it carries no account's path.
    @TaskLocal static var home = NSHomeDirectory()

    @MainActor static func agentSections(
        hookState: (AgentSource) -> ToolingInstallationState,
        hooksPath: (AgentSource) -> String,
        folders: (AgentSource) -> [ToolingFolderReading],
        codexTrust: [String: CodexTrust.Offer] = [:]
    ) -> [ToolingReportSection] {
        if !usesSwiftRules,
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
        {
            return sections.map { ToolingReportSection(title: $0.title, rows: $0.rows.map(ToolingReportRow.init)) }
        }
        return ToolingReport.agentSections(hookState: hookState, hooksPath: hooksPath, folders: folders)
    }

    @MainActor static func senderNote(senderPath: String, isTiedToThisBuild: Bool) -> ToolingReportRow? {
        if !usesSwiftRules,
            let row = ToolingCore.senderNote(senderPath: senderPath, isTiedToThisBuild: isTiedToThisBuild)
        {
            return row.map(ToolingReportRow.init)
        }
        return ToolingReport.senderNote(senderPath: senderPath, isTiedToThisBuild: isTiedToThisBuild)
    }

    static func complaint(states: [ToolingInstallationState]) -> String? {
        if !usesSwiftRules, let text = ToolingCore.complaint(states: states) {
            return text
        }
        return toolingComplaint(states: states)
    }

    static func hookStateText(_ state: ToolingInstallationState) -> String {
        if !usesSwiftRules, let text = ToolingCore.hookStateText(state) {
            return text
        }
        return toolingHookStateText(state: state)
    }

    static func hookActionTitle(state: ToolingInstallationState) -> String? {
        if !usesSwiftRules, let title = ToolingCore.hookActionTitle(state) {
            return title
        }
        return toolingHookActionTitle(state: state)
    }

    /// `folder`: a listed folder, `nil` for the agent's default one.
    static func hookNextStep(
        state: ToolingInstallationState, source: AgentSource, path: String, folder: String? = nil
    ) -> String? {
        if !usesSwiftRules, let step = ToolingCore.hookNextStep(state, source: source, path: path, folder: folder) {
            return step
        }
        return toolingHookNextStep(state: state, source: source, path: path, folder: folder)
    }

    static func hooksInstalledMessage(for source: AgentSource, folder: String? = nil) -> String {
        if !usesSwiftRules, let message = ToolingCore.hooksInstalledMessage(for: source, folder: folder) {
            return message
        }
        return AgentWatchApp.hooksInstalledMessage(for: source, folder: folder)
    }

    static func agentInstallationText(_ path: String?) -> String {
        if !usesSwiftRules, let text = ToolingCore.agentInstallationText(path) {
            return text
        }
        return AgentWatchApp.agentInstallationText(path)
    }

    static func setupWidgetToggleText(shortcut: String?) -> String {
        if !usesSwiftRules, let text = ToolingCore.setupWidgetToggleText(shortcut: shortcut) {
            return text
        }
        return AgentWatchApp.setupWidgetToggleText(shortcut: shortcut)
    }

    static func setupConnectionText(_ state: ToolingInstallationState) -> String {
        if !usesSwiftRules, let text = ToolingCore.setupConnectionText(state) {
            return text
        }
        return AgentWatchApp.setupConnectionText(state)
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
    @MainActor static func guide(
        _ journey: SetupJourney?, reading: ToolingFacts, action: ToolingCore.GuideAction
    ) -> Guide {
        if !usesSwiftRules,
            let answer = ToolingCore.guide(
                journey,
                hookStates: Dictionary(uniqueKeysWithValues: AgentSource.allCases.map { ($0, reading.hookState($0)) }),
                receivedSources: reading.receivedSources, action: action)
        {
            return Guide(
                journey: answer.journey, press: answer.press.map(ToolingPress.init), canContinue: answer.canContinue,
                wantsReading: answer.wantsReading)
        }
        return swiftGuide(journey, reading: reading, action: action)
    }

    /// The guide by the app's own rules, answered when the core refuses.
    @MainActor static func swiftGuide(
        _ journey: SetupJourney?, reading: ToolingFacts, action: ToolingCore.GuideAction
    ) -> Guide {
        var answer = Guide(journey: journey)
        func observe() {
            guard let source = answer.journey?.source else { return }
            answer.journey?.observe(
                hooks: reading.hookState(source), receivedEvent: reading.receivedSources.contains(source))
        }
        switch action {
        case .pageOpened:
            if answer.journey == nil && AgentSource.allCases.allSatisfy({ reading.hookState($0) == .absent }) {
                answer.journey = SetupJourney()
            }
            observe()
        case .reread: observe()
        case let .wantsReadingAfterEvents(sources): answer.wantsReading = sources != reading.receivedSources
        case .startSetup: answer.journey = SetupJourney()
        case let .choose(source): answer.journey?.choose(source)
        case .back: answer.journey?.back()
        case .finishSetup: answer.journey = nil
        case .connect: answer.press = journey?.source.map(ToolingPress.installHooks)
        case .canContinue:
            answer.canContinue =
                journey?.source.map {
                    let state = reading.hookState($0)
                    return state == .installed || state == .unheard
                } ?? false
        case .continueToVerification:
            guard let source = answer.journey?.source else { break }
            answer.journey?.continueToVerification(hooks: reading.hookState(source))
            observe()
        }
        return answer
    }
}

extension ToolingReportRow {
    init(_ row: ToolingCore.Row) {
        self.init(
            title: row.title,
            status: row.status.map {
                switch $0 {
                case .running: .running
                case .notRunning: .notRunning
                }
            },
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
            case let .idePluginsPage(name): .idePluginsPage(dataDirectoryName: name)
            case let .idePluginCheck(name): .idePluginCheck(dataDirectoryName: name)
            case let .folderHooks(source, folder): .folderHooks(source: source, folder: folder)
            case let .addFolder(source): .addFolder(source)
            case let .forgetFolder(source, folder): .forgetFolder(source: source, folder: folder)
            case let .trustCodexHooks(folder): .trustCodexHooks(folder: folder)
            }
    }
}
