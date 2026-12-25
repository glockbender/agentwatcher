import AgentWatchCore
import AgentWatchCoreBridge
import Foundation

/// One session for a test to draw, measure or sweep.
///
/// Every parameter has a default, so a caller states exactly what its own assertion depends
/// on: `testSession(phase: .waitingForUser, lastObservedAt: now)` is visibly a test about
/// that phase and nothing else.
///
/// `lastObservedAt` is the one thing without a default. Almost every assertion about a row
/// is about how old it looks, and a fixture that quietly chose its own clock would be
/// answering that question for the test.
public func testSession(
    index: Int = 0,
    source: AgentSource = .claude,
    title: String? = "Session",
    projectName: String? = nil,
    mode: SessionMode = .unknown,
    phase: SessionPhase = .idle,
    userInputRequestKind: UserInputRequestKind? = nil,
    activities: [SessionActivity] = [],
    clientKind: SessionClientKind? = nil,
    agentProcessID: Int32? = nil,
    lastObservedAt: Date
) -> SessionSnapshot {
    SessionSnapshot(
        id: "\(source.rawValue):session-\(index)",
        source: source,
        arrivalIndex: index,
        title: title,
        projectName: projectName,
        mode: mode,
        phase: phase,
        userInputRequestKind: userInputRequestKind,
        activities: activities,
        lastObservedAt: lastObservedAt,
        agentProcessID: agentProcessID,
        clientKind: clientKind
    )
}

/// A reading of one agent process, `claude` with process ID 100 under `launchd`, for `sessions`:
/// what a test of a row's figure or a kept record needs, and no machine around it.
public func testReport(
    footprint: UInt64,
    cpuTime: TimeInterval = 0,
    sessions: [SessionSnapshot],
    previous: ResourceReport? = nil,
    at date: Date
) -> ResourceReport {
    ResourceAttribution.report(
        table: ProcessTable(
            sampledAt: date,
            processes: [
                SampledProcess(
                    processID: 100, parentProcessID: 1, name: "claude", footprint: footprint, cpuTime: cpuTime)
            ]),
        sessions: sessions,
        previous: previous)
}

/// One event as the engine receives it, with the fields most tests never mention filled in.
///
/// Two fields follow from the kind so that an event is well-formed without the test saying
/// so: a completed activity names one, and a request for input says which kind.
public func testEvent(
    source: AgentSource = .claude,
    sessionLabel: String,
    kind: EventKind = .sessionStarted,
    observedAt: Date,
    mode: SessionMode? = nil,
    agentProcessID: Int32? = nil,
    clientKind: SessionClientKind? = nil,
    description: SessionDescription? = nil
) -> EventEnvelope {
    EventEnvelope(
        source: source,
        sessionID: sessionLabel,
        description: description,
        activityID: kind == .activityCompleted ? "activity-1" : nil,
        observedAt: observedAt,
        kind: kind,
        mode: mode,
        userInputRequestKind: kind == .userInputRequired ? .approval : nil,
        agentProcessID: agentProcessID,
        clientKind: clientKind
    )
}

/// One Claude hook as the ingress hands it to the supervisor: the event under its own name,
/// the session it belongs to, and what the sender adds on the way.
public func testRequest(
    event: String,
    sessionID: String,
    agentProcessID: Int32? = nil,
    clientKind: SessionClientKind? = nil,
    description: SessionDescription? = nil
) -> HookIngressRequest {
    HookIngressRequest(
        source: .claude,
        declaredEvent: event,
        payload: .object(["session_id": .string(sessionID)]),
        agentProcessID: agentProcessID,
        clientKind: clientKind,
        description: description
    )
}

/// How long a silent session is still called connected, as the core has it.
public let disconnectAfter = SupervisorCore.timings.disconnectAfter

/// What a test reads and sets of a row's dialogs. The app leaves both to the core.
extension SessionSnapshot {
    public var unansweredDialogs: [AwaitedDialog] { awaitedDialogs ?? [] }

    public var hasWorked: Bool { workedOnce == true }

    public mutating func setAwaitedDialogs(_ dialogs: [AwaitedDialog]) {
        awaitedDialogs = dialogs
        userInputRequestKind = dialogs.first?.kind
    }

    public mutating func clearAwaited() { setAwaitedDialogs([]) }
}
