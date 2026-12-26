import Foundation

/// What one `get_usage` reply of Claude Code said. The core reads it (`claude_usage`).
public enum ClaudeUsageReply: Equatable, Sendable {
    case limits(AgentUsageLimits)
    /// Asking again cannot help until the app is restarted: the sign-in has no plan limits, or
    /// this Claude Code does not know the request or words its reply in a way the core cannot read.
    case endsAsking
    /// Claude Code could not read the limits this time. The next run may succeed.
    case notThisTime
    /// Not the reply to this request.
    case unrecognised
}

/// What decides when the app may start Claude Code to ask for the plan's usage itself.
///
/// Each run is a Claude Code session of its own in the organisation's OpenTelemetry metrics,
/// so the snapshot is the source and a run only tops it up (ADR-0026). Whether it is time is the
/// core's to say (`claude_usage`), from the two facts kept here. Attempts count, not successes, so
/// a run that fails is not repeated on the next tick.
public struct ClaudeUsageProbePolicy: Equatable, Sendable {
    public private(set) var lastAttemptAt: Date?
    /// Set once a run shows that asking the same program again cannot help.
    public private(set) var stopped = false

    public init() {}

    public mutating func recordAttempt(at moment: Date) {
        lastAttemptAt = moment
    }

    public mutating func stop() {
        stopped = true
    }

    /// Another program would be asked now. The last attempt still counts.
    public mutating func resume() {
        stopped = false
    }
}
