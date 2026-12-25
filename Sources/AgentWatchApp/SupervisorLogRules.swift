import AgentWatchCore
import AgentWatchCoreBridge

/// The name every line of the event log about a session starts with, asked of the core
/// (`supervisor_log`). What an event, a transcript or a scan did comes back from the engine with
/// its lines (`SessionStateEngine`), and the lines about what the app was asked are
/// `SupervisorLogCore.Note`. The ones that tell what the app did to a process of macOS — a signal
/// sent, output discarded — stay at the place that did it, in `SessionSupervisor`.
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
}
