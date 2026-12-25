import AgentWatchCore
import AgentWatchCoreBridge
import Foundation

/// Each session's peak memory and CPU time, kept between launches so a closed session still has
/// figures to show (`KeptResources`).
///
/// In `session-resources.json` beside `sessions-remembered.json`, and for the same reason: the
/// `UserDefaults` domain changes with how the app was launched.
///
/// Written when a session that has a record ends — closed, or its row gone — and when the app
/// quits. Not on every reading: the figures of an open session move every five seconds, and
/// what a crash costs is the last stretch of an open session's figures, nothing of a closed one.
@MainActor
final class ResourceHistoryStore {
    /// Nil also when the core did not read the file that is there: nothing is written over
    /// figures nobody read.
    private let fileURL: URL?
    private var kept: KeptResources

    /// - Parameter directoryURL: where the file lives. Given only by tests, which must not
    ///   write into the running user's Application Support.
    init(fileManager: FileManager = .default, directoryURL: URL? = nil) {
        let directory = directoryURL ?? AgentWatchPaths.supportDirectory()
        let file = directory?.appendingPathComponent("session-resources.json")
        let data = file.flatMap { fileManager.contents(atPath: $0.path) }
        let read = data.flatMap(KeptResources.init(file:))
        fileURL = data != nil && read == nil ? nil : file
        kept = read ?? KeptResources()
    }

    func add(_ report: ResourceReport) {
        kept.add(report)
    }

    func sessionsChanged(_ sessions: [SessionSnapshot]) {
        // While watching is off nothing is measured, and nothing crosses to the core.
        guard kept.awaitsAnEnd else {
            return
        }
        let open = Set(sessions.filter { $0.phase != .sessionClosed }.map(\.id))
        write(kept.openSessionsChanged(open))
    }

    /// Writes every record now. Called at quit, so open sessions keep what they have gathered.
    func save() {
        write(kept.save())
    }

    private func write(_ file: String?) {
        // Fail open like every other write here: losing this costs a closed session its
        // figures, and it must never cost an event.
        guard let fileURL, let file else {
            return
        }
        try? Data(file.utf8).write(to: fileURL, options: .atomic)
    }
}
