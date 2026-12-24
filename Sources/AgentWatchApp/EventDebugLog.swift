import AgentWatchCore
import Foundation

@MainActor
final class EventDebugLog {
    /// How many entries the window keeps. Not private so the tests can state the rule in
    /// terms of the cap rather than repeat its value, which is a tuning choice.
    nonisolated static let maximumEntryCount = 500
    static let maximumFileByteCount = 1024 * 1024
    /// How far the file is allowed to run past the cap before it is rewritten. Trimming on
    /// every entry meant reading, joining and atomically rewriting the whole log for each
    /// event; letting it grow to twice the cap turns that into one rewrite per `maximumEntryCount`
    /// events and a single appended line for the rest.
    nonisolated static let maximumLinesOnDisk = maximumEntryCount * 2

    private let fileURL: URL?
    private let formatter: DateFormatter
    /// The window's backlog, kept here rather than re-read from disk on every append.
    private var entries: [String]
    private var linesOnDisk: Int
    /// Entries still to arrive before a failed rewrite is tried again, or `nil` when the last
    /// one worked. Without it a disk that refuses the rewrite — full, or read-only — had the
    /// whole log joined and written out again for every event, each time for nothing.
    private var entriesBeforeRetry: Int?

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
        linesOnDisk = stored?.entries.count ?? 0
        entries = Array((stored?.entries ?? []).suffix(Self.maximumEntryCount))
        if let stored, stored.needsRewrite, let fileURL { rewrite(to: fileURL) }
    }

    private static func defaultDirectoryURL(fileManager: FileManager) -> URL? {
        AgentWatchPaths.supportDirectory(fileManager: fileManager)
    }

    /// How many lines the file holds, for a test that checks the log stays bounded.
    var storedLineCount: Int {
        linesOnDisk
    }

    func recentEntries() -> [String] {
        entries
    }

    func makeEntry(for message: String) -> String? {
        EventLogRules.entry(time: formatter.string(from: .now), message: message)
    }

    func append(_ entry: String) {
        guard let fileURL, let entry = Self.boundedEntry(entry) else {
            return
        }

        entries.append(entry)
        if entries.count > Self.maximumEntryCount {
            entries.removeFirst(entries.count - Self.maximumEntryCount)
        }

        if let waiting = entriesBeforeRetry, waiting > 0 {
            // Nothing reaches the disk meanwhile: an append would be the growth the failed
            // compaction was meant to stop. The window still has every entry.
            entriesBeforeRetry = waiting - 1
            return
        }
        guard linesOnDisk < Self.maximumLinesOnDisk, appendLine(entry, to: fileURL) else {
            rewrite(to: fileURL)
            return
        }
        linesOnDisk += 1
    }

    /// One line onto the end of the file. Answers whether it got there — a failure falls back
    /// to the rewrite, which also recreates a file somebody deleted underneath us.
    ///
    /// The handle is opened and closed each time rather than held. A handle kept open across
    /// a rewrite would go on appending to the replaced file, which no longer has a name and
    /// so cannot be found again by anything measuring the disk.
    private func appendLine(_ entry: String, to fileURL: URL) -> Bool {
        guard let handle = FileHandle(forWritingAtPath: fileURL.path) else {
            return false
        }
        defer { try? handle.close() }
        let data = Data("\(entry)\n".utf8)
        guard
            let size = try? handle.seekToEnd(),
            size <= UInt64(Self.maximumFileByteCount - data.count),
            (try? handle.write(contentsOf: data)) != nil
        else {
            return false
        }
        return true
    }

    private func rewrite(to fileURL: URL) {
        let contents = entries.joined(separator: "\n") + "\n"
        do {
            try contents.write(to: fileURL, atomically: true, encoding: .utf8)
            try? FileManager.default.setAttributes([.posixPermissions: 0o600], ofItemAtPath: fileURL.path)
            linesOnDisk = entries.count
            entriesBeforeRetry = nil
        } catch {
            // Keep the old count so a failed compaction cannot reopen an append allowance, and
            // wait as long as a working log waits between two rewrites before trying again.
            entriesBeforeRetry = Self.maximumEntryCount
        }
    }

    static func boundedEntry(_ entry: String) -> String? {
        EventLogRules.bounded(entry)
    }

    /// `nil` when the file's bytes were read and nobody could say what they hold.
    private static func storedEntries(at fileURL: URL?) -> (entries: [String], needsRewrite: Bool)? {
        guard let fileURL, let handle = try? FileHandle(forReadingFrom: fileURL) else {
            return ([], false)
        }
        defer { try? handle.close() }
        do {
            let size = try handle.seekToEnd()
            let offset = size > maximumFileByteCount ? size - UInt64(maximumFileByteCount) : 0
            try handle.seek(toOffset: offset)
            let data = try handle.read(upToCount: maximumFileByteCount) ?? Data()
            return EventLogRules.stored(tail: data, cut: offset > 0)
        } catch {
            return ([], false)
        }
    }
}
