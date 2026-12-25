import AgentWatchCore
import AgentWatchCoreBridge
import Darwin
import Foundation

/// Finds the agents running on this machine, whether or not any of them has ever spoken to
/// the app.
///
/// The counterpart of `AgentProcessLocator`, which answers the same kind of question about
/// one process the app already has in hand. This lists the machine's processes and Claude
/// Code's records of its own; which of them is a session is the core's to say
/// (`ClaudeProcessRules::live_sessions`, asked through `ProcessSearch`).
///
/// Measured on macOS 27.2 with 969 processes, in a release build: a search takes 19 ms, 12 of
/// them reading what the kernel keeps of each process and 2 asking the core. That is little enough
/// wherever the app already has a reason to look, and too much for a timer of its own.
public enum AgentProcessScanner {
    /// Every live agent session that can be found from processes, as much as a row can
    /// honestly say about one.
    ///
    /// - Parameter folders: where each agent keeps its own records of its processes. Claude's
    ///   say which process is which session, and a Claude run from a listed folder keeps them
    ///   there rather than in the default one.
    /// - Returns: `nil` when the search gave no answer. That is no sign that the agents are gone.
    public static func liveAgentProcesses(in folders: AgentFolders) -> [DiscoveredAgentProcess]? {
        search(claudeFolders: folders.folders(for: .claude))?.liveSessions(ownProcessID: getpid())
    }

    /// Whether some Claude process was started with exactly these words after the program.
    ///
    /// Asked before a background session's press opens a viewer of its own, so that a second
    /// press finds the first viewer's tab instead of opening another. `nil` when the search gave no
    /// answer.
    public static func isClaudeRunning(withWords words: [String], claudeFolders: [URL]) -> Bool? {
        search(claudeFolders: claudeFolders)?.isClaudeRunning(withWords: words)
    }

    private static func search(claudeFolders: [URL]) -> ProcessSearch? {
        let processes = allProcessIDs().compactMap(AgentProcessLocator.process(_:))
        guard
            let records = ClaudeSessionRegistry.records(
                of: Set(processes.map(\.processID)), inFolders: claudeFolders)
        else { return nil }
        return ProcessSearch(
            processes: processes,
            records: records,
            kernel: ProcessSearch.Kernel(
                arguments: AgentProcessLocator.commandArguments(of:),
                folder: AgentProcessLocator.workingDirectoryPath(of:)))
    }

    static func allProcessIDs() -> [Int32] {
        let reported = proc_listallpids(nil, 0)
        guard reported > 0 else {
            return []
        }
        // Room to spare, because processes start between the two calls and the kernel fills
        // as much of the buffer as it is given without saying that it had more.
        var identifiers = [Int32](repeating: 0, count: Int(reported) * 2)
        // Both calls answer in processes, not bytes: `libproc` divides the kernel's byte count
        // by `sizeof(int)` before returning it. Read as bytes and divided once more, the
        // answer kept a quarter of the list — the newest quarter, since the kernel lists
        // newest first — so an agent running since yesterday was invisible and one a day old
        // flickered in and out at the boundary. `testProcessListingReachesLaunchd` holds this.
        let listed = proc_listallpids(&identifiers, Int32(identifiers.count * MemoryLayout<Int32>.size))
        guard listed > 0 else {
            return []
        }
        return Array(identifiers.prefix(Int(listed))).filter { $0 > 0 }
    }
}
