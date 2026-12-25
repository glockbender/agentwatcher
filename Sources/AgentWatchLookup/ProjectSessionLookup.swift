import AgentWatchCore
import AgentWatchCoreBridge
import AgentWatchGit
import Foundation

/// Paths stay inside the app. Only Git's common directory identifies a repository across worktrees.
public struct GitWorkingCopy: Equatable, Sendable {
    public let commonDirectory: URL
    public let root: URL
    /// The folder of the project the copy belongs to.
    public let projectURL: URL

    public init(commonDirectory: URL, root: URL) {
        self.commonDirectory = commonDirectory
        self.root = root
        projectURL = WorkingCopyRules.projectFolder(of: commonDirectory)
    }

    /// `timeout` is for each of the two questions Git is asked.
    public static func read(in directory: URL, timeout: TimeInterval = GitCommand.timeLimit) -> Self? {
        guard let common = path("--git-common-dir", in: directory, timeout: timeout),
            let root = path("--show-toplevel", in: directory, timeout: timeout)
        else { return nil }
        return Self(commonDirectory: common, root: root)
    }

    private static func path(_ option: String, in directory: URL, timeout: TimeInterval) -> URL? {
        guard
            let result = try? GitCommand.run(
                ["rev-parse", "--path-format=absolute", option], in: directory, timeout: timeout),
            result.status == 0, var path = String(data: result.output, encoding: .utf8), path.last == "\n"
        else { return nil }
        // Each query returns one path. Only Git's final delimiter is removed; a newline
        // inside the folder name is part of the path, not another result.
        path.removeLast()
        guard path.hasPrefix("/"), !path.utf8.contains(0) else { return nil }
        return URL(fileURLWithPath: path).resolvingSymlinksInPath().standardizedFileURL
    }
}

/// Evidence for a currently addressable desktop chat. A completed turn still has a chat;
/// a closed session, archived transcript or stale process record cannot supply one.
public struct ProjectSessionLocation: Equatable, Sendable {
    public let link: URL
    public let directory: URL?

    public init(link: URL, directory: URL?) {
        self.link = link
        self.directory = directory
    }
}

public struct ProjectSessionLookup: Sendable {
    private let folders: AgentFolders
    private let startTime: @Sendable (Int32) -> Date?
    private let transcriptFiles: TitleFileSystem?
    private let workingDirectory: @Sendable (Int32) -> String?

    public init(
        folders: AgentFolders, transcriptFiles: TitleFileSystem?,
        startTime: @escaping @Sendable (Int32) -> Date? = AgentProcessLocator.startTime(of:),
        workingDirectory: @escaping @Sendable (Int32) -> String? = AgentProcessLocator.workingDirectoryPath(of:)
    ) {
        self.folders = folders
        self.transcriptFiles = transcriptFiles
        self.startTime = startTime
        self.workingDirectory = workingDirectory
    }

    public static func isCandidate(_ session: SessionSnapshot) -> Bool {
        session.facts.isProjectCandidate
    }

    /// The folders the open sessions work in, or `nil` when one of them is not known: a missing
    /// location must keep the cleanup decision open.
    public func openWorkingFolders(of snapshots: [SessionSnapshot]) -> Set<URL>? {
        guard !snapshots.isEmpty else { return [] }
        let facts = snapshots.facts
        // Without an answer no folder is known, and a cleanup must not be offered.
        guard facts.count == snapshots.count else { return nil }
        let chats = zip(snapshots, facts).filter { $0.1.folderSource == .chat }.map(\.0)
        let directories = chats.isEmpty ? [:] : locationsByFile(of: chats) ?? [:]
        var folders: Set<URL> = []
        for (session, facts) in zip(snapshots, facts) {
            guard !Task.isCancelled else { return nil }
            switch facts.folderSource {
            case .nowhere: continue
            case .chat:
                guard let directory = directories[session.id]?.directory else { return nil }
                folders.insert(directory.resolvingSymlinksInPath().standardizedFileURL)
            case .process:
                // Only a session with no live process of its own leaves the answer unknown.
                guard let pid = session.agentProcessID, pid > 1,
                    let birth = AgentProcessLocator.startTime(of: pid), birth <= session.lastObservedAt,
                    let path = workingDirectory(pid), let directory = Self.absoluteDirectory(path),
                    AgentProcessLocator.startTime(of: pid) == birth
                else { return nil }
                folders.insert(directory.resolvingSymlinksInPath().standardizedFileURL)
            }
        }
        return folders
    }

