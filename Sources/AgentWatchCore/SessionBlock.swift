import Foundation

/// The four blocks a list of sessions can be cut into, top to bottom as a person arranges
/// them. Which block a session is in, and the order itself, are the Rust core's
/// (`native/core/src/ordering.rs`), asked through `AgentWatchCoreBridge`.
public enum SessionBlock: String, CaseIterable, Sendable {
    /// Alive, in any phase, and either at work at some point or new enough to still be.
    case active
    /// Nothing is happening and nothing is expected: the app has no signal from it, or it never
    /// had a turn and has been silent long enough to say nobody is coming to give it one.
    case inactive
    /// Stopped by something going wrong: a failed turn, or a terminal closed under a running
    /// agent.
    case broken
    /// Over.
    case closed
}

/// How a list of sessions is ordered.
public enum SessionOrder: String, CaseIterable, Sendable {
    /// In the order the app first saw them, closed ones last. Rows never move by themselves.
    case arrival
    /// By the icon's groups — needs you, working, done, idle, closed — and within a group the
    /// session that joined it last first.
    case attention
    /// Whatever was heard from last first, closed ones last. The busiest list of the four.
    case recentActivity
    /// By `SessionBlock`, in the order a person arranged the blocks, and within a block the
    /// session that joined it last first.
    case blocks
}
