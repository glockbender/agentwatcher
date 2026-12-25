import AgentWatchCore
import Foundation

/// Finds the file a session writes, without a path ever crossing the socket.
///
/// The app knows a session only by its label, and both agents name a transcript after the
/// identifier that label is made of. So the core (`transcript_locator`) says which of the names
/// found are the transcript of which session, and which root a file belongs to; nothing is asked
/// of the sender. If either agent renames its transcripts, or a variable moves the root to a
/// folder nobody listed (`AgentFolders`), nothing is found — a reported failure rather than wrong
/// data. `docs/transcript-reader.md` records when to revisit it.
///
/// The walk is here: the files under a root are listed, asked about one root at a time, and only
/// a file whose name matched is resolved and placed. Nothing is opened and nothing is read. A
/// root is listed to the end before the core is asked, so a match early in a large folder costs
/// the whole listing: 77 ms for 2049 files in a debug build. A caller runs it when a session
/// appears rather than on a tick, and off the main thread.
public enum TranscriptLocator {
    // MARK: - Where transcripts are

    public static func defaultRoot(for source: AgentSource, home: URL) -> URL {
        root(for: source, inFolder: AgentFolders.defaultFolder(for: source, home: home))
    }

    /// Where one of an agent's folders keeps its transcripts.
    public static func root(for source: AgentSource, inFolder folder: URL) -> URL {
        folder.appendingPathComponent(SessionFilesCore.names.agent(source).transcripts, isDirectory: true)
    }

    /// The transcript roots of every folder this agent has.
    public static func roots(for source: AgentSource, in folders: AgentFolders) -> [URL] {
        folders.folders(for: source).map { root(for: source, inFolder: $0) }
    }

    /// Where Codex keeps the name of every thread: one short record each, beside the sessions
    /// directory rather than inside it.
    ///
    /// Derived from the root the caller is already using, so a moved `CODEX_HOME` takes the
    /// index with it instead of leaving one of the two behind.
    public static func codexThreadIndex(inRoot root: URL) -> URL {
        root.deletingLastPathComponent().appendingPathComponent(SessionFilesCore.names.codexThreadIndex)
    }

    /// Where Codex moves the transcript of a thread that was archived: one flat folder beside
    /// the sessions directory. Measured on 0.162.0-alpha.2 inside ChatGPT.app 26.1002.52244.
    public static func codexArchivedSessions(inRoot root: URL) -> URL {
        root.deletingLastPathComponent()
            .appendingPathComponent(SessionFilesCore.names.codexArchive, isDirectory: true)
    }

    /// The root among these that holds a transcript, so that what lies beside the root — the
    /// thread index Codex keeps there — is read from the folder the transcript came from.
    public static func root(containing transcript: URL, source: AgentSource, among roots: [URL]) -> URL? {
        answeredRoot(containing: transcript, source: source, among: roots) ?? nil
    }

    /// The same, the outer `nil` when the core gave no answer.
    private static func answeredRoot(
        containing transcript: URL, source: AgentSource, among roots: [URL]
    ) -> URL?? {
        let rule = Rule(
            rule: "rootContaining", source: source, file: components(of: transcript), roots: roots.map(components(of:)))
        guard let answer = RustCore.ask(Envelope(rule: rule), answering: Int?.self) else { return nil }
        return .some(answer.flatMap { roots.indices.contains($0) ? roots[$0] : nil })
    }

    // MARK: - One session

    public static func locate(
        sessionLabel: String, source: AgentSource, root: URL, fileManager: FileManager = .default
    ) -> URL? {
        locate(sessionLabel: sessionLabel, source: source, roots: [root], fileManager: fileManager)
    }

    /// The transcript for one session in the first of these roots that has it, or `nil` when no
    /// file's name matches. The default folder, where nearly every session is, costs one listing;
    /// a listed folder adds its own only when the default had nothing.
    public static func locate(
        sessionLabel: String, source: AgentSource, roots: [URL], fileManager: FileManager = .default
    ) -> URL? {
        search(sessionLabel: sessionLabel, source: source, roots: roots, fileManager: fileManager) ?? nil
    }