    public func location(of session: SessionSnapshot) -> ProjectSessionLocation? {
        locations(of: [session])?[session.id]
    }

    /// `nil` when the core did not say which of these are chats to look for: that is no sign that
    /// they are gone.
    public func locations(of snapshots: [SessionSnapshot]) -> [String: ProjectSessionLocation]? {
        let facts = snapshots.facts
        guard facts.count == snapshots.count else { return nil }
        return locationsByFile(of: zip(snapshots, facts).filter(\.1.isProjectCandidate).map(\.0))
    }

    private func locationsByFile(of candidates: [SessionSnapshot]) -> [String: ProjectSessionLocation]? {
        let facts = candidates.facts
        guard facts.count == candidates.count else { return nil }
        let labelled = Array(zip(candidates, facts.map(\.transcriptLabel)))
        let labels = Set(labelled.filter { $0.0.source == .codex }.map(\.1))
        let files = TranscriptLocator.uniqueMatches(
            sessionLabels: labels, source: .codex, roots: TranscriptLocator.roots(for: .codex, in: folders))
        var found: [String: ProjectSessionLocation] = [:]
        for (session, label) in labelled {
            guard !Task.isCancelled else { break }
            found[session.id] = location(of: session, label: label, codexFile: files[label])
        }
        return found
    }

    private func location(of session: SessionSnapshot, label: String, codexFile: URL?) -> ProjectSessionLocation? {
        switch session.source {
        case .claude:
            guard let pid = session.agentProcessID, let record = claudeRecord(of: pid),
                let link = record.link(toSession: label)
            else { return nil }
            let directory = workingDirectory(pid).flatMap(Self.absoluteDirectory)
            guard claudeRecord(of: pid) == record else { return nil }
            return ProjectSessionLocation(link: link, directory: directory)
        case .codex:
            guard let file = codexFile, Self.isRegularTranscript(file),
                let link = DesktopLinkCore.link(
                    .codex(
                        transcriptStem: file.deletingPathExtension().lastPathComponent, sessionLabel: label))?.link
                    .flatMap(URL.init(string:))
            else { return nil }
            // The link and archive check need only a file name. With transcript reading off,
            // the app has no source for this chat's working folder.
            guard let transcriptFiles, !Task.isCancelled else {
                return ProjectSessionLocation(link: link, directory: nil)
            }
            let directory = Self.codexFolder(transcript: file, sessionLabel: label, files: transcriptFiles)
            return ProjectSessionLocation(link: link, directory: directory)
        }
    }

    private func claudeRecord(of processID: Int32) -> ClaudeSessionRecord? {
        ClaudeSessionRegistry.record(
            ofLiveProcess: processID, inFolders: folders.folders(for: .claude), startTime: startTime)
    }

    /// The folder a Codex thread was started for, as its own transcript says.
    public static func codexFolder(transcript: URL, sessionLabel: String, files: TitleFileSystem) -> URL? {
        files.readHead(transcript.path, SessionFilesCore.codexSessionMetaByteCount)
            .flatMap { SessionFilesCore.codexFolder(inHead: $0, sessionLabel: sessionLabel) }
    }

    static func isRegularTranscript(_ file: URL) -> Bool {
        let values = try? file.resourceValues(forKeys: [.isRegularFileKey, .isSymbolicLinkKey])
        return values?.isRegularFile == true && values?.isSymbolicLink == false
    }

    private static func absoluteDirectory(_ path: String) -> URL? {
        guard path.hasPrefix("/"), !path.utf8.contains(0) else { return nil }
        return URL(fileURLWithPath: path, isDirectory: true)
    }
}
