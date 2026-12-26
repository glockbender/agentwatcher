import Foundation
import Security

/// Whether a program inside an application may be started without macOS putting its "damaged"
/// window on the person's screen: its signature is whole and Apple has notarized it.
///
/// A program outside any application is not looked at: a script from npm carries no signature, and
/// macOS starts it all the same. One inside an unfinished download fails the check, which is the
/// case this is for (ADR-0074).
public enum ProgramSignature {
    /// Links are followed: a link to a program in an application starts that one.
    ///
    /// A yes is kept while the app runs, until the program or its signature changes. A no is kept for
    /// a minute: a download that fills a file in place changes no date looked at here, and the version
    /// it brought would stay refused until Agent Watch is started anew. The check reads the whole program, so a
    /// caller on the main thread hands it off: 0.2–0.5 seconds for Claude Code 2.1.354 and Codex
    /// 0.180.0-alpha.5.1, and several times that on a busy Mac.
    public static func isSound(_ path: String) -> Bool {
        isSound(path, now: Date.init, check: isWhole)
    }

    static func isSound(_ path: String, now: () -> Date, check: (URL) -> Bool) -> Bool {
        guard let started = started(by: path) else { return true }
        let seen = Seen(started)
        if let known = answer(about: seen, now: now()) { return known }
        let answer = check(started)
        lock.withLock { answers[seen] = (answer, now()) }
        return answer
    }

    /// `isSound` without the check: a program with no answer to go by is taken for a good one. A no
    /// runs out here too, or the page would go on hiding the program and nobody would ask again.
    public static func mayBeSound(_ path: String) -> Bool {
        mayBeSound(path, now: Date())
    }

    static func mayBeSound(_ path: String, now: Date) -> Bool {
        guard let started = started(by: path) else { return true }
        return answer(about: Seen(started), now: now) ?? true
    }

    private static func answer(about seen: Seen, now: Date) -> Bool? {
        guard let known = lock.withLock({ answers[seen] }) else { return nil }
        return known.isSound || abs(now.timeIntervalSince(known.given)) < 60 ? known.isSound : nil
    }

    /// What starting the program at `path` starts, or `nil` when that is outside any application.
    /// Codex's package has a shell script for its entry, which carries no signature and starts the
    /// application beside it.
    private static func started(by path: String) -> URL? {
        let program = URL(fileURLWithPath: path).resolvingSymlinksInPath()
        guard program.path.contains(".app/") else { return nil }
        guard program.path.hasSuffix("/codex-cli/bin/codex") else { return program }
        return program.deletingLastPathComponent().deletingLastPathComponent()
            .appendingPathComponent("CodexCLI.app/Contents/MacOS/codex")
    }

    private static func isWhole(_ program: URL) -> Bool {
        var code: SecStaticCode?
        var notarized: SecRequirement?
        guard SecStaticCodeCreateWithPath(program as CFURL, [], &code) == errSecSuccess, let code,
            SecRequirementCreateWithString("anchor apple generic and notarized" as CFString, [], &notarized)
                == errSecSuccess
        else { return false }
        // The ticket is in the application, so nothing has to be asked over the network.
        let flags = SecCSFlags(rawValue: kSecCSStrictValidate).union(.noNetworkAccess)
        return SecStaticCodeCheckValidity(code, flags, notarized) == errSecSuccess
    }

    /// The program, the two files its signature is in and the folder that holds them, which changes
    /// when a file comes into it: an answer must not outlive the version it was about.
    private struct Seen: Hashable {
        let path: String
        let file: UInt64?
        let written: [Date?]

        init(_ program: URL) {
            path = program.path
            let contents = program.deletingLastPathComponent().deletingLastPathComponent()
            let files = [
                program, contents, contents.appendingPathComponent("CodeResources"),
                contents.appendingPathComponent("_CodeSignature/CodeResources"),
            ].map { try? FileManager.default.attributesOfItem(atPath: $0.path) }
            file = (files[0]?[.systemFileNumber] as? NSNumber)?.uint64Value
            written = files.map { $0?[.modificationDate] as? Date }
        }
    }

    private static let lock = NSLock()
    nonisolated(unsafe) private static var answers: [Seen: (isSound: Bool, given: Date)] = [:]
}
