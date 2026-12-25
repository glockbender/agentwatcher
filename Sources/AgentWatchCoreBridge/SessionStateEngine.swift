import AgentWatchCore
import CAgentWatchCore
import Foundation

/// The session engine of the Rust core (`native/core/src/engine.rs`), with the methods the
/// Swift engine had before it moved there.
///
/// Each method is one command to the engine (`native/core/src/engine_bridge.rs`). Its answer
/// names every row the command changed, and this keeps a copy of the rows from those answers,
/// so `snapshots` is read without a call.
///
/// A call that fails — the core panicked, or a value did not cross — changes nothing on the
/// Rust side and answers as if the row were not there, so monitoring stays fail-open; the
/// debug build stops on it, because it means the two sides disagree about a form.
///
/// Not `Sendable`, unlike the Swift engine it replaces: a copy of this value drives the same
/// engine as the original, so two copies on two threads would call it at once.
public struct SessionStateEngine {
    public var snapshots: [String: SessionSnapshot] { engine.snapshots }
    public var usageLimitsBySource: [AgentSource: AgentUsageLimits] { engine.usageLimits }
    /// Which session each live agent process runs, by process number: what a hook once said
    /// (`RememberedAgentProcess`), forgotten when a scan finds the process gone.
    public var agentProcesses: [RememberedAgentProcess] { engine.agentProcesses }
    private var engine = Engine()

    public init() {}

    /// An event and everything it did.
    public struct Arrival {
        /// To the widget's rows (ADR-0004).
        public let change: RowChange
        /// The event log's lines about it, in order.
        public let notes: [String]
        /// What finding the terminal of its row needs, `nil` when it is not to be looked for.
        public let viewer: ViewerQuestion?
        /// The process its row is watched by, for when it exits.
        public let watchedProcessID: Int32?
        /// Whether `rememberAgentProcess` has something to add.
        public let hasNewPairing: Bool
    }

    /// What finding the terminal that shows a background session needs.
    public struct ViewerQuestion: Decodable, Equatable {
        /// The process whose record names the job.
        public let processID: Int32
        /// The processes other rows' sessions run in: none of them is this one's viewer.
        public let runningOtherRows: [Int32]
    }

    /// One event.
    public mutating func land(_ event: EventEnvelope) throws -> Arrival {
        let answer = try engine.call(Receive(event: event), answering: Received.self)
        if let version = answer.unsupportedSchemaVersion {
            throw EventIngestionError.unsupportedSchemaVersion(version)
        }
        guard let change = answer.change else { throw RustCore.Failure.unknown(AW_OK) }
        return Arrival(
            change: change, notes: answer.notes ?? [], viewer: answer.viewer,
            watchedProcessID: answer.watchedProcessID, hasNewPairing: answer.newPair != nil)
    }

    public mutating func receive(_ event: EventEnvelope) throws -> RowChange {
        try land(event).change
    }

    /// What a read of the transcripts found: whether a row changed, and the event log's lines.
    public mutating func apply(_ updates: [TranscriptWatchSchedule.Update]) -> (changed: Bool, notes: [String]) {
        let answer = engine.ask(ApplyTranscript(updates: updates), answering: Applied.self)
        return (answer?.changed ?? false, answer?.notes ?? [])
    }

    /// The process a session's agent ran in is gone: the session closes, and a row that was never
    /// more than the process goes. The event log's lines about it, none when nothing ended.
    public mutating func agentProcessEnded(forSessionWithID id: String, at moment: Date) -> [String] {
        engine.ask(AgentProcessEnded(id: id, at: moment), answering: Ended.self)?.notes ?? []
    }

    /// `nil` when the terminal of this session is not worth looking for.
    public func viewerQuestion(forSessionWithID id: String, evenIfKnown: Bool) -> ViewerQuestion? {
        engine.ask(AskViewer(id: id, evenIfKnown: evenIfKnown), answering: ViewerQuestion?.self) ?? nil
    }

    /// The rows built from a process whose session is known, in order: the ones whose transcript
    /// can be asked for a name.
    public var recognisedRows: [SessionSnapshot] {
        (engine.ask(OfSession(call: "recognisedRows"), answering: [String].self) ?? []).compactMap { snapshots[$0] }
    }

    /// A row that may have lost its terminal, and the process that holds it.
    public struct TerminalHolder: Decodable, Equatable {
        public let id: String
        public let processID: Int32
    }

    /// The rows whose terminal is worth asking the system about, in order.
    public var terminalsToAsk: [TerminalHolder] {
        engine.ask(OfSession(call: "terminalsToAsk"), answering: [TerminalHolder].self) ?? []
    }

