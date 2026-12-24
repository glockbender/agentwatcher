import AgentWatchCore
import AgentWatchCoreBridge
import Foundation

/// Each session's peak memory and CPU time, kept between launches so a closed session still has
/// figures to show (`ResourceHistory`).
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
    private(set) var history: ResourceHistory
    /// Open sessions the history holds a record for, as of the last session list. One leaving
    /// this set is a session that ended, and its record goes to disk.
    private var watched: Set<String> = []
    private var open: Set<String> = []

    /// - Parameter directoryURL: where the file lives. Given only by tests, which must not
    ///   write into the running user's Application Support.
    init(fileManager: FileManager = .default, directoryURL: URL? = nil) {
        let directory = directoryURL ?? AgentWatchPaths.supportDirectory()
        let file = directory?.appendingPathComponent("session-resources.json")
        let data = file.flatMap { fileManager.contents(atPath: $0.path) }
        let records = data.flatMap(MemoryFilesCore.readResourceHistory)
        fileURL = data != nil && records == nil ? nil : file
        history = ResourceHistory(records: records ?? [:])
    }

    func add(_ report: ResourceReport) {
        history.add(report)
        watched.formUnion(open.intersection(report.sessions.keys))
    }

    func sessionsChanged(_ sessions: [SessionSnapshot]) {
        open = Set(sessions.filter { $0.phase != .sessionClosed }.map(\.id))
        let ended = watched.subtracting(open)
        guard !ended.isEmpty else {
            return
        }
        watched.subtract(ended)
        save()
    }

    /// Writes every record now. Called at quit, so open sessions keep what they have gathered.
    func save() {
        // Fail open like every other write here: losing this costs a closed session its
        // figures, and it must never cost an event.
        guard let fileURL, let file = MemoryFilesCore.resourceHistoryFile(history.records) else {
            return
        }
        try? Data(file.utf8).write(to: fileURL, options: .atomic)
    }
}