    /// The same, the outer `nil` when the core gave no answer: not a transcript that is not there.
    public static func search(
        sessionLabel: String, source: AgentSource, roots: [URL], fileManager: FileManager = .default
    ) -> URL?? {
        for root in roots {
            guard !Task.isCancelled else { return .some(nil) }
            guard
                let named = transcripts(of: [sessionLabel], source: source, under: root, fileManager: fileManager)
            else { return nil }
            for file in named {
                guard !Task.isCancelled else { return .some(nil) }
                guard let placed = answeredRoot(containing: file, source: source, among: [root]) else {
                    return nil
                }
                if placed != nil {
                    return file
                }
            }
        }
        return .some(nil)
    }

    // MARK: - Many sessions

    /// Lists the roots once when one window asks about many known sessions. Duplicate matches
    /// cannot identify a single profile or worktree, so neither copy is returned. A cancelled
    /// search has found nothing.
    public static func uniqueMatches(sessionLabels: Set<String>, source: AgentSource, roots: [URL]) -> [String: URL] {
        guard !sessionLabels.isEmpty else { return [:] }
        let files = roots.map {
            transcripts(of: sessionLabels, source: source, under: $0, fileManager: .default) ?? []
        }
        guard !Task.isCancelled, files.contains(where: { !$0.isEmpty }) else { return [:] }
        let rule = Rule(
            rule: "uniqueMatches", source: source, labels: sessionLabels.sorted(),
            searched: zip(roots, files).map { Searched(root: components(of: $0), files: $1.map(components(of:))) })
        let places = RustCore.ask(Envelope(rule: rule), answering: [String: [Int]].self) ?? [:]
        return places.compactMapValues { place in
            guard place.count == 2, files.indices.contains(place[0]), files[place[0]].indices.contains(place[1])
            else { return nil }
            return files[place[0]][place[1]]
        }
    }

    /// The files of these Codex threads, by label, without a walk through the history: this is
    /// asked at every read while a subagent's dialog is open. Codex puts a thread into the folder
    /// of the day it began, and a subagent that asks now began with its session, or on one of the
    /// newest days of its folder.
    public static func locateRecentCodexThreads(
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
            for label in labels where found[label] == nil {
                found[label] = (matching([label], among: names, source: .codex) ?? [])
                    .map { folder.appendingPathComponent(names[$0]) }
                    .first { root(containing: $0, source: .codex, among: roots) != nil }
            }
        }
        return found
    }

    // MARK: - The walk

    /// The newest `year/month/day` folders under a Codex root, as many as the core says may hold a
    /// subagent that asks now.
    private static func newestDays(in root: URL, fileManager: FileManager) -> [URL] {
        func newest(in folder: URL) -> [URL] {
            ((try? fileManager.contentsOfDirectory(atPath: folder.path)) ?? [])
                .filter { !$0.isEmpty && $0.allSatisfy(\.isWholeNumber) }.sorted(by: >)
                .map { folder.appendingPathComponent($0, isDirectory: true) }
        }
        let most = SessionFilesCore.names.newestDays
        var days: [URL] = []
        for year in newest(in: root) {
            for month in newest(in: year) {
                days += newest(in: month).prefix(most - days.count)
                if days.count == most { return days }
            }
        }
        return days
    }

    /// The files under `root` named as the transcripts of these sessions, in the order the system
    /// lists them, skipping what is hidden and what is inside a package; `nil` when the core gave
    /// no answer.
    private static func transcripts(
        of labels: Set<String>, source: AgentSource, under root: URL, fileManager: FileManager
    ) -> [URL]? {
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
        return matching(labels, among: files.map(\.lastPathComponent), source: source)?.map { files[$0] }
    }

    /// Which of `names`, by their place in the list, are the transcript of one of these sessions.
    private static func matching(_ labels: Set<String>, among names: [String], source: AgentSource) -> [Int]? {
        guard !names.isEmpty else { return [] }
        return RustCore.ask(
            Envelope(rule: Rule(rule: "matching", source: source, labels: labels.sorted(), names: names)),
            answering: [Int].self)?.filter(names.indices.contains)
    }

    /// A path as the core compares it: canonical, by its components, the system's root first.
    static func components(of url: URL) -> [String] {
        (AgentFolders.canonicalPath(of: url) as NSString).pathComponents
    }

    // MARK: - The question

    private struct Envelope: Encodable {
        let op = "transcriptLocatorRule"
        let rule: Rule
    }

    private struct Rule: Encodable {
        let rule: String
        let source: AgentSource
        var labels: [String]?
        var names: [String]?
        var file: [String]?
        var roots: [[String]]?
        var searched: [Searched]?
    }

    /// One root and the files found under it.
    private struct Searched: Encodable {
        let root: [String]
        let files: [[String]]
    }
}
