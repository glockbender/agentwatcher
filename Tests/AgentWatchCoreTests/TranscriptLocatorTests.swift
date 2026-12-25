import AgentWatchCore
import AgentWatchCoreBridge
import Foundation
import XCTest

/// The file names here are copied from real directories. The whole mechanism rests on the
/// claim that an agent names a transcript after the session's own identifier, so a test that
/// invented the names would be checking nothing but itself.
final class TranscriptLocatorTests: XCTestCase {
    private let claudeSession = "bfe119e1-b5de-45e1-9035-d58c671803d0"
    private let codexSession = "01a06e14-cea8-78d0-ade0-c95e44fd5e83"

    func testFindsAClaudeTranscriptByTheLabelTheAppKnows() throws {
        let root = try makeRoot(named: [
            "-Users-someone-project-a/\(claudeSession).jsonl",
            "-Users-someone-project-b/8e341560-0990-4ff5-89d9-02ad3ae9e315.jsonl",
        ])

        let found = TranscriptLocator.locate(
            sessionLabel: HookCaptureRedactor.label(forRawIdentifier: claudeSession),
            source: .claude,
            root: root
        )

        XCTAssertEqual(found?.lastPathComponent, "\(claudeSession).jsonl")
    }

    /// Codex puts a timestamp in front of the identifier, and that timestamp contains dashes
    /// of its own — which is why the identifier is matched by shape and not by counting them.
    func testFindsACodexRolloutDespiteTheTimestampInTheName() throws {
        let root = try makeRoot(named: [
            "2026/09/04/rollout-2026-09-04T23-20-52-\(codexSession).jsonl",
            "2026/09/04/rollout-2026-09-04T23-25-11-01a06ebb-4159-7fe2-a0c9-af0ca9ae7c73.jsonl",
        ])

        let found = TranscriptLocator.locate(
            sessionLabel: HookCaptureRedactor.label(forRawIdentifier: codexSession),
            source: .codex,
            root: root
        )

        XCTAssertEqual(found?.lastPathComponent, "rollout-2026-09-04T23-20-52-\(codexSession).jsonl")
    }

    /// A subagent writes its own file beside the session's. It is not a session transcript and
    /// its name is not a session identifier, so nothing should ever match it.
    func testASubagentTranscriptIsNotASession() throws {
        let root = try makeRoot(named: ["-Users-someone-project-a/agent-a5f2ef847a12e5cd.jsonl"])

        XCTAssertNil(
            TranscriptLocator.locate(
                sessionLabel: HookCaptureRedactor.label(forRawIdentifier: "agent-a5f2ef847a12e5cd"),
                source: .claude,
                root: root
            )
        )
    }

    /// The price of looking instead of being told. A renamed transcript or a moved root finds
    /// nothing — which the caller reports as a fault, rather than showing stale work as live.
    func testNothingMatchingIsNotSilentlyTheWrongFile() throws {
        let root = try makeRoot(named: ["-Users-someone-project-a/\(claudeSession).jsonl"])

        XCTAssertNil(
            TranscriptLocator.locate(
                sessionLabel: HookCaptureRedactor.label(forRawIdentifier: "00000000-0000-0000-0000-000000000000"),
                source: .claude,
                root: root
            )
        )
    }

    func testTheDefaultRootsAreTheOnesTheAgentsUse() {
        let home = URL(fileURLWithPath: "/Users/someone", isDirectory: true)

        XCTAssertEqual(
            TranscriptLocator.defaultRoot(for: .claude, home: home).path,
            "/Users/someone/.claude/projects"
        )
        XCTAssertEqual(
            TranscriptLocator.defaultRoot(for: .codex, home: home).path,
            "/Users/someone/.codex/sessions"
        )
    }

    /// A Codex started with `CODEX_HOME` writes into its own folder's `sessions`, and the
    /// default folder has nothing for it. The search goes on to the next root.
    func testATranscriptInAListedFolderIsFoundAfterTheDefaultOne() throws {
        let defaultRoot = try makeRoot(named: [
            "2026/10/09/rollout-2026-10-09T01-00-00-8e341560-0990-4ff5-89d9-02ad3ae9e315.jsonl"
        ])
        let listedRoot = try makeRoot(named: ["2026/10/09/rollout-2026-10-09T01-10-29-\(codexSession).jsonl"])

        let found = TranscriptLocator.locate(
            sessionLabel: HookCaptureRedactor.label(forRawIdentifier: codexSession),
            source: .codex,
            roots: [defaultRoot, listedRoot]
        )

        XCTAssertEqual(found?.lastPathComponent, "rollout-2026-10-09T01-10-29-\(codexSession).jsonl")
        XCTAssertEqual(
            found.flatMap { TranscriptLocator.root(containing: $0, source: .codex, among: [defaultRoot, listedRoot]) },
            listedRoot,
            "the thread index is read beside the root the transcript came from")
    }

