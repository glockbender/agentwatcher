import AgentWatchCore
import AgentWatchCoreBridge
import Foundation

/// The supervisor's small rules, asked of the core (`docs/rust-core-decisions.md`, «Малые правила
/// супервизора»). Without an answer nothing is done and nothing is lost (ADR-0071).
enum SupervisorRules {
    /// Whether the sweep has anything to do.
    static func hasMaintenanceWork(
        sessions: some Collection<SessionSnapshot>, retention: ClosedSessionRetention
    ) -> Bool {
        SupervisorCore.hasMaintenanceWork(
            phases: sessions.map(\.phase), keepClosedFor: retention == .manual ? nil : retention.seconds) ?? false
    }

    /// Whether a person's Claude session claims work, which is what a usage run is for.
    static func claudeIsWorking(_ sessions: some Collection<SessionSnapshot>) -> Bool {
        SupervisorCore.claudeIsWorking(Array(sessions)) ?? false
    }

    /// Why the question to end an agent is put and what it calls the session, in one answer, so
    /// that the two halves of one question never disagree. `nil`: the question is not put.
    static func endAgentQuestion(for session: SessionSnapshot) -> (reason: EndAgentReason, name: String?)? {
        SupervisorCore.endAgentQuestion(session).map { (EndAgentReason($0.reason), $0.name) }
    }

    /// Whether an ending may reach `processID`.
    static func mayTerminate(_ processID: Int32, ownProcessID: Int32) -> Bool {
        SupervisorCore.mayTerminate(processID, ownProcessID: ownProcessID) ?? false
    }

    /// `defaultFolder` is the request's agent's default folder. `nil`: nothing is written down
    /// about where the event came from.
    static func reportingFolder(of request: HookIngressRequest, defaultFolder: URL) -> HeardFolder? {
        SupervisorCore.reportingFolder(
            label: request.agentFolderLabel, defaultFolder: AgentFolders.canonicalPath(of: defaultFolder)
        ).map(HeardFolder.init)
    }

    /// Both facts are found before the rule is asked, though it reads one: this runs once, on
    /// restore, and a question that asked back would cost more than the probe it saves.
    ///
    /// Without an answer the row stays: a row a person has to dismiss is a smaller loss than a
    /// session dropped from the memory file, which the restore rewrites.
    @MainActor static func isHostAlive(
        _ session: SessionSnapshot,
        processStartedAt: (Int32) -> Date?,
        isApplicationRunning: (String) -> Bool
    ) -> Bool {
        SupervisorCore.isHostAlive(
            session,
            startedAt: session.facts.livingProcessID.flatMap(processStartedAt),
            desktopAppRunning: session.source.desktopBundleIdentifier.map(isApplicationRunning)) ?? true
    }
}

extension EndAgentReason {
    init(_ reason: SupervisorCore.EndAgentQuestion.Reason) {
        switch reason {
        case .closedTerminal: self = .closedTerminal
        case .headlessRun: self = .headlessRun
        }
    }
}

extension HeardFolder {
    init(_ folder: SupervisorCore.Folder) {
        switch folder {
        case .default: self = .default
        case .listed(let label): self = .listed(label: label)
        }
    }
}
