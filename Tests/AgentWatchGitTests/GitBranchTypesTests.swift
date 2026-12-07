import Foundation
import XCTest

@testable import AgentWatchGit

final class GitBranchTypesTests: XCTestCase {
    /// The fixtures the Rust tests read too, so the two sides cannot drift apart.
    private func fixture(_ name: String) throws -> Data {
        let url = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
            .appendingPathComponent("native/git-protection/tests/fixtures/\(name)")
        return try Data(contentsOf: url)
    }

    private func scratch() throws -> URL {
        let parent =
            ProcessInfo.processInfo.environment["AGENT_WATCH_TEST_SCRATCH"].map { URL(fileURLWithPath: $0) }
            ?? FileManager.default.temporaryDirectory
        let url = parent.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: url, withIntermediateDirectories: false)
        addTeardownBlock { try? FileManager.default.trashItem(at: url, resultingItemURL: nil) }
        return url
    }

    private struct PatternCase: Decodable {
        let pattern: String
        let name: String
        let matches: Bool
    }

    func testPatternsFollowTheFixtureTheRustSideReads() throws {
        let cases = try JSONDecoder().decode([PatternCase].self, from: fixture("branch-patterns.json"))
        XCTAssertFalse(cases.isEmpty)
        for item in cases {
            XCTAssertEqual(
                GitBranchTypes.matches(pattern: item.pattern, name: item.name), item.matches,
                "\(item.pattern) vs \(item.name)")
        }
    }

    func testTheFirstMatchingRuleWins() {
        var rules = GitProtectionRules()
        rules.global[.delete] = [
            GitBranchType(name: "Drafts", patterns: ["agent/*"], level: .none),
            GitBranchType(name: "Locked", patterns: ["*"], level: .forbid),
        ]
        XCTAssertEqual(rules.level(for: .delete, branch: "agent/x", repository: nil).source, "Drafts")
        XCTAssertEqual(rules.level(for: .delete, branch: "feature/y", repository: nil).source, "Locked")
    }

    /// The hook reads a branch both as written and with letter case ignored and keeps the
    /// stronger answer (`BranchRules::selected`); the preview has to say what the hook will do.
    func testLetterCaseCanStrengthenTheLevelButNeverWeakenIt() {
        var rules = GitProtectionRules()
        rules.setDefaultLevel(.none, for: .unmatched, operation: .forcePush)
        rules.global[.forcePush] = [GitBranchType(name: "Releases", patterns: ["release/*"], level: .forbid)]
        let repository = "/work/agent-watch/.git"
        var local = GitProtectionRules.Rules()
        local[.forcePush] = [GitBranchType(name: "Locked", patterns: ["locked"], level: .name)]
        rules.repositories[repository] = local

        XCTAssertEqual(rules.level(for: .forcePush, branch: "Release/1", repository: nil).level, .forbid)
        XCTAssertEqual(rules.level(for: .forcePush, branch: "Release/1", repository: nil).source, "Releases")
        XCTAssertEqual(rules.level(for: .forcePush, branch: "LOCKED", repository: repository).level, .name)
        XCTAssertEqual(rules.level(for: .forcePush, branch: "LOCKED", repository: repository).source, "Locked")

        // Case-ignored, "Keep" would meet the weaker "keep" first; the exact answer stays.
        rules.global[.delete] = [
            GitBranchType(name: "Open", patterns: ["keep"], level: .none),
            GitBranchType(name: "Kept", patterns: ["Keep"], level: .forbid),
        ]
        XCTAssertEqual(rules.level(for: .delete, branch: "Keep", repository: nil).level, .forbid)
        XCTAssertEqual(rules.level(for: .delete, branch: "Keep", repository: nil).source, "Kept")
    }

    func testLevelsAreOrderedWeakestFirst() {
        XCTAssertEqual(GitCheckLevel.allCases.sorted(), [.none, .click, .name, .forbid])
        XCTAssertEqual(max(GitCheckLevel.none, .name), .name)
    }

    func testBrokenAndUnknownVersionFilesAreRejected() throws {
        let file = try scratch().appendingPathComponent(GitProtectionRules.fileName)
        try Data("{".utf8).write(to: file)
        XCTAssertThrowsError(try GitProtectionRules.load(from: file))
        try Data(#"{"version":3,"types":[]}"#.utf8).write(to: file)
        XCTAssertThrowsError(try GitProtectionRules.load(from: file))
    }

    func testV1RulesCarryOverToBothOperationsAndCanBeEditedIndependently() throws {
        let url = try scratch().appendingPathComponent(GitProtectionRules.fileName)
        try fixture("branch-types.json").write(to: url)
        var config = try GitProtectionRules.load(from: url)
        XCTAssertTrue(config.enabled)
        XCTAssertEqual(config.global.forcePush, config.global.delete)
        XCTAssertEqual(config.level(for: .forcePush, branch: "tmp/x", repository: nil).level, .none)
        config.enabled = false
        config.global.delete[2].level = .forbid
        try config.save(to: url)
        let reopened = try GitProtectionRules.load(from: url)
        XCTAssertEqual(reopened, config)
        XCTAssertEqual(reopened.level(for: .forcePush, branch: "tmp/x", repository: nil).level, .none)
        XCTAssertEqual(reopened.level(for: .delete, branch: "tmp/x", repository: nil).level, .forbid)
    }

    func testOperationAndRepositoryChecksAgreeWithTheNativeFixture() throws {
        let url = try scratch().appendingPathComponent(GitProtectionRules.fileName)
        XCTAssertEqual(try GitProtectionRules.load(from: url), GitProtectionRules())
        try fixture("branch-rules-v2.json").write(to: url)
        let config = try GitProtectionRules.load(from: url)
        XCTAssertTrue(config.enabled)
        let repo = "/work/agent-watch/.git"
        XCTAssertEqual(config.level(for: .forcePush, branch: "release/1", repository: repo).level, .forbid)
        XCTAssertEqual(config.level(for: .delete, branch: "release/1", repository: repo).level, .name)
        XCTAssertEqual(config.level(for: .forcePush, branch: "agent/kept", repository: repo).level, .name)
        XCTAssertEqual(config.level(for: .delete, branch: "agent/kept", repository: repo).level, .forbid)
        XCTAssertEqual(config.level(for: .delete, branch: "agent/kept", repository: nil).level, .none)
        XCTAssertEqual(config.level(for: .push, branch: "release/1", repository: repo).level, .none)
        try config.save(to: url)
        let written = try JSONSerialization.jsonObject(with: Data(contentsOf: url)) as? NSDictionary
        let expected = try JSONSerialization.jsonObject(with: fixture("branch-rules-v2.json")) as? NSDictionary
        XCTAssertEqual(written, expected)
    }

    func testEditedDefaultsRoundTripAndOnlyChangeTheirOwnOperations() throws {
        let url = try scratch().appendingPathComponent(GitProtectionRules.fileName)
        var config = GitProtectionRules()
        config.setDefaultLevel(.click, for: .unmatched, operation: .push)
        config.setDefaultLevel(.forbid, for: .unmatched, operation: .forcePush)
        config.setDefaultLevel(.name, for: .unmatched, operation: .delete)
        config.setDefaultLevel(.none, for: .protected, operation: .push)
        config.setDefaultLevel(.click, for: .protected, operation: .forcePush)
        config.setDefaultLevel(.forbid, for: .protected, operation: .delete)
        config.global[.push] = [GitBranchType(name: "Sandbox", patterns: ["sandbox/*"], level: .none)]
        try config.save(to: url)

        let expected = try JSONSerialization.jsonObject(with: fixture("branch-rules-defaults.json")) as? NSDictionary
        let written = try JSONSerialization.jsonObject(with: Data(contentsOf: url)) as? NSDictionary
        XCTAssertEqual(written, expected)

        config = try GitProtectionRules.load(from: url)
        XCTAssertEqual(config.level(for: .push, branch: "main", repository: nil, protected: true).level, .none)
        XCTAssertEqual(config.level(for: .forcePush, branch: "main", repository: nil, protected: true).level, .click)
        XCTAssertEqual(config.level(for: .delete, branch: "main", repository: nil, protected: true).level, .forbid)
        XCTAssertEqual(config.level(for: .forcePush, branch: "feature/x", repository: nil).level, .forbid)
        XCTAssertEqual(config.level(for: .push, branch: "sandbox/x", repository: nil).level, .none)

        config.setDefaultLevel(.name, for: .protected, operation: .push)
        try config.save(to: url)
        config = try GitProtectionRules.load(from: url)
        XCTAssertEqual(config.level(for: .push, branch: "main", repository: nil, protected: true).level, .name)
        XCTAssertEqual(config.level(for: .push, branch: "feature/x", repository: nil).level, .click)
        XCTAssertEqual(config.level(for: .delete, branch: "main", repository: nil, protected: true).level, .forbid)
    }
}
