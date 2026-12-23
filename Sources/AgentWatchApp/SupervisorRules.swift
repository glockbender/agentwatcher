import AgentWatchCore
import AgentWatchCoreBridge
import Foundation

/// The supervisor's small rules, asked of the core first (`docs/rust-core-decisions.md`,
/// «Малые правила супервизора»). When the core refuses, a release build answers with the Swift
/// rules below; a debug build stops, as on any refusal of the bridge.
enum SupervisorRules {
    /// The rules the fixture is recorded with (`SupervisorRulesFixtureTests`).
    @TaskLocal static var usesSwiftRules = false

    static func hasMaintenanceWork(
        sessions: some Collection<SessionSnapshot>, retention: ClosedSessionRetention
    ) -> Bool {
        if !usesSwiftRules,
            let answer = SupervisorCore.hasMaintenanceWork(
                phases: sessions.map(\.phase), keepClosedFor: retention == .manual ? nil : retention.seconds)
        {
            return answer
        }
        return Swift.hasMaintenanceWork(sessions: sessions, retention: retention)
    }

    static func claudeIsWorking(_ sessions: some Collection<SessionSnapshot>) -> Bool {
        if !usesSwiftRules, let answer = SupervisorCore.claudeIsWorking(Array(sessions)) {
            return answer
        }
        return Swift.claudeIsWorking(sessions)
    }

    /// Why the question to end an agent is put and what it calls the session, in one answer, so
    /// that the two halves of one question never come from different rules.
    static func endAgentQuestion(for session: SessionSnapshot) -> (reason: EndAgentReason, name: String?) {
        if !usesSwiftRules, let answer = SupervisorCore.endAgentQuestion(session) {
            return (EndAgentReason(answer.reason), answer.name)
        }
        return (Swift.endAgentReason(for: session), Swift.endAgentName(of: session))
    }

    /// Whether an ending may reach `processID` (`HeadlessRun.mayTerminate`).
    static func mayTerminate(_ processID: Int32, ownProcessID: Int32) -> Bool {
        if !usesSwiftRules, let answer = SupervisorCore.mayTerminate(processID, ownProcessID: ownProcessID) {
            return answer
        }
        return Swift.mayTerminate(processID, ownProcessID: ownProcessID)
    }

    /// `defaultFolder` is the request's agent's default folder.
    static func reportingFolder(of request: HookIngressRequest, defaultFolder: URL) -> HeardFolder {
        if !usesSwiftRules,
            let answer = SupervisorCore.reportingFolder(
                label: request.agentFolderLabel, defaultFolder: AgentFolders.canonicalPath(of: defaultFolder))
        {
            return HeardFolder(answer)
        }
        return Swift.reportingFolder(of: request, defaultFolder: defaultFolder)
    }

    /// Both facts are found before the rule is asked, though it reads one: this runs once, on
    /// restore, and a question that asked back would cost more than the probe it saves.
    @MainActor static func isHostAlive(
        _ session: SessionSnapshot,
        processStartedAt: (Int32) -> Date?,
        isApplicationRunning: (String) -> Bool
    ) -> Bool {
        if !usesSwiftRules,
            let answer = SupervisorCore.isHostAlive(
                session,
                startedAt: session.livingProcessID.flatMap(processStartedAt),
                desktopAppRunning: session.source.desktopBundleIdentifier.map(isApplicationRunning))
        {
            return answer
        }
        return Swift.isHostAlive(
            session, processStartedAt: processStartedAt, isApplicationRunning: isApplicationRunning)
    }

    /// The rules as the app had them before the core: the fallback, and what the fixture records.
    enum Swift {
        /// Never zero, one or a negative number, which `kill` reads as a whole group of
        /// processes or all of them, and never this app.
        static func mayTerminate(_ processID: Int32, ownProcessID: Int32) -> Bool {
            processID > 1 && processID != ownProcessID
        }

        /// Keyed on work, not on sessions: a finished session sitting in `completed`, or a
        /// closed one under "keep until dismissed", can never produce work, and waking every
        /// fifteen seconds for it would be polling in the resting state.
        static func hasMaintenanceWork(
            sessions: some Collection<SessionSnapshot>, retention: ClosedSessionRetention
        ) -> Bool {
            sessions.contains { snapshot in
                SessionFreshnessEvaluator.tracksFreshness(for: snapshot.phase)
                    || (snapshot.phase == .sessionClosed && retention != .manual)
            }
        }

        /// A headless run is left out: it is some program's, and the app's own usage run would
        /// otherwise justify itself.
        static func claudeIsWorking(_ sessions: some Collection<SessionSnapshot>) -> Bool {
            sessions.contains { snapshot in
                snapshot.source == .claude && snapshot.clientKind != .headless
                    && SessionFreshnessEvaluator.tracksFreshness(for: snapshot.phase)
            }
        }

        static func endAgentReason(for session: SessionSnapshot) -> EndAgentReason {
            session.hostKind == .headless ? .headlessRun : .closedTerminal
        }

        static func endAgentName(of session: SessionSnapshot) -> String? {
            session.title?.nonEmpty ?? session.projectName?.nonEmpty
        }

        /// A label the default folder also has is the default folder, and so is no label: a
        /// sender that predates the field ran from there, since nothing else was supported then.
        /// A label nobody listed is kept as it is, so a folder added later already knows it was
        /// heard.
        static func reportingFolder(of request: HookIngressRequest, defaultFolder: URL) -> HeardFolder {
            guard
                let label = HookIngressRequest.sanitizedFolderLabel(request.agentFolderLabel),
                label != AgentFolders.label(of: defaultFolder)
            else {
                return .default
            }
            return .listed(label: label)
        }

        /// The order of the two questions is the whole rule. A desktop session is vouched for by
        /// its application, because Codex leaves helper processes behind when it quits — the
        /// very reason `agentApplicationTerminated` exists — so a process check would report a
        /// session as live on the strength of a helper whose app is gone.
        @MainActor static func isHostAlive(
            _ session: SessionSnapshot,
            processStartedAt: (Int32) -> Date?,
            isApplicationRunning: (String) -> Bool
        ) -> Bool {
            if session.clientKind == .desktop, let bundleIdentifier = session.source.desktopBundleIdentifier {
                return isApplicationRunning(bundleIdentifier)
            }
            guard let agentProcessID = session.livingProcessID else {
                return false
            }
            return SessionHostRegistry.isStillTheAgent(
                agentProcessID: agentProcessID,
                lastObservedAt: session.lastObservedAt,
                processStartedAt: processStartedAt
            )
        }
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
