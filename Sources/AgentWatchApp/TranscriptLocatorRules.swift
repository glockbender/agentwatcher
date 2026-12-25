import AgentWatchCore
import AgentWatchCoreBridge
import Foundation

/// Which file is a session's transcript, for this app's own searches, asked of the core
/// (`TranscriptLocatorCore`). `TranscriptLocator` in `AgentWatchCore` holds the same rule for
/// `AgentWatchLookup`, which asks it for the project window and Codex profile limits and has no
/// bridge to the core.
///
/// The walk stays here: the files under a root are listed as `TranscriptLocator` lists them,
/// asked about one root at a time, and only a file whose name matched is resolved and placed.
/// Unlike `TranscriptLocator`, a root is listed to the end before the core is asked, so a match
/// early in a large folder costs the whole listing: 77 ms for 2049 files in a debug build.
enum TranscriptLocatorRules {
    /// The root among these that holds a transcript, so that what lies beside the root is read
    /// from the folder the transcript came from.
    static func root(containing transcript: URL, source: AgentSource, among roots: [URL]) -> URL? {
        answeredRoot(containing: transcript, source: source, among: roots) ?? nil
    }

    /// The same, the outer `nil` when the core gave no answer.
    private static func answeredRoot(
        containing transcript: URL, source: AgentSource, among roots: [URL]
    ) -> URL?? {
        let file = transcript.resolvingSymlinksInPath().standardizedFileURL.pathComponents
        let canonical = roots.map { (AgentFolders.canonicalPath(of: $0) as NSString).pathComponents }
        guard let answer = TranscriptLocatorCore.root(containing: file, source: source, among: canonical) else {
            return nil
        }
        return .some(answer.flatMap { roots.indices.contains($0) ? roots[$0] : nil })
    }

    /// The transcript for one session in the first of these roots that has it, or `nil` when no
    /// file's name matches. Nothing is opened and nothing is read.
    static func locate(
        sessionLabel: String, source: AgentSource, roots: [URL], fileManager: FileManager = .default
    ) -> URL? {
        search(sessionLabel: sessionLabel, source: source, roots: roots, fileManager: fileManager) ?? nil
    }

    /// The same, the outer `nil` when the core gave no answer: not a transcript that is not there.
    static func search(
        sessionLabel: String, source: AgentSource, roots: [URL], fileManager: FileManager = .default
    ) -> URL?? {
        for root in roots {
            guard !Task.isCancelled else { return .some(nil) }
            let files = transcriptFiles(in: root, fileManager: fileManager)
            guard !files.isEmpty else { continue }
            guard
                let matching = TranscriptLocatorCore.matching(
                    sessionLabel, among: files.map(\.lastPathComponent), source: source)
            else { return nil }
            for index in matching.filter(files.indices.contains).sorted() {
                guard !Task.isCancelled else { return .some(nil) }
                guard let placed = answeredRoot(containing: files[index], source: source, among: [root]) else {
                    return nil
                }
                if placed != nil {
                    return files[index]
                }
            }
        }
        return .some(nil)
    }

    /// The files of these Codex threads, by label, without a walk through the history: this is
    /// asked at every read while a subagent's dialog is open. Codex puts a thread into the folder
    /// of the day it began, and a subagent that asks now began with its session, or on one of the
    /// newest days of its folder.
    static func locateRecentCodexThreads(
        _ labels: [String], beside session: URL?, roots: [URL], fileManager: FileManager = .default
    ) -> [String: URL] {
        var folders = session.map { [$0.deletingLastPathComponent()] } ?? []
        for folder in roots.flatMap({ newestDays(in: $0, fileManager: fileManager) })
        where !folders.contains(where: { $0.path == folder.path }) {
            folders.append(folder)
        }
        var found: [String: URL] = [:]
        for folder in folders where found.count < labels.count {
            guard !Task.isCancelled else { return [:] }
            let names = ((try? fileManager.contentsOfDirectory(atPath: folder.path)) ?? []).filter {
                $0.hasSuffix(".jsonl")
            }
            guard !names.isEmpty else { continue }
            for label in labels where found[label] == nil {
                let matching = TranscriptLocatorCore.matching(label, among: names, source: .codex) ?? []
                found[label] = matching.filter(names.indices.contains).map { folder.appendingPathComponent(names[$0]) }
                    .first { self.root(containing: $0, source: .codex, among: roots) != nil }
            }
        }
        return found
    }

    /// The two newest `year/month/day` folders under a Codex root. Two, because a turn can run
    /// over midnight.
    private static func newestDays(in root: URL, fileManager: FileManager) -> [URL] {
        func newest(in folder: URL) -> [URL] {
            ((try? fileManager.contentsOfDirectory(atPath: folder.path)) ?? [])
                .filter { !$0.isEmpty && $0.allSatisfy(\.isWholeNumber) }.sorted(by: >)
                .map { folder.appendingPathComponent($0, isDirectory: true) }
        }
        var days: [URL] = []
        for year in newest(in: root) {
            for month in newest(in: year) {
                days += newest(in: month).prefix(2 - days.count)
                if days.count == 2 { return days }
            }
        }
        return days
    }

    /// The files under `root` that could be transcripts, in the order the system lists them,
    /// skipping what is hidden and what is inside a package, as `TranscriptLocator` walks.
    private static func transcriptFiles(in root: URL, fileManager: FileManager) -> [URL] {
        guard
            let enumerator = fileManager.enumerator(
                at: root, includingPropertiesForKeys: nil, options: [.skipsHiddenFiles, .skipsPackageDescendants])
        else { return [] }
        var files: [URL] = []
        for case let url as URL in enumerator {
            guard !Task.isCancelled else { return [] }
            if url.pathExtension == "jsonl" {
                files.append(url)
            }
        }
        return files
    }
}
