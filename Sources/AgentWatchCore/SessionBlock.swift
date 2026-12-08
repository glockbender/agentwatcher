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

    /// The order a fresh install shows them in: what a person is working with, then what is
    /// just sitting there, then what went wrong, then what is finished.
    public static let defaultOrder: [SessionBlock] = [.active, .inactive, .broken, .closed]

    /// Every block exactly once, in the stored order where the file gives one.
    ///
    /// A name this version does not know, or one given twice, is skipped; a block the file
    /// leaves out goes back in at its place in the default order. Leaving it out would take its
    /// sessions out of the widget, and a sort must never do that.
    public static func normalized(_ stored: [String]) -> [SessionBlock] {
        var blocks: [SessionBlock] = []
        for block in stored.compactMap(SessionBlock.init(rawValue:)) where !blocks.contains(block) {
            blocks.append(block)
        }
        return blocks + defaultOrder.filter { !blocks.contains($0) }
    }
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