    /// The remembered waits whose session no read was started for are given up: nothing was read,
    /// so nothing is claimed.
    public mutating func giveUpUnreadWaits(read: Set<String>) {
        _ = engine.ask(GiveUpUnreadWaits(read: read), answering: Nothing?.self)
    }

    /// The pairings the last launch wrote down.
    public mutating func setAgentProcesses(_ pairings: [RememberedAgentProcess]) {
        _ = engine.ask(SetAgentProcesses(pairings: pairings), answering: Nothing?.self)
    }

    /// The session runs in its agent process. `startedAt` is asked only for a pairing not known
    /// yet: the answer for a known one cannot have changed.
    public mutating func rememberAgentProcess(
        ofSessionWithID id: String, startedAt: (Int32) -> Date?
    ) {
        let question = engine.ask(RememberAgentProcess(id: id, started: nil), answering: Asked?.self) ?? nil
        guard let question else { return }
        let started = RememberAgentProcess.Started(at: startedAt(question.ask))
        _ = engine.ask(RememberAgentProcess(id: id, started: started), answering: Asked?.self)
    }

    @discardableResult
    public mutating func mergeUsageLimits(_ incoming: AgentUsageLimits) -> Bool {
        engine.ask(MergeUsageLimits(limits: incoming), answering: Bool.self) ?? false
    }

    @discardableResult
    public mutating func markTerminalClosed(forSessionWithID id: String) -> SessionSnapshot? {
        engine.row(ForRow(op: "markTerminalClosed", id: id))
    }

    @discardableResult
    public mutating func setViewer(processID: Int32?, forSessionWithID id: String) -> SessionSnapshot? {
        engine.row(SetViewer(id: id, processID: processID))
    }

    @discardableResult
    public mutating func apply(_ status: ClaudeSessionStatus, toSessionWithID id: String) -> SessionSnapshot? {
        engine.row(ApplyStatus(id: id, status: status))
    }

    @discardableResult
    public mutating func apply(_ fact: TranscriptFact, toSessionWithID id: String) -> SessionSnapshot? {
        engine.row(ApplyFact(id: id, fact: fact))
    }

    @discardableResult
    public mutating func resetCodexQuestionBeacon(forSessionWithID id: String, at moment: Date) -> SessionSnapshot? {
        engine.row(AtMoment(op: "resetCodexQuestionBeacon", id: id, at: moment))
    }

    @discardableResult
    public mutating func applySignals(_ signals: TranscriptSignals, toSessionWithID id: String) -> SessionSnapshot? {
        engine.row(ApplySignals(id: id, signals: signals))
    }

    @discardableResult
    public mutating func applyDescription(
        _ description: SessionDescription,
        toSessionWithID id: String
    ) -> SessionSnapshot? {
        engine.row(ApplyDescription(id: id, description: description))
    }

    @discardableResult
    public mutating func markObserved(at: Date, forSessionWithID id: String) -> SessionSnapshot? {
        engine.row(AtMoment(op: "markObserved", id: id, at: at))
    }

    @discardableResult
    public mutating func setMonitoringFault(_ fault: MonitoringFault?, forSessionWithID id: String) -> SessionSnapshot?
    {
        engine.row(SetMonitoringFault(id: id, fault: fault))
    }

    @discardableResult
    public mutating func markSessionClosed(id: String, at: Date) -> SessionSnapshot? {
        engine.row(AtMoment(op: "markSessionClosed", id: id, at: at))
    }

    @discardableResult
    public mutating func restore(_ remembered: [SessionSnapshot]) -> [SessionSnapshot] {
        engine.ask(Restore(sessions: remembered), answering: [SessionSnapshot].self) ?? []
    }

    @discardableResult
    public mutating func removeSession(id: String) -> SessionSnapshot? {
        engine.row(ForRow(op: "removeSession", id: id))
    }

    @discardableResult
    public mutating func dismissSession(id: String) -> SessionSnapshot? {
        engine.row(ForRow(op: "dismissSession", id: id))
    }

    public func wasDismissed(_ id: String) -> Bool {
        engine.ask(ForRow(op: "wasDismissed", id: id), answering: Bool.self) ?? false
    }

    public mutating func removeWhenClosed(id: String) {
        _ = engine.ask(ForRow(op: "removeWhenClosed", id: id), answering: Nothing?.self)
    }

    public mutating func takeRowsEndedAsAsked() -> [SessionSnapshot] {
        engine.ask(Op(op: "takeRowsEndedAsAsked"), answering: [SessionSnapshot].self) ?? []
    }

