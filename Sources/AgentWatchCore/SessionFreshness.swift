import Foundation

/// When a session's silence says something. How old a working row looks is the core's rule
/// (`freshness`).
public enum SessionFreshnessEvaluator {
    /// Deliberately far beyond the thresholds a row's look changes at, and applied only to
    /// sessions no watcher can vouch for.
    ///
    /// It is not a claim that the session died. A single long build emits no hook events
    /// while it runs, so it will cross any threshold eventually; what the phase says is
    /// exactly what is known — nothing has been heard — and one event brings the session
    /// straight back. Half an hour is chosen so that ordinary long builds stay clear of it.
    public static let defaultDisconnectAfter: TimeInterval = 1_800

    /// Age is only worth showing where the session claims to be doing something: a phase
    /// that explains its own quiet has nothing for a clock to add.
    public static func tracksFreshness(for phase: SessionPhase) -> Bool {
        phase.claimsWork
    }
}
