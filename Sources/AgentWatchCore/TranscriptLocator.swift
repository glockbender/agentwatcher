import Foundation

/// Finds the file a session writes, without a path ever crossing the socket.
///
/// The app knows a session only by its label, and a label is the session's own identifier put
/// through the redaction twice — see `HookCaptureRedactor.label(forRawIdentifier:)`. Both
/// agents happen to name a transcript after that same identifier, so the app can put every
/// file name it finds through the same function and look for its own label. Nothing is asked
/// of the sender and nothing new is accepted over the socket, which matters because anything
/// on this machine can connect to it: a field carrying a path would be a field telling the app
/// which file to open.
///
/// The cost of being told instead of looking is a convention this makes an assumption about.
/// If either agent renames its transcripts, or `CLAUDE_CONFIG_DIR` or `CODEX_HOME` moves the
/// root to a folder nobody listed (`AgentFolders`), nothing is found — and that is a reported
/// failure rather than wrong data, which is the property that makes the assumption acceptable.
/// `docs/transcript-reader.md` records when to revisit it.
public enum TranscriptLocator {
    public static func defaultRoot(for source: AgentSource, home: URL) -> URL {
        root(for: source, inFolder: AgentFolders.defaultFolder(for: source, home: home))
    }

    /// Where one of an agent's folders keeps its transcripts.
    public static func root(for source: AgentSource, inFolder folder: URL) -> URL {
        switch source {
        case .claude:
            folder.appendingPathComponent("projects", isDirectory: true)
        case .codex:
            folder.appendingPathComponent("sessions", isDirectory: true)
        }
    }

    /// The transcript roots of every folder this agent has.
    public static func roots(for source: AgentSource, in folders: AgentFolders) -> [URL] {
        folders.folders(for: source).map { root(for: source, inFolder: $0) }
    }

    /// The root among these that holds a transcript, so that what lies beside the root — the
    /// thread index Codex keeps there — is read from the folder the transcript came from.
    public static func root(containing transcript: URL, source: AgentSource, among roots: [URL]) -> URL? {
        let file = transcript.resolvingSymlinksInPath().standardizedFileURL
        let directory = file.deletingLastPathComponent()
        if source == .codex, directory.lastPathComponent == "archived_sessions" {
            return roots.first { AgentFolders.canonicalPath(of: $0) == directory.path }
        }
        if let folder = AgentFolders.folder(ofTranscriptAt: file.path, source: source) {
            let owner = AgentFolders.canonicalPath(of: root(for: source, inFolder: folder))
            return roots.first { AgentFolders.canonicalPath(of: $0) == owner }
        }

        // Older or flat layouts can still identify their closest projects/sessions directory.
        // A parent directory cannot claim a nested profile, even after the profile was removed.
        let marker = root(for: source, inFolder: directory).lastPathComponent
        let components = Array(file.pathComponents.dropLast())
        if let index = components.lastIndex(of: marker) {
            let owner = NSString.path(withComponents: Array(components[...index]))
            return roots.first { AgentFolders.canonicalPath(of: $0) == owner }
        }
        return roots.filter { file.path.hasPrefix(AgentFolders.canonicalPath(of: $0) + "/") }
            .max { $0.path.count < $1.path.count }
    }

    /// Where Codex keeps the name of every thread: one short record each, beside the sessions
    /// directory rather than inside it.
    ///
    /// Derived from the root the caller is already using, so a moved `CODEX_HOME` takes the
    /// index with it instead of leaving one of the two behind.
    public static func codexThreadIndex(inRoot root: URL) -> URL {
        root.deletingLastPathComponent().appendingPathComponent("session_index.jsonl")
    }

    /// Where Codex moves the transcript of a thread that was archived: one flat folder beside
    /// the sessions directory. Measured on 0.162.0-alpha.2 inside ChatGPT.app 26.1002.52244.
    public static func codexArchivedSessions(inRoot root: URL) -> URL {
        root.deletingLastPathComponent().appendingPathComponent("archived_sessions", isDirectory: true)
    }