    public var rememberedWaitsAwaitingEvidence: [String: SessionHistory.RememberedWait] {
        engine.ask(
            Op(op: "rememberedWaitsAwaitingEvidence"), answering: [String: SessionHistory.RememberedWait].self) ?? [:]
    }

    @discardableResult
    public mutating func confirmRememberedWait(
        forSessionWithID id: String,
        evidence: SessionHistory.RememberedWaitEvidence?
    ) -> SessionSnapshot? {
        engine.row(ConfirmRememberedWait(id: id, evidence: evidence))
    }

    @discardableResult
    public mutating func reconcileDiscoveredProcesses(_ processes: [DiscoveredAgentProcess]) -> DiscoveredProcessChange
    {
        engine.ask(ReconcileDiscoveredProcesses(processes: processes), answering: DiscoveredProcessChange.self)
            ?? DiscoveredProcessChange(added: [], removedIDs: [], notes: [])
    }

    @discardableResult
    public mutating func markDesktopSessionsClosed(source: AgentSource, at closedAt: Date) -> [SessionSnapshot] {
        engine.ask(MarkDesktopSessionsClosed(source: source, at: closedAt), answering: [SessionSnapshot].self) ?? []
    }

    @discardableResult
    public mutating func markUnwatchedSessionsDisconnected(
        now: Date,
        after threshold: TimeInterval,
        watchedSessionIDs: Set<String>
    ) -> [SessionSnapshot] {
        let command = MarkUnwatchedSessionsDisconnected(
            now: now, after: threshold, watchedSessionIDs: watchedSessionIDs)
        return engine.ask(command, answering: [SessionSnapshot].self) ?? []
    }

    @discardableResult
    public mutating func removeExpiredClosedSessions(now: Date, retention: TimeInterval) -> [String] {
        engine.ask(RemoveExpiredClosedSessions(now: now, retention: retention), answering: [String].self) ?? []
    }
}

// MARK: - The engine across the boundary

/// The Rust engine and the copy of its rows. A class so that it is released once, with the
/// engine that holds it. Each `SessionOrdering` holds one of its own, whose Rust object keeps the
/// order's memory beside an engine it never uses.
final class Engine {
    private let handle: OpaquePointer?
    private(set) var snapshots: [String: SessionSnapshot] = [:]
    private(set) var usageLimits: [AgentSource: AgentUsageLimits] = [:]
    private(set) var agentProcesses: [RememberedAgentProcess] = []

    init() {
        handle = aw_engine_new()
    }

    deinit {
        aw_engine_free(handle)
    }

    /// The row a command answers with, or `nil`.
    func row(_ command: some Encodable) -> SessionSnapshot? {
        ask(command, answering: SessionSnapshot?.self) ?? nil
    }

    /// The command's result, or `nil` when the call failed.
    func ask<Result: Decodable>(_ command: some Encodable, answering: Result.Type) -> Result? {
        do {
            return try call(command, answering: Result.self)
        } catch {
            RustCore.refused(type(of: command), error)
            return nil
        }
    }

    func call<Result: Decodable>(_ command: some Encodable, answering: Result.Type) throws -> Result {
        let bytes = try send(JSONEncoder().encode(command))
        let answer: Answer<Result>
        do {
            answer = try JSONDecoder().decode(Answer<Result>.self, from: bytes)
        } catch {
            // The engine took the command but its answer did not cross, so the copy may be
            // behind it: read every row and every agent's limits again.
            resynchronize()
            throw error
        }
        for id in answer.removed { snapshots.removeValue(forKey: id) }
        for row in answer.changed { snapshots[row.id] = row }
        if let limits = answer.usageLimits {
            usageLimits = Dictionary(limits.map { ($0.source, $0) }, uniquingKeysWith: { $1 })
        }
        if let pairings = answer.agentProcesses { agentProcesses = pairings }
        return answer.result
    }

    private func resynchronize() {
        guard
            let bytes = try? send(JSONEncoder().encode(Op(op: "snapshots"))),
            let answer = try? JSONDecoder().decode(Answer<Everything>.self, from: bytes)
        else { return }
        snapshots = Dictionary(answer.result.rows.map { ($0.id, $0) }, uniquingKeysWith: { $1 })
        usageLimits = Dictionary(answer.result.usageLimits.map { ($0.source, $0) }, uniquingKeysWith: { $1 })
        agentProcesses = answer.result.agentProcesses
    }

    private func send(_ message: Data) throws(RustCore.Failure) -> Data {
        guard let handle else { throw .badArgument }
        var out = AWBytes(ptr: nil, len: 0, cap: 0)
        let status = message.withUnsafeBytes { raw in
            aw_engine_call(handle, raw.bindMemory(to: UInt8.self).baseAddress, raw.count, &out)
        }
        return try RustCore.bytes(status, out)
    }
}

