import XCTest

@testable import AgentWatchGit

/// The Git Protection page without its window. The Windows twins are in
/// `native/core/tests/git_rules.rs`; both applications write the same file.
final class GitProtectionEditingTests: XCTestCase {
    private let repo = "/work/repo/.git"

    /// The first rule that matches decides, so a slip of one place changes which branch is
    /// protected and says nothing.
    func testTheEditorAddsFirstMovesAndRemovesAndAnEmptyRepositoryLeaves() {
        var rules = GitProtectionRules()
        for name in ["one", "two", "three"] {
            XCTAssertTrue(rules.edit(.delete, repository: repo, index: nil, change: .save(rule(name))))
        }
        func names() -> [String] { rules.repositories[repo]?.delete.map(\.name) ?? [] }
        XCTAssertEqual(names(), ["three", "two", "one"])

        XCTAssertFalse(rules.edit(.delete, repository: repo, index: 0, change: .moveEarlier))
        XCTAssertTrue(rules.edit(.delete, repository: repo, index: 0, change: .moveLater))
        XCTAssertEqual(names(), ["two", "three", "one"])
        XCTAssertFalse(rules.edit(.delete, repository: repo, index: 2, change: .moveLater))
        XCTAssertTrue(rules.edit(.delete, repository: repo, index: 2, change: .moveEarlier))
        XCTAssertEqual(names(), ["two", "one", "three"])
        XCTAssertTrue(rules.edit(.delete, repository: repo, index: 1, change: .save(rule("four"))))
        XCTAssertEqual(names(), ["two", "four", "three"])
        XCTAssertFalse(rules.edit(.delete, repository: repo, index: 3, change: .remove), "gone in the meantime")

        for _ in 0..<3 { XCTAssertTrue(rules.edit(.delete, repository: repo, index: 0, change: .remove)) }
        XCTAssertEqual(rules, GitProtectionRules(), "nothing is left of a repository without rules")
    }

    func testAnEditStaysWithItsOperationAndItsPlace() {
        var rules = GitProtectionRules()
        rules.edit(.push, repository: nil, index: nil, change: .save(rule("everywhere")))
        rules.edit(.forcePush, repository: repo, index: nil, change: .save(rule("here")))

        XCTAssertEqual(rules.global[.push].map(\.name), ["everywhere"])
        XCTAssertTrue(rules.global.forcePush.isEmpty)
        XCTAssertEqual(rules.repositories[repo]?.forcePush.map(\.name), ["here"])
        XCTAssertEqual(rules.repositories[repo]?.delete, [])
    }

    func testARuleNamedByItsPatternsIsRenamedWithThem() {
        let typed = GitBranchType.patterns(typed: " release/*\n hotfix/* ")
        XCTAssertEqual(typed, ["release/*", "hotfix/*"])
        XCTAssertEqual(GitBranchType.patterns(typed: " \n"), [])

        let new = GitBranchType.saved(nil, patterns: typed, level: .click)
        XCTAssertEqual(new, GitBranchType(name: "release/* hotfix/*", patterns: typed, level: .click))
        XCTAssertEqual(GitBranchType.saved(new, patterns: ["release/*"], level: .name).name, "release/*")

        let named = GitBranchType(name: "Releases", patterns: ["release/*"], level: .name)
        let changed = GitBranchType.saved(named, patterns: ["release/*", "rc/*"], level: .forbid)
        XCTAssertEqual(
            changed, GitBranchType(name: "Releases", patterns: ["release/*", "rc/*"], level: .forbid))
        XCTAssertEqual(changed.id, named.id, "the list keeps its row")
    }

    func testThePreviewSaysWhichRuleDecidesAndWhatTheRemoteCouldChange() {
        var rules = GitProtectionRules()
        rules.global.delete = [GitBranchType(name: "Drafts", patterns: ["agent/*"], level: .none)]
        func preview(_ operation: GitBranchOperation, _ branch: String, _ evidence: GitDeletionPreview) -> [String] {
            let answer = rules.preview(operation, branch: branch, repository: nil, evidence: evidence)
            return [answer.level.title, answer.reason]
        }

        XCTAssertEqual(
            preview(.delete, "agent/x", .dependsOnRemote),
            [
                "Allow",
                "Matches rule “Drafts”. If this is the remote’s default branch: Confirm + type repository name.",
            ])
        XCTAssertEqual(
            preview(.delete, "main", .builtIn),
            ["Confirm + type repository name", "Uses the Protected branches rule."])
        XCTAssertEqual(preview(.push, "feature/x", .projectRule), ["Allow", "Uses the default for Push."])
        XCTAssertEqual(
            preview(.delete, "feature/x", .includedRule),
            ["Confirm + type repository name", "Uses the Protected branches rule."])
    }

    /// A repository's rule can only make a check stricter, and a protected branch is never
    /// checked less than the Protected branches rule asks, whatever weaker rules match it.
    func testAWeakerRuleNeverLowersAProtectedBranch() {
        var rules = GitProtectionRules()
        rules.global.delete = [GitBranchType(name: "Open", patterns: ["main"], level: .none)]
        rules.repositories[repo] = {
            var scoped = GitProtectionRules.Rules()
            scoped.delete = [GitBranchType(name: "Here", patterns: ["main"], level: .click)]
            return scoped
        }()

        let kept = rules.level(for: .delete, branch: "main", repository: repo, protected: true)
        XCTAssertEqual(kept.level, .name)
        XCTAssertNil(kept.source)
        let unprotected = rules.level(for: .delete, branch: "main", repository: repo, protected: false)
        XCTAssertEqual(unprotected.level, .click)
        XCTAssertEqual(unprotected.source, "Here")

        rules.repositories[repo]?.delete[0].level = .forbid
        let stricter = rules.level(for: .delete, branch: "main", repository: repo, protected: true)
        XCTAssertEqual(stricter.level, .forbid)
        XCTAssertEqual(stricter.source, "Here")
    }

    private func rule(_ name: String) -> GitBranchType {
        GitBranchType(name: name, patterns: [name], level: .name)
    }
}
