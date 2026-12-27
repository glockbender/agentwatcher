import AgentWatchCore
import AgentWatchCoreBridge
import Foundation
import XCTest

@testable import AgentWatchLookup

final class AgentInstallationLookupTests: XCTestCase {
    private var root: URL!

    override func setUpWithError() throws {
        // Resolved, because the keys are: the temporary folder is behind a link on macOS.
        root = FileManager.default.temporaryDirectory.resolvingSymlinksInPath()
            .appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
    }

    override func tearDownWithError() throws {
        try FileManager.default.removeItem(at: root)
    }

    func testExecutableInPathIsFoundWithoutRunningIt() throws {
        for source in AgentSource.allCases {
            let file = try program(source.rawValue)
            XCTAssertEqual(others(source, searchPath: root.path).first, file)
        }
    }

    /// Launched from Finder, the app sees none of the directories a shell adds to `PATH`, so
    /// the places installers and Node version managers use are looked at by name.
    func testTheHomeDirectoryPlacesAreFoundWithoutPath() throws {
        let layouts: [(AgentSource, String)] = [
            (.claude, ".claude/local/claude"),
            (.claude, ".volta/bin/claude"),
            (.codex, ".bun/bin/codex"),
            (.codex, ".nvm/versions/node/v22.11.0/bin/codex"),
        ]
        for (source, relative) in layouts {
            let file = try program(relative)
            XCTAssertEqual(others(source).first, file, relative)
            try FileManager.default.removeItem(atPath: file)
        }
    }

    func testDirectoryAndNonExecutableFileAreNotInstallationEvidence() throws {
        let folder = root.appendingPathComponent("claude")
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        let file = root.appendingPathComponent("codex")
        try Data().write(to: file)
        XCTAssertFalse(others(.claude, searchPath: root.path).contains(folder.path))
        XCTAssertFalse(others(.codex, searchPath: root.path).contains(file.path))
    }

    func testEveryVersionClaudeDesktopKeepsIsFoundWithItsVersion() throws {
        let folder = "Library/Application Support/Claude/claude-code"
        let app = root.appendingPathComponent("Applications/Claude.app")
        try FileManager.default.createDirectory(at: app, withIntermediateDirectories: true)
        let old = try program("\(folder)/2.1.353/aa46/claude.app/Contents/MacOS/claude")
        let new = try program("\(folder)/2.1.354/b8af/claude.app/Contents/MacOS/claude")
        // A download that has not come to its program yet.
        try FileManager.default.createDirectory(
            at: root.appendingPathComponent("\(folder)/2.1.355/c0de"), withIntermediateDirectories: true)

        let desktop = programs(.claude).desktop.sorted { $0.path < $1.path }
        XCTAssertEqual(desktop.map(\.path), [old, new])
        XCTAssertEqual(desktop.map(\.version), ["2.1.353", "2.1.354"])

        // Nothing updates what an app moved to the Trash left behind.
        try FileManager.default.removeItem(at: app)
        XCTAssertEqual(programs(.claude).desktop, [])
    }