/// What every command answers with, as `engine_bridge.rs` writes it.
private struct Answer<Result: Decodable>: Decodable {
    let result: Result
    let changed: [SessionSnapshot]
    let removed: [String]
    let usageLimits: [AgentUsageLimits]?
    let agentProcesses: [RememberedAgentProcess]?
}

/// What `snapshots` answers: the whole state the copy holds.
private struct Everything: Decodable {
    let rows: [SessionSnapshot]
    let usageLimits: [AgentUsageLimits]
    let agentProcesses: [RememberedAgentProcess]
}

/// The result of a command that has none: JSON's `null`.
private struct Nothing: Decodable {}

private struct Received: Decodable {
    let change: RowChange?
    let notes: [String]?
    let viewer: SessionStateEngine.ViewerQuestion?
    let watchedProcessID: Int32?
    let newPair: Int32?
    let unsupportedSchemaVersion: Int?
}

// MARK: - Commands, under the labels Swift gives the arguments

private struct Op: Encodable { let op: String }

private struct ForRow: Encodable {
    let op: String
    let id: String
}

private struct AtMoment: Encodable {
    let op: String
    let id: String
    let at: Date
}

private struct Receive: Encodable {
    let op = "receive"
    let event: EventEnvelope
}

private struct OfSession: Encodable {
    let op = "session"
    let call: String
}

private struct ApplyTranscript: Encodable {
    let op = "session"
    let call = "applyTranscript"
    let updates: [TranscriptWatchSchedule.Update]
}

private struct Applied: Decodable {
    let changed: Bool
    let notes: [String]
}

private struct AgentProcessEnded: Encodable {
    let op = "session"
    let call = "agentProcessEnded"
    let id: String
    let at: Date
}

private struct Ended: Decodable { let notes: [String] }

private struct AskViewer: Encodable {
    let op = "session"
    let call = "viewerQuestion"
    let id: String
    let evenIfKnown: Bool
}

private struct GiveUpUnreadWaits: Encodable {
    let op = "session"
    let call = "giveUpUnreadWaits"
    let read: Set<String>
}

private struct SetAgentProcesses: Encodable {
    let op = "session"
    let call = "setAgentProcesses"
    let pairings: [RememberedAgentProcess]
}

private struct RememberAgentProcess: Encodable {
    struct Started: Encodable { let at: Date? }

    let op = "session"
    let call = "rememberAgentProcess"
    let id: String
    let started: Started?
}

/// The process whose start is wanted.
private struct Asked: Decodable { let ask: Int32 }

private struct MergeUsageLimits: Encodable {
    let op = "mergeUsageLimits"
    let limits: AgentUsageLimits
}

private struct SetViewer: Encodable {
    let op = "setViewer"
    let id: String
    let processID: Int32?
}

private struct ApplyStatus: Encodable {
    let op = "applyStatus"
    let id: String
    let status: ClaudeSessionStatus
}

private struct ApplyFact: Encodable {
    let op = "applyFact"
    let id: String
    let fact: TranscriptFact
}

private struct ApplySignals: Encodable {
    let op = "applySignals"
    let id: String
    let signals: TranscriptSignals
}

private struct ApplyDescription: Encodable {
    let op = "applyDescription"
    let id: String
    let description: SessionDescription
}

private struct SetMonitoringFault: Encodable {
    let op = "setMonitoringFault"
    let id: String
    let fault: MonitoringFault?
}

private struct Restore: Encodable {
    let op = "restore"
    let sessions: [SessionSnapshot]
}

private struct ConfirmRememberedWait: Encodable {
    let op = "confirmRememberedWait"
    let id: String
    let evidence: SessionHistory.RememberedWaitEvidence?
}

private struct ReconcileDiscoveredProcesses: Encodable {
    let op = "reconcileDiscoveredProcesses"
    let processes: [DiscoveredAgentProcess]
}

private struct MarkDesktopSessionsClosed: Encodable {
    let op = "markDesktopSessionsClosed"
    let source: AgentSource
    let at: Date
}

private struct MarkUnwatchedSessionsDisconnected: Encodable {
    let op = "markUnwatchedSessionsDisconnected"
    let now: Date
    let after: TimeInterval
    let watchedSessionIDs: Set<String>
}

private struct RemoveExpiredClosedSessions: Encodable {
    let op = "removeExpiredClosedSessions"
    let now: Date
    let retention: TimeInterval
}