    /// The transcript for one session, or `nil` when no file's name matches.
    ///
    /// Every name is hashed and compared; nothing is opened and nothing is read. Enumerating
    /// a root took 23 ms for 207 files and 3 ms for 236 when this was written, and it grows
    /// with a person's history, so a caller runs it when a session appears rather than on a
    /// tick — and off the main thread.
    public static func locate(
        sessionLabel: String,
        source: AgentSource,
        root: URL,
        fileManager: FileManager = .default
    ) -> URL? {
        var match: URL?
        visit(in: root, source: source, fileManager: fileManager) { label, file in
            if label == sessionLabel, Self.root(containing: file, source: source, among: [root]) != nil {
                match = file
            }
            return match == nil
        }
        return match
    }

    /// Lists the roots once when one window asks about many known sessions. Duplicate matches
    /// cannot identify a single profile or worktree, so neither copy is returned.
    public static func uniqueMatches(sessionLabels: Set<String>, source: AgentSource, roots: [URL]) -> [String: URL] {
        guard !sessionLabels.isEmpty else { return [:] }
        var files: [String: URL] = [:]
        var duplicates = Set<String>()
        for root in roots {
            visit(in: root, source: source, fileManager: .default) { label, file in
                guard !Task.isCancelled else { return false }
                if sessionLabels.contains(label), Self.root(containing: file, source: source, among: [root]) != nil {
                    if files.updateValue(file, forKey: label) != nil { duplicates.insert(label) }
                }
                return true
            }
            if Task.isCancelled { break }
        }
        for label in duplicates { files.removeValue(forKey: label) }
        return files
    }

    private static func visit(
        in root: URL, source: AgentSource, fileManager: FileManager, until visit: (String, URL) -> Bool
    ) {
        guard
            let enumerator = fileManager.enumerator(
                at: root, includingPropertiesForKeys: nil, options: [.skipsHiddenFiles, .skipsPackageDescendants])
        else { return }
        for case let url as URL in enumerator {
            guard !Task.isCancelled else { return }
            guard url.pathExtension == "jsonl" else { continue }
            guard
                let identifier = sessionIdentifier(
                    inFileNamed: url.deletingPathExtension().lastPathComponent, source: source)
            else { continue }
            if !visit(HookCaptureRedactor.label(forRawIdentifier: identifier), url) { break }
        }
    }

    /// The transcript for one session in the first of these roots that has it.
    ///
    /// One search per root, in order, so the default folder — where nearly every session is —
    /// costs what it always did, and a listed folder adds its own enumeration only when the
    /// default had nothing.
    public static func locate(
        sessionLabel: String,
        source: AgentSource,
        roots: [URL],
        fileManager: FileManager = .default
    ) -> URL? {
        for root in roots {
            guard !Task.isCancelled else { return nil }
            if let found = locate(sessionLabel: sessionLabel, source: source, root: root, fileManager: fileManager) {
                return found
            }
        }
        return nil
    }

    /// The session identifier a transcript is named after, or `nil` for a file that is not one.
    ///
    /// Claude names the file after the identifier alone. Codex prefixes a timestamp, so the
    /// identifier is the trailing part — matched by shape rather than by counting separators,
    /// because the timestamp contains separators of its own. A Claude subagent writes an
    /// `agent-…` file that is deliberately no session's transcript and fails the shape.
    public static func sessionIdentifier(inFileNamed name: String, source: AgentSource) -> String? {
        switch source {
        case .claude:
            return isUUIDShaped(name) ? name : nil
        case .codex:
            let candidate = String(name.suffix(36))
            return isUUIDShaped(candidate) ? candidate : nil
        }
    }

    /// `8-4-4-4-12` hexadecimal. Not `UUID(uuidString:)`: Codex identifiers are UUID-shaped
    /// but not all of them are valid UUIDs by version, and rejecting one on that ground would
    /// lose a session for a reason that has nothing to do with finding its file.
    private static func isUUIDShaped(_ value: String) -> Bool {
        let groups = value.split(separator: "-", omittingEmptySubsequences: false)
        guard groups.count == 5 else {
            return false
        }
        let lengths = [8, 4, 4, 4, 12]
        for (group, length) in zip(groups, lengths) {
            guard group.count == length, group.allSatisfy(\.isHexDigit) else {
                return false
            }
        }
        return true
    }
}
