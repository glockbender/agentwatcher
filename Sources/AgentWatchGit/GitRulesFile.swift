import AgentWatchCoreBridge
import Darwin
import Foundation

/// Git protection's rules file on disk, which the hook reads too. What its bytes say, and what a
/// change makes of them, is the core's (`GitRulesCore`).
public enum GitRulesFile {
    /// The file's bytes, or the rules nobody changed when there is no file. A file larger than the
    /// rules may be comes cut one byte past the limit, which is enough for the core to refuse it.
    public static func read(_ url: URL) throws -> Data {
        let file: FileHandle
        do {
            file = try FileHandle(forReadingFrom: url)
        } catch let error as CocoaError where error.code == .fileNoSuchFile || error.code == .fileReadNoSuchFile {
            return GitRulesCore.original
        }
        defer { try? file.close() }
        return try file.read(upToCount: GitRulesCore.maxBytes + 1) ?? Data()
    }

    public static func write(_ document: Data, to url: URL) throws {
        try FileManager.default.createDirectory(at: url.deletingLastPathComponent(), withIntermediateDirectories: true)
        try document.write(to: url, options: .atomic)
    }
}

/// A repository chosen on the page, with the key its rules are written under.
public struct GitProtectionRepository: Equatable, Sendable {
    public let folder: URL
    /// The repository's common Git folder, as the executor finds it for a command run anywhere in
    /// the repository or in one of its linked working copies (`canonical_directory` in
    /// `native/git-protection/src/levels.rs`): it compares the two letter for letter.
    public let key: String

    public init(folder: URL) throws {
        let result = try GitCommand.run(["rev-parse", "--git-common-dir"], in: folder)
        guard result.status == 0, var path = String(data: result.output, encoding: .utf8)
        else { throw Failure.invalidRepository }
        if path.hasSuffix("\n") { path.removeLast() }
        guard !path.isEmpty else { throw Failure.invalidRepository }
        let directory = path.hasPrefix("/") ? path : folder.path + "/" + path
        // Not Foundation's: it drops a leading `/private`, and the executor's `realpath` does not.
        guard let resolved = realpath(directory, nil) else { throw Failure.invalidRepository }
        defer { free(resolved) }
        self.folder = folder
        key = String(cString: resolved)
    }

    private enum Failure: LocalizedError {
        case invalidRepository

        var errorDescription: String? { GitRulesCore.texts.notARepository }
    }
}
