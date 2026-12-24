import AgentWatchCore
import AgentWatchCoreBridge
import Foundation

/// What the event log says about sessions, asked of the core (`supervisor_log`): the name every
/// line about a session starts with, and the lines the engine's decisions are told in — a row
/// withheld, a copy let go, an event refused, a fact read from a transcript, a reading fault, a
/// terminal gone. Without an answer there is no line.
///
/// The lines that tell what the app did to a process or a window — a signal sent, a tab asked
/// for, a row removed — stay at the place that did it, in `SessionSupervisor`.
enum SupervisorLogRules {
    /// The prefix every line about one session carries: the agent, then the session.
    ///
    /// One place rather than a copy per call site. A log where some lines name the session and
    /// some do not is worse than either habit — the unnamed ones read as though they were about
    /// no session in particular, and with two sessions running that is the only question worth
    /// asking. The identifier is the hashed label that crossed the wire.
    static func label(_ snapshot: SessionSnapshot) -> String {
        label(sessionID: snapshot.id)
    }

    /// The same prefix from the identifier alone, for a row that is already gone.
    static func label(sessionID id: String) -> String {
        SupervisorLogCore.label(sessionID: id) ?? id
    }

    /// Why an event got no row (ADR-0005).
    static func withheldNote(for event: EventEnvelope, withheld: RowChange.Withholding?) -> String? {
        SupervisorLogCore.line(.withheld(source: event.source, sessionLabel: event.sessionID, withheld: withheld))
    }

    /// A copy of the session joined its row, with the copy's own row folded in when it had one.
    static func continuedNote(for snapshot: SessionSnapshot, inBackground: Bool, foldedOwnRow: Bool) -> String? {
        SupervisorLogCore.line(.continued(id: snapshot.id, inBackground: inBackground, foldedOwnRow: foldedOwnRow))
    }

    static func releaseNote(for snapshot: SessionSnapshot, copyCount: Int, rowWasClosed: Bool) -> String? {
        SupervisorLogCore.line(.released(id: snapshot.id, copyCount: copyCount, rowWasClosed: rowWasClosed))
    }

    /// A session marked as a copy whose original the sender could not name.
    static func unnamedCopyNote(for snapshot: SessionSnapshot) -> String? {
        SupervisorLogCore.line(.unnamedCopy(id: snapshot.id))
    }

    static func refusedNote(source: AgentSource, error: Error) -> String? {
        SupervisorLogCore.line(.refused(source: source, error: error))
    }

    static func transcriptFactNote(for snapshot: SessionSnapshot, fact: TranscriptFact) -> String? {
        SupervisorLogCore.line(.transcriptFact(id: snapshot.id, fact: fact))
    }

    /// A fact about a session that is gone, thrown away.
    static func refusedFactNote(sessionID: String, fact: TranscriptFact) -> String? {
        SupervisorLogCore.line(.refusedFact(sessionID: sessionID, fact: fact))
    }

    /// A session's reading fault came or went. The detail only ever comes with a fault, and only
    /// from a read that failed at a named step.
    static func faultNote(for snapshot: SessionSnapshot, fault: MonitoringFault?, detail: String?) -> String? {
        SupervisorLogCore.line(.fault(id: snapshot.id, fault: fault, detail: detail))
    }

    static func terminalClosedNote(for snapshot: SessionSnapshot) -> String? {
        SupervisorLogCore.line(.terminalClosed(id: snapshot.id))
    }

    static func viewerGoneNote(for snapshot: SessionSnapshot) -> String? {
        SupervisorLogCore.line(.viewerGone(id: snapshot.id))
    }

    static func viewerFoundNote(for snapshot: SessionSnapshot) -> String? {
        SupervisorLogCore.line(.viewerFound(id: snapshot.id))
    }
}
