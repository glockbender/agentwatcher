import AgentWatchCoreBridge
import XCTest

@testable import AgentWatchGit

/// The rules file on disk and the key a repository's rules are written under. What the file means
/// is the core's, and its cases are in `native/core/tests/git_rules.rs`.
final class GitRulesFileTests: XCTestCase {
    private func scratch() throws -> URL {
        let parent =
            ProcessInfo.processInfo.environment["AGENT_WATCH_TEST_SCRATCH"].map { URL(fileURLWithPath: $0) }
            ?? FileManager.default.temporaryDirectory
        let url = parent.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: url, withIntermediateDirectories: false)
        addTeardownBlock { try? FileManager.default.removeItem(at: url) }
        return url
    }

    func testAMissingFileReadsAsTheOriginalRulesAndAChangeMakesItsFolder() throws {
        let url = try scratch().appendingPathComponent("new/\(GitRulesCore.fileName)")
        let original = try GitRulesFile.read(url)
        XCTAssertEqual(original, GitRulesCore.original)

        let changed = try GitRulesCore.changed(
            original, .save(.delete, .all, index: nil, patterns: "release/*", .forbid))
        try GitRulesFile.write(changed, to: url)
        let page = try GitRulesCore.page(in: GitRulesFile.read(url), .delete, .all)
        XCTAssertEqual(page.rules.map(\.patterns), ["release/*"])
        XCTAssertEqual(page.rules.map(\.level), [.forbid])
    }

    func testAFileTooLargeOrNotRulesIsAProblemAndNotAPage() throws {
        let url = try scratch().appendingPathComponent(GitRulesCore.fileName)
        for bytes in [Data("{".utf8), Data(), Data([0xFF]), Data(repeating: 0x20, count: GitRulesCore.maxBytes + 9)] {
            try bytes.write(to: url)
            let read = try GitRulesFile.read(url)
            XCTAssertLessThanOrEqual(read.count, GitRulesCore.maxBytes + 1)
            XCTAssertThrowsError(try GitRulesCore.page(in: read, .delete, .all)) {
                XCTAssertFalse($0.localizedDescription.isEmpty)
            }
            XCTAssertThrowsError(try GitRulesCore.changed(read, .enabled(false)))
        }
    }

    /// The executor resolves the folder with `realpath` and compares the key letter for letter.
    /// Foundation drops a leading `/private`, and a rule for a repository under `/tmp` then never
    /// applied.
    func testARepositoryUnderPrivateIsNamedAsTheExecutorNamesIt() throws {
        let made = try XCTUnwrap(mkdtemp(strdup("/tmp/aw-key.XXXXXX")).map { String(cString: $0) })
        let folder = URL(fileURLWithPath: made)
        addTeardownBlock { try? FileManager.default.removeItem(at: folder) }
        XCTAssertEqual(try GitCommand.run(["init", "--quiet", "--template="], in: folder).status, 0)
        let child = folder.appendingPathComponent("src")
        try FileManager.default.createDirectory(at: child, withIntermediateDirectories: false)

        for chosen in [folder, child] {
            XCTAssertEqual(try GitProtectionRepository(folder: chosen).key, "/private\(made)/.git")
        }
        XCTAssertThrowsError(try GitProtectionRepository(folder: scratch()))
    }
}
