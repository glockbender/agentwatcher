import Foundation

/// Splits the sampled processes between the live rows and the shared hosts.
///
/// The split itself is the Rust core's (`native/core/src/resource_attribution.rs`, rules in
/// `docs/proposals/resource-usage.md`); the app asks it through `AgentWatchCoreBridge`. What stays
/// here is what the sampler needs before there is anything to split.
public enum ResourceAttribution {
    /// The processes an open row's tree starts from: the agent's own and the viewer — the
    /// terminal a background session was sent from, which stays alive, shows the session and
    /// keeps MCP servers of its own (`SessionSnapshot.viewerProcessID`). The sampler walks down
    /// from these and attribution hands each process to the nearest one, so both read them here.
    public static func rootProcessIDs(of session: SessionSnapshot) -> [Int32] {
        guard session.phase != .sessionClosed else {
            return []
        }
        return [session.agentProcessID, session.viewerProcessID].compactMap { $0 }
    }

    public static func rootProcessIDs(of sessions: some Sequence<SessionSnapshot>) -> Set<Int32> {
        Set(sessions.flatMap { rootProcessIDs(of: $0) })
    }
}