    func testANestedProfileIsVisibleOnlyWhenItsOwnRootIsAllowed() throws {
        let home = try makeRoot(named: [
            ".codex/sessions/child/sessions/2026/10/09/rollout-\(codexSession).jsonl",
            ".codex/sessions/child/archived_sessions/rollout-\(codexSession).jsonl",
        ])
        let outer = TranscriptLocator.defaultRoot(for: .codex, home: home)
        let inner = outer.appendingPathComponent("child/sessions", isDirectory: true)
        let label = HookCaptureRedactor.label(forRawIdentifier: codexSession)

        XCTAssertNil(TranscriptLocator.locate(sessionLabel: label, source: .codex, root: outer))
        XCTAssertTrue(TranscriptLocator.uniqueMatches(sessionLabels: [label], source: .codex, roots: [outer]).isEmpty)
        let found = try XCTUnwrap(TranscriptLocator.locate(sessionLabel: label, source: .codex, roots: [outer, inner]))
        XCTAssertEqual(TranscriptLocator.root(containing: found, source: .codex, among: [outer, inner]), inner)
        XCTAssertNotNil(
            TranscriptLocator.uniqueMatches(sessionLabels: [label], source: .codex, roots: [outer, inner])[label])

        let archive = TranscriptLocator.codexArchivedSessions(inRoot: inner)
        let archived = try XCTUnwrap(TranscriptLocator.locate(sessionLabel: label, source: .codex, root: archive))
        XCTAssertEqual(TranscriptLocator.root(containing: archived, source: .codex, among: [outer, archive]), archive)
        XCTAssertNil(TranscriptLocator.root(containing: archived, source: .codex, among: [outer]))
    }

    /// The walk is this side's: what is hidden, inside a package or of another kind is passed by,
    /// an agent's folder may be reached through a link, and the longest root that holds a file owns
    /// it. A root that is a link itself is not walked: `FileManager` lists nothing for one.
    func testTheWalkPassesByHiddenFilesAndPackagesAndCrossesLinks() throws {
        let other = "8e341560-0990-4ff5-89d9-02ad3ae9e315"
        let home = try makeRoot(named: [
            ".claude/projects/-Users-x-p/\(claudeSession).jsonl", ".claude/projects/-Users-x-p/\(other).json",
            "loose/deeper/again/\(other).jsonl", "loose/.hidden/\(codexSession).jsonl",
            "loose/Bundle.app/Contents/\(codexSession).jsonl",
        ])
        let projects = TranscriptLocator.defaultRoot(for: .claude, home: home)
        let folder = home.appendingPathComponent("linked-claude")
        try FileManager.default.createSymbolicLink(
            at: folder, withDestinationURL: projects.deletingLastPathComponent())
        let linked = TranscriptLocator.root(for: .claude, inFolder: folder)
        let loose = home.appendingPathComponent("loose")
        let deeper = home.appendingPathComponent("loose/deeper")
        func find(_ session: String, _ roots: [URL]) -> URL? {
            TranscriptLocator.locate(
                sessionLabel: HookCaptureRedactor.label(forRawIdentifier: session), source: .claude, roots: roots)
        }

        XCTAssertNil(find(codexSession, [loose]), "hidden, or inside a package")
        XCTAssertNil(find(other, [projects]), "not a transcript's kind of file")
        XCTAssertNil(find(claudeSession, [home.appendingPathComponent("nowhere")]))
        XCTAssertEqual(find(claudeSession, [linked])?.lastPathComponent, "\(claudeSession).jsonl")
        let found = try XCTUnwrap(find(other, [loose]))
        XCTAssertEqual(TranscriptLocator.root(containing: found, source: .claude, among: [loose, deeper]), deeper)
        XCTAssertNil(TranscriptLocator.root(containing: found, source: .claude, among: []))
    }

    /// Two files of one session name no single profile, so neither is an answer.
    func testASessionFoundTwiceIsFoundNowhere() throws {
        let home = try makeRoot(named: [
            "a/projects/-p/\(claudeSession).jsonl", "b/projects/-p/\(claudeSession).jsonl",
        ])
        let roots = ["a/projects", "b/projects"].map(home.appendingPathComponent)
        let label = HookCaptureRedactor.label(forRawIdentifier: claudeSession)

        XCTAssertTrue(TranscriptLocator.uniqueMatches(sessionLabels: [label], source: .claude, roots: roots).isEmpty)
        XCTAssertEqual(
            TranscriptLocator.uniqueMatches(sessionLabels: [label], source: .claude, roots: [roots[1]])[label]?
                .path.contains("/b/projects/"), true)
    }

    func testEachFolderKeepsItsTranscriptsWhereItsAgentWritesThem() {
        let folders = AgentFolders(
            home: URL(fileURLWithPath: "/Users/someone"), extra: [.codex: ["/Users/someone/.codex-work"]])

        XCTAssertEqual(
            TranscriptLocator.roots(for: .codex, in: folders).map(\.path),
            ["/Users/someone/.codex/sessions", "/Users/someone/.codex-work/sessions"])
        XCTAssertEqual(
            TranscriptLocator.roots(for: .claude, in: folders).map(\.path), ["/Users/someone/.claude/projects"])
    }

    private func makeRoot(named relativePaths: [String]) throws -> URL {
        let scratch = ProcessInfo.processInfo.environment["AGENT_WATCH_TEST_SCRATCH"]
        let parent = scratch.map { URL(fileURLWithPath: $0) } ?? FileManager.default.temporaryDirectory
        let root =
            parent
            .appendingPathComponent("AgentWatchLocatorTests.\(UUID().uuidString)", isDirectory: true)
        addTeardownBlock { try? FileManager.default.removeItem(at: root) }
        for relativePath in relativePaths {
            let url = root.appendingPathComponent(relativePath)
            try FileManager.default.createDirectory(
                at: url.deletingLastPathComponent(),
                withIntermediateDirectories: true
            )
            try Data().write(to: url)
        }
        return root
    }
}