    /// The command `codex` that the ChatGPT app puts on the search path is a link into it.
    func testTheCodexOfTheDesktopAppHasItsVersionAndSharesTheKeyOfALinkToIt() throws {
        let package = "Applications/ChatGPT.app/Contents/Resources/codex-cli"
        let program = try program("\(package)/bin/codex")
        try Data(#"{"layoutVersion": 1, "version": "0.180.0-alpha.5.1"}"#.utf8)
            .write(to: root.appendingPathComponent("\(package)/codex-package.json"))
        let link = root.appendingPathComponent(".local/bin/codex")
        try FileManager.default.createDirectory(
            at: link.deletingLastPathComponent(), withIntermediateDirectories: true)
        try FileManager.default.createSymbolicLink(at: link, withDestinationURL: URL(fileURLWithPath: program))

        let found = programs(.codex)
        XCTAssertEqual(found.desktop.map(\.path), [program])
        XCTAssertEqual(found.desktop.first?.version, "0.180.0-alpha.5.1")
        XCTAssertEqual(found.others.first, ToolingCore.ProgramPath(path: link.path, key: program))
    }

    /// The next one takes its place, and only the ones about to be started are asked about.
    func testAProgramWhoseSignatureDoesNotCheckOutIsNotStarted() throws {
        func desktop(_ version: String) -> ToolingCore.DesktopProgram {
            .init(path: "/app/\(version)", key: "/app/\(version)", version: version, modified: nil)
        }
        let found = ToolingCore.FoundPrograms(
            desktop: [desktop("1"), desktop("3"), desktop("2")],
            others: [.init(path: "/brew/claude", key: "/brew/claude"), .init(path: "/bin/claude", key: "/app/3")])
        var asked: [String] = []
        func used(without refused: Set<String>, chosen: String? = nil) -> String? {
            asked = []
            return AgentInstallationLookup.choice(for: .claude, chosen: chosen, found: found) {
                asked.append($0)
                return !refused.contains($0)
            }?.used
        }
        XCTAssertEqual(used(without: []), "/app/3")
        XCTAssertEqual(asked, ["/app/3"])
        XCTAssertEqual(used(without: ["/app/3"]), "/app/2")
        XCTAssertEqual(used(without: ["/brew/claude"], chosen: "/brew/claude"), "/app/3")
        XCTAssertNil(used(without: ["/app/1", "/app/2", "/app/3", "/brew/claude"]))
        XCTAssertEqual(asked, ["/app/3", "/app/2", "/app/1", "/brew/claude"])

        let choice = AgentInstallationLookup.choice(for: .claude, chosen: nil, found: found) { $0 != "/app/3" }
        XCTAssertEqual(choice?.options.map(\.stored), ["desktop", "/brew/claude"], "nor is a link to it offered")
    }

    // MARK: - The signature

    /// Nothing inside an application is taken on trust; outside one, a script from npm is.
    func testAnUnsignedProgramIsRefusedOnlyInsideAnApplication() throws {
        let bundled = try program("Codex.app/Contents/Resources/codex")
        let link = root.appendingPathComponent("codex")
        try FileManager.default.createSymbolicLink(at: link, withDestinationURL: URL(fileURLWithPath: bundled))
        XCTAssertFalse(ProgramSignature.isSound(bundled))
        XCTAssertFalse(ProgramSignature.isSound(link.path))
        XCTAssertTrue(ProgramSignature.isSound(try program("own/codex")))
    }

    /// The page does not wait for the check: a program is taken for a good one until it was asked
    /// about, and again once its application changed, as a download does when it is complete.
    func testAnAnswerIsKeptUntilTheApplicationChanges() throws {
        let program = try program("claude.app/Contents/MacOS/claude")
        XCTAssertTrue(ProgramSignature.mayBeSound(program))
        XCTAssertFalse(ProgramSignature.isSound(program))
        XCTAssertFalse(ProgramSignature.mayBeSound(program))
        try Data().write(to: root.appendingPathComponent("claude.app/Contents/CodeResources"))
        XCTAssertTrue(ProgramSignature.mayBeSound(program))
    }

    /// A download that fills a file in place changes no date of the application.
    func testARefusedProgramIsCheckedAgainAndAGoodOneIsNot() throws {
        let program = try program("claude.app/Contents/MacOS/claude")
        var checks = 0
        var seconds: TimeInterval = 0
        func isSound(_ answer: Bool) -> Bool {
            ProgramSignature.isSound(program, now: { Date(timeIntervalSince1970: seconds) }) { _ in
                checks += 1
                seconds += 90
                return answer
            }
        }
        func mayBeSound() -> Bool {
            ProgramSignature.mayBeSound(program, now: Date(timeIntervalSince1970: seconds))
        }
        XCTAssertFalse(isSound(false))
        seconds += 59
        XCTAssertFalse(isSound(true), "a broken program is not read again on every sweep, however slowly it reads")
        XCTAssertFalse(mayBeSound())
        seconds += 1
        XCTAssertTrue(mayBeSound(), "the page offers it again, or nobody would ask")
        XCTAssertTrue(isSound(true))
        seconds += 9999
        XCTAssertTrue(isSound(false))
        XCTAssertTrue(mayBeSound())
        XCTAssertEqual(checks, 2)
    }

    /// Codex's entry is an unsigned script; the application beside it is what gets started.
    func testCodexsEntryIsJudgedByTheApplicationItStarts() throws {
        let entry = try program("ChatGPT.app/Contents/Resources/codex-cli/bin/codex")
        XCTAssertFalse(ProgramSignature.isSound(entry), "nothing beside it")
        _ = try program("ChatGPT.app/Contents/Resources/codex-cli/CodexCLI.app/Contents/MacOS/codex")
        XCTAssertFalse(ProgramSignature.isSound(entry), "an unsigned one")
    }

    /// The desktop programs of this Mac, for a run by hand after an update of either app. Nothing
    /// is started: `AGENT_WATCH_REAL_PROGRAMS=1`.
    func testTheDesktopProgramsOfThisMacCheckOut() throws {
        guard ProcessInfo.processInfo.environment["AGENT_WATCH_REAL_PROGRAMS"] != nil else {
            throw XCTSkip("Set AGENT_WATCH_REAL_PROGRAMS=1 to check the desktop programs of this Mac")
        }
        for source in AgentSource.allCases {
            for look in ["first", "again"] {
                let started = Date()
                let program = AgentInstallationLookup.startable(source, chosen: nil)
                print(source, look, Date().timeIntervalSince(started), program ?? "none")
                XCTAssertTrue(AgentInstallationLookup.programs(for: source).desktop.contains { $0.path == program })
            }
        }
    }

    // MARK: - Helpers

    private func programs(_ source: AgentSource, searchPath: String = "") -> ToolingCore.FoundPrograms {
        AgentInstallationLookup.programs(for: source, home: root, searchPath: searchPath, applications: [])
    }

    private func others(_ source: AgentSource, searchPath: String = "") -> [String] {
        programs(source, searchPath: searchPath).others.map(\.path)
    }

    /// An executable that must not be run.
    private func program(_ relative: String) throws -> String {
        let file = root.appendingPathComponent(relative)
        try FileManager.default.createDirectory(
            at: file.deletingLastPathComponent(), withIntermediateDirectories: true)
        try Data("#!/bin/sh\nexit 99\n".utf8).write(to: file)
        try FileManager.default.setAttributes([.posixPermissions: 0o700], ofItemAtPath: file.path)
        return file.path
    }
}
