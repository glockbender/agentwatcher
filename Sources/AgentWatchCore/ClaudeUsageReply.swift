import Foundation

/// What one `get_usage` reply of Claude Code said. The core reads it (`claude_usage`).
public enum ClaudeUsageReply: Equatable, Sendable {
    case limits(AgentUsageLimits)
    /// The sign-in has no plan limits: an API key, Bedrock, Vertex, or a token without the
    /// scope that reads them. Asking again will not change that.
    case noPlanLimits
    /// Claude Code refused the request — one too old to know it does that.
    case refused
    /// The sign-in has plan limits, but Claude Code could not read them this time —
    /// offline, or held back after the server said "too many". The next run may succeed.
    case unavailableNow
    /// The reply to this request, in a shape the app does not know — a newer Claude Code
    /// that changed it. The same Claude Code will answer the same way next time.
    case unknownShape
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
    /// Set once a run shows that asking again cannot help, until the app is restarted.
    public private(set) var stopped = false

    public init() {}

    public mutating func recordAttempt(at moment: Date) {
        lastAttemptAt = moment
    }

    public mutating func stop() {
        stopped = true
    }
}
