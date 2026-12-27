import AgentWatchCore
import AgentWatchCoreBridge
import AgentWatchGit
import Darwin
import Foundation

/// Register the executable at its installed path. Updating the bundle never rewrites either profile.
struct GitHookInstaller {
    typealias Action = GitHookProfileCore.Action
    typealias State = GitHookProfileCore.State

    struct Failure: LocalizedError {
        let message: String
        var errorDescription: String? { message }
        init(_ message: String) { self.message = message }
    }

    let bundle: URL
    static func checkLocation(_ location: URL, readOnly: Bool) throws {
        let parts = location.pathComponents
        let translocated = parts.indices.contains { i in
            parts[i] == "AppTranslocation" && i + 2 < parts.count
                && UUID(uuidString: parts[i + 1]) != nil && parts[i + 2] == "d"
        }
        if translocated || readOnly {
            throw Failure(
                "Copy Agent Watch to Applications or another permanent writable volume, then open that copy to install its Git hook."
            )
        }
    }

    private static func checkLocation(ofBundle location: URL) throws {
        var fs = statfs()
        guard statfs(location.path, &fs) == 0 else {
            throw Failure("Could not identify the volume containing \(location.path).")
        }
        try checkLocation(location, readOnly: fs.f_flags & UInt32(MNT_RDONLY) != 0)
    }

    /// Whether the app will be found in the same place later.
    static func isPermanent(_ bundle: URL) -> Bool {
        (try? checkLocation(ofBundle: bundle.resolvingSymlinksInPath())) != nil
    }

    private func checkBundle() throws {
        let location = bundle.resolvingSymlinksInPath()
        try Self.checkLocation(ofBundle: location)
        let hook = script
        guard FileManager.default.isReadableFile(atPath: hook) else {
            throw Failure("This build is missing the Git protection hook: \(hook)")
        }
        let cli = bundle.appendingPathComponent("Contents/MacOS/AgentWatchGit")
        guard FileManager.default.isExecutableFile(atPath: cli.path) else {
            throw Failure("This build is missing the executable Git protection tool: \(cli.path)")
        }
        // Its own words are about Git, which does not run here.
        let report = try? BoundedCommand.run(
            executable: URL(fileURLWithPath: "/bin/bash"), arguments: [hook, "--check"], in: location,
            environment: ["PATH": "/usr/bin:/bin"], timeout: 10, outputLimit: 8192)
        guard let report, report.status == 0,
            String(decoding: report.output, as: UTF8.self).trimmingCharacters(in: .whitespacesAndNewlines)
                == "agent-watch-git-hook-ok"
        else {
            throw Failure(
                "The bundled AgentWatchGit executable failed its startup check. Install a working copy of Agent Watch, then try again."
            )
        }
    }

    /// The script the hook runs, in this copy of the app.
    var script: String { bundle.path + GitHookProfileCore.words.script }

    /// The file the hook is kept in: where a link leads, not the link.
    static func profileFile(for source: AgentSource, in profile: URL) -> URL {
        profile.appendingPathComponent(GitHookProfileCore.words.file(of: source)).resolvingSymlinksInPath()
    }

    /// Whether a profile that `apply` cannot make sense of may hold the app's hook: its script is
    /// named there, or the file cannot be opened to look.
    static func mayHoldTheHook(source: AgentSource, profile: URL) -> Bool {
        guard let data = try? Data(contentsOf: profileFile(for: source, in: profile)) else { return true }
        return GitHookProfileCore.mayHoldTheHook(data)
    }

    func apply(_ action: Action, source: AgentSource, profile: URL) throws -> State {
        if action == .install { try checkBundle() }
        // The hook may be behind it, and would come back with the disk.
        let named = profile.appendingPathComponent(GitHookProfileCore.words.file(of: source))
        if ToolingInstaller.isBehindALostLink(named) { throw ToolingInstallerError(.linkIsLost, at: named) }
        let url = Self.profileFile(for: source, in: profile)
        if !FileManager.default.fileExists(atPath: profile.path) {
            guard action == .install else { return .absent }
            try FileManager.default.createDirectory(
                at: profile, withIntermediateDirectories: true, attributes: [.posixPermissions: 0o700])
        }
        // Status is a snapshot of an atomically replaced file. Concurrent status reads
        // for Claude and Codex can share a profile directory without taking the write lock.
        if action == .status { return try edit(action, source: source, url: url) }
        let lock = try AgentProfileLock(profile)
        defer { withExtendedLifetime(lock) {} }
        return try edit(action, source: source, url: url)
    }

    private func edit(_ action: Action, source: AgentSource, url: URL) throws -> State {
        func read() throws -> Data? {
            do { return try Data(contentsOf: url) } catch let error as CocoaError
                where error.code == .fileReadNoSuchFile
            {
                return nil
            }
        }
        let original = try read()
        switch GitHookProfileCore.edit(original, action: action, source: source, script: script, file: url.path) {
        case nil: throw ToolingChangeUnanswered()
        case let .refused(reason): throw Failure(reason)
        case let .leave(state): return state
        case let .write(data, state):
            guard try read() == original else { throw ToolingInstallerError(.changedMeanwhile, at: url) }
            try data.write(to: url, options: .atomic)
            return state
        }
    }
}

/// Agent Watch's independent installers merge into the same client profiles.
final class AgentProfileLock {
    private let descriptor: Int32

    init(_ folder: URL) throws {
        let fd = open(folder.path, O_RDONLY | O_DIRECTORY | O_CLOEXEC)
        guard fd >= 0 else { throw GitHookInstaller.Failure("Could not open profile folder: \(folder.path)") }
        guard flock(fd, LOCK_EX | LOCK_NB) == 0 else {
            close(fd)
            throw ToolingInstallerError(.busy, at: folder)
        }
        descriptor = fd
    }

    deinit { close(descriptor) }
}
