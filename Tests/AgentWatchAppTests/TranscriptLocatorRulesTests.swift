import AgentWatchCore
import AgentWatchCoreBridge
import XCTest

@testable import AgentWatchApp

/// The app's searches ask the core (`TranscriptLocatorRules`), `AgentWatchLookup` keeps
/// `TranscriptLocator`: on real folders the two must find the same file and place it under the
/// same root. The temporary folder lies under `/var`, a link to `/private/var`, so every case
/// also crosses a resolved link.
final class TranscriptLocatorRulesTests: XCTestCase {
    private let claudeSession = "bfe119e1-b5de-45e1-9035-d58c671803d0"
    private let codexSession = "01a06e14-cea8-78d0-ade0-c95e44fd5e83"
    private let otherSession = "8e341560-0990-4ff5-89d9-02ad3ae9e315"

    func testTheCoreFindsAndPlacesEveryTranscriptAsSwiftDoes() throws {
        let home = try makeTree([
            ".claude/projects/-Users-x-p/\(claudeSession).jsonl",
            ".claude/projects/-Users-x-p/agent-1234abcd.jsonl",
            ".claude/projects/-Users-x-p/\(otherSession).json",
            ".claude/projects/-Users-x-q/\(otherSession).jsonl",
            ".claude-work/projects/-Users-x-p/\(otherSession).jsonl",
            ".codex/sessions/2026/10/09/rollout-2026-10-09T01-10-29-\(codexSession).jsonl",
            ".codex/sessions/child/sessions/2026/10/09/rollout-2026-10-09T01-00-00-\(otherSession).jsonl",
            ".codex/sessions/child/archived_sessions/rollout-2026-10-09T01-00-00-\(otherSession).jsonl",
            ".codex/archived_sessions/rollout-2026-10-09T02-00-00-\(claudeSession).jsonl",
            "flat/sessions/rollout-\(codexSession).jsonl",
            "loose/\(claudeSession).jsonl",
            "loose/deeper/\(otherSession).jsonl",
            "loose/deeper/again/\(otherSession).jsonl",
            "loose/.hidden/\(codexSession).jsonl",
            "loose/Bundle.app/Contents/\(codexSession).jsonl",
        ])
        // A root reached through a link of its own.
        let linked = home.appendingPathComponent("linked-projects")
        try FileManager.default.createSymbolicLink(
            at: linked, withDestinationURL: home.appendingPathComponent(".claude/projects"))

        let claudeRoots = [
            home.appendingPathComponent(".claude/projects"), home.appendingPathComponent(".claude-work/projects"),
            linked, home.appendingPathComponent("loose"), home.appendingPathComponent("loose/deeper"),
            home.appendingPathComponent("nowhere"),
        ]
        let codexOuter = home.appendingPathComponent(".codex/sessions")
        let codexRoots = [
            codexOuter, codexOuter.appendingPathComponent("child/sessions"),
            codexOuter.appendingPathComponent("child/archived_sessions"),
            TranscriptLocator.codexArchivedSessions(inRoot: codexOuter), home.appendingPathComponent("flat/sessions"),
            home.appendingPathComponent("loose"), home.appendingPathComponent("nowhere/sessions"),
        ]

        var compared = 0
        for (source, roots) in [(AgentSource.claude, claudeRoots), (.codex, codexRoots)] {
            for file in try allFiles(under: home) {
                for among in [roots, Array(roots.prefix(1)), Array(roots.reversed()), []] {
                    XCTAssertEqual(
                        TranscriptLocatorRules.root(containing: file, source: source, among: among),
                        TranscriptLocator.root(containing: file, source: source, among: among),
                        "\(source) \(file.path) among \(among.map(\.lastPathComponent))")
                    compared += 1
                }
            }
            for session in [claudeSession, codexSession, otherSession, "not-a-session"] {
                let label = HookCaptureRedactor.label(forRawIdentifier: session)
                for searched in [roots, Array(roots.reversed()), Array(roots.suffix(1))] {
                    XCTAssertEqual(
                        TranscriptLocatorRules.locate(sessionLabel: label, source: source, roots: searched),
                        TranscriptLocator.locate(sessionLabel: label, source: source, roots: searched),
                        "\(source) \(session) in \(searched.map(\.lastPathComponent))")
                    compared += 1
                }
            }
        }
        XCTAssertGreaterThan(compared, 100)

        // The core itself answers — not the fallback on Swift, which a release build would take
        // silently — and it answers what it should, for both agents.
        let names = [
            "agent-1234abcd.jsonl", "\(claudeSession).jsonl", "rollout-2026-10-09T01-10-29-\(codexSession).jsonl",
        ]
        XCTAssertEqual(
            TranscriptLocatorCore.matching(
                HookCaptureRedactor.label(forRawIdentifier: claudeSession), among: names, source: .claude), [1])
        XCTAssertEqual(
            TranscriptLocatorCore.matching(
                HookCaptureRedactor.label(forRawIdentifier: codexSession), among: names, source: .codex), [2])
        let deeper = home.appendingPathComponent("loose/deeper/again/\(otherSession).jsonl")
        let rootOfDeeper = TranscriptLocatorCore.root(
            containing: deeper.resolvingSymlinksInPath().pathComponents, source: .claude,
            among: [home, home.appendingPathComponent("loose/deeper")].map {
                (AgentFolders.canonicalPath(of: $0) as NSString).pathComponents
            })
        XCTAssertEqual(rootOfDeeper, .some(1), "the longest root that holds the file")

        // The comparison is not empty: the app finds what it should.
        let found = TranscriptLocatorRules.locate(
            sessionLabel: HookCaptureRedactor.label(forRawIdentifier: claudeSession), source: .claude,
            roots: claudeRoots)
        XCTAssertEqual(found?.lastPathComponent, "\(claudeSession).jsonl")
        XCTAssertEqual(
            found.flatMap { TranscriptLocatorRules.root(containing: $0, source: .claude, among: claudeRoots) },
            claudeRoots[0])
    }

    private func allFiles(under root: URL) throws -> [URL] {
        let enumerator = try XCTUnwrap(FileManager.default.enumerator(at: root, includingPropertiesForKeys: nil))
        return enumerator.compactMap { $0 as? URL }.filter { $0.pathExtension.hasPrefix("json") }
    }

    private func makeTree(_ relativePaths: [String]) throws -> URL {
        let root = FileManager.default.temporaryDirectory
            .appendingPathComponent("AgentWatchLocatorRules.\(UUID().uuidString)", isDirectory: true)
        addTeardownBlock { try? FileManager.default.removeItem(at: root) }
        for relativePath in relativePaths {
            let url = root.appendingPathComponent(relativePath)
            try FileManager.default.createDirectory(
                at: url.deletingLastPathComponent(), withIntermediateDirectories: true)
            try Data().write(to: url)
        }
        return root
    }
}
