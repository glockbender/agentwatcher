import AgentWatchCore
import AgentWatchCoreBridge
import Foundation

/// The event log's entries and the file they are kept in. How many are kept, and whether an entry
/// is added to the file or the file is written again, is the core's (`EventLogCore`): trimming on
/// every entry meant rewriting the whole log for each event.
@MainActor
final class EventDebugLog {
    private let fileURL: URL?
    private let formatter: DateFormatter
    /// The window's backlog, kept here rather than re-read from disk on every append.
    private var entries: [String]
    /// What the file is known to hold, `nil` when there is no file to write or the core stopped
    /// answering about it.
    private var file: EventLogCore.FileCount?

    /// - Parameter directoryURL: where the log lives. Given only by tests, which must not
    ///   write into the running user's Application Support.
    init(fileManager: FileManager = .default, directoryURL: URL? = nil) {
        formatter = DateFormatter()
        formatter.dateFormat = "HH:mm:ss"

        var fileURL: URL?
        do {
            guard let directoryURL = directoryURL ?? Self.defaultDirectoryURL(fileManager: fileManager) else {
                throw CocoaError(.fileNoSuchFile)
            }
            try fileManager.createDirectory(
                at: directoryURL,
                withIntermediateDirectories: true,
                attributes: [.posixPermissions: 0o700]
            )
            fileURL = directoryURL.appendingPathComponent("event-debug.log")
        } catch {
            fileURL = nil
        }

        let stored = Self.storedEntries(at: fileURL)
        // A file nobody could read is left alone for this launch: a later rewrite would put the
        // new entries in place of every line it holds.
        self.fileURL = stored == nil ? nil : fileURL
        file = EventLogCore.opened(lines: stored?.entries.count ?? 0)
        entries = Array((stored?.entries ?? []).suffix(EventLogRules.maximumEntryCount))
        if let stored, stored.needsRewrite, let fileURL { rewrite(to: fileURL) }
    }

    private static func defaultDirectoryURL(fileManager: FileManager) -> URL? {
        AgentWatchPaths.supportDirectory(fileManager: fileManager)
    }

    /// How many lines the file holds, for a test that checks the log stays bounded.
    var storedLineCount: Int {
        file?.linesOnDisk ?? 0
    }

    func recentEntries() -> [String] {
        entries
    }

    func makeEntry(for message: String) -> String? {
        EventLogRules.entry(time: formatter.string(from: .now), message: message)
    }

    func append(_ entry: String) {
        guard let fileURL, let entry = EventLogRules.bounded(entry) else {
            return
        }

        entries.append(entry)
        if entries.count > EventLogRules.maximumEntryCount {
            entries.removeFirst(entries.count - EventLogRules.maximumEntryCount)
        }

        // The handle is opened and closed each time rather than held. A handle kept open across
        // a rewrite would go on appending to the replaced file, which no longer has a name and
        // so cannot be found again by anything measuring the disk.
        let handle = FileHandle(forWritingAtPath: fileURL.path)
        defer { try? handle?.close() }
        let line = Data("\(entry)\n".utf8)
        guard let file, let answer = EventLogCore.next(file, size: try? handle?.seekToEnd(), bytes: line.count)
        else { return }
        self.file = answer.file
        switch answer.step {
        case .nothing:
            // The window still has every entry.
            break
        case .append:
            // A line that did not get there falls back to the rewrite, which also brings back a
            // file somebody deleted underneath us.
            if let handle, (try? handle.write(contentsOf: line)) != nil {
                self.file = EventLogCore.appended(answer.file)
            } else {
                rewrite(to: fileURL)
            }
        case .rewrite:
            rewrite(to: fileURL)
        }
    }

    private func rewrite(to fileURL: URL) {
        guard let file else { return }
        let contents = entries.joined(separator: "\n") + "\n"
        let succeeded = (try? contents.write(to: fileURL, atomically: true, encoding: .utf8)) != nil
        if succeeded {
            try? FileManager.default.setAttributes([.posixPermissions: 0o600], ofItemAtPath: fileURL.path)
        }
        self.file = EventLogCore.rewritten(file, succeeded: succeeded, entries: entries.count)
    }

    /// `nil` when the file's bytes were read and nobody could say what they hold.
    private static func storedEntries(at fileURL: URL?) -> (entries: [String], needsRewrite: Bool)? {
        guard let fileURL, let handle = try? FileHandle(forReadingFrom: fileURL) else {
            return ([], false)
        }
        defer { try? handle.close() }
        do {
            let limit = EventLogCore.words.maximumFileByteCount
            let size = try handle.seekToEnd()
            let offset = size > limit ? size - UInt64(limit) : 0
            try handle.seek(toOffset: offset)
            let data = try handle.read(upToCount: limit) ?? Data()
            return EventLogRules.stored(tail: data, cut: offset > 0)
        } catch {
            return ([], false)
        }
    }
}
