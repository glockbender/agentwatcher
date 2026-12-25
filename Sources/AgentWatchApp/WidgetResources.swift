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

    /// Each session's total, in order, while watching is on and there is a reading: the core
    /// says what a session the reading does not hold reads (`widget_row::row_figure`).
    func figures(for snapshots: [SessionSnapshot]) -> [ResourceFigure?] {
        guard isWatching, let report, !snapshots.isEmpty else {
            return snapshots.map { _ in nil }
        }
        let held = snapshots.map { report.sessions[$0.id]?.figure }
        // The core only fills what is missing, and most readings hold every row.
        return held.contains { $0 == nil } ? snapshots.rowFigures(holding: held) : held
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
}
