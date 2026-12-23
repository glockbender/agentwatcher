import AgentWatchCore
import AgentWatchCoreBridge
import Foundation

/// What the card says about memory and CPU, decided before the text is written.
typealias CardResources = CardCore.Resources

/// What the widget has to say about memory and CPU: nothing while watching is off, and no
/// figures until a reading names the session.
///
/// Read by the widget at every rebuild and never stored in a row's model: a figure changes
/// every five seconds, and a model that changed with it would rebuild every row that often.
/// Rows restate their numbers in place instead (`HUDSessionRowView.refreshResources`).
struct WidgetResources {
    var isWatching = false
    var showsInCard = false
    var report: ResourceReport?

    /// The session's total, while watching is on and a reading has it. A thread in ChatGPT.app or
    /// in the server terminals share that a reading does not hold has no command running, which
    /// is nothing rather than unknown.
    func figure(for snapshot: SessionSnapshot) -> ResourceFigure? {
        guard isWatching, let report else {
            return nil
        }
        if let session = report.sessions[snapshot.id] {
            return session.figure
        }
        return Self.isAppThread(snapshot) || snapshot.runsInASharedServer
            ? ResourceFigure(footprint: 0, cpuLoad: nil) : nil
    }

    /// What the session's hover card says, or `nil` for nothing: watching or the card's switch
    /// is off, or the session has no process to measure. The core decides (`card_resources`);
    /// a session it cannot read says nothing of memory.
    func card(for snapshot: SessionSnapshot) -> CardResources? {
        // Not a second copy of the rule: with watching or the switch off the core answers
        // nothing too, and the card asks every second while it is open.
        guard isWatching, showsInCard else {
            return nil
        }
        let reading = CardCore.Reading(
            isWatching: isWatching, showsInCard: showsInCard, hasReport: report != nil,
            held: report?.sessions[snapshot.id], application: report?.codexApplication)
        return CardCore.resources(of: snapshot, reading: reading) ?? nil
    }

    /// A Codex thread in ChatGPT.app: no process of its own — the agent is the app's shared
    /// `app-server` — so its hooks carry no process number, and a reading holds only the
    /// commands the thread started, found by the thread's id in their environment.
    static func isAppThread(_ snapshot: SessionSnapshot) -> Bool {
        snapshot.source == .codex && snapshot.clientKind == .desktop
            && ResourceAttribution.rootProcessIDs(of: snapshot).isEmpty
    }
}
