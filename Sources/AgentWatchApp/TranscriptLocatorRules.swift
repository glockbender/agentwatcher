import AgentWatchCore
import AgentWatchCoreBridge
import Foundation

/// Which file is a session's transcript, for this app's own searches, asked of the core
/// (`TranscriptLocatorCore`). If the core refuses, a release build falls back on
/// `TranscriptLocator`, and a debug build stops, as on any refusal of the bridge.
/// `TranscriptLocator` lives in `AgentWatchCore`; `AgentWatchLookup` asks it directly for the
/// project window and Codex profile limits, which do not ask the core yet.
///
/// The walk stays here: the files under a root are listed as `TranscriptLocator` lists them,
/// asked about one root at a time, and only a file whose name matched is resolved and placed.
/// Unlike `TranscriptLocator`, a root is listed to the end before the core is asked, so a match
/// early in a large folder costs the whole listing: 77 ms for 2049 files in a debug build.
enum TranscriptLocatorRules {
    /// The root among these that holds a transcript, so that what lies beside the root is read
    /// from the folder the transcript came from.
    static func root(containing transcript: URL, source: AgentSource, among roots: [URL]) -> URL? {
        let file = transcript.resolvingSymlinksInPath().standardizedFileURL.pathComponents
        let canonical = roots.map { (AgentFolders.canonicalPath(of: $0) as NSString).pathComponents }
        guard let answer = TranscriptLocatorCore.root(containing: file, source: source, among: canonical) else {
            return TranscriptLocator.root(containing: transcript, source: source, among: roots)
        }
        return answer.flatMap { roots.indices.contains($0) ? roots[$0] : nil }
    }

    /// The transcript for one session in the first of these roots that has it, or `nil` when no
    /// file's name matches. Nothing is opened and nothing is read.
    static func locate(
        sessionLabel: String, source: AgentSource, roots: [URL], fileManager: FileManager = .default
    ) -> URL? {
        for root in roots {
            guard !Task.isCancelled else { return nil }
            let files = transcriptFiles(in: root, fileManager: fileManager)
            guard !files.isEmpty else { continue }
            guard
                let matching = TranscriptLocatorCore.matching(
                    sessionLabel, among: files.map(\.lastPathComponent), source: source),
                matching.allSatisfy(files.indices.contains)
            else {
                return TranscriptLocator.locate(
                    sessionLabel: sessionLabel, source: source, roots: roots, fileManager: fileManager)
            }
            for index in matching.sorted() {
                guard !Task.isCancelled else { return nil }
                if self.root(containing: files[index], source: source, among: [root]) != nil {
                    return files[index]
                }
            }
        }
        return nil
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
