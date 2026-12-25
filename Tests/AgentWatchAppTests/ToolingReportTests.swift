import AgentWatchCore
import XCTest

@testable import AgentWatchApp

@MainActor
final class ToolingReportTests: XCTestCase {
    func testThePageOffersDefaultHooksForEachAgent() {
        let sections = report()

        XCTAssertEqual(
            sections.map(\.title),
            AgentSource.allCases.map { AgentIcon.name(for: $0) },
            "one section per agent, in the order the agents are declared"
        )
        XCTAssertEqual(
            sections.flatMap { $0.rows.flatMap(\.actions) }.map(\.press),
            AgentSource.allCases.flatMap { [.defaultHooks($0), .addFolder($0)] }
        )
    }

    /// What the menu line could not carry, and half the reason this window exists: which
    /// file each integration writes into.
    ///
    /// The row that offers another folder is not an integration and writes into nothing of an
    /// agent's; once a folder is added, that folder's own row names its file.
    func testEveryRowNamesTheFileItWrites() throws {
        let rows = report().flatMap(\.rows).filter { $0.title != "Other folders" }

        XCTAssertFalse(rows.isEmpty)
        for row in rows {
            XCTAssertTrue(
                row.details.contains { $0.contains("hooks.json") },
                "\(row.title) does not say which file it writes: \(row.details)"
            )
        }
    }

    /// The state a person cannot act on from here, and the one the app must not offer to fix:
    /// its only repair is a write, over a file whose contents nobody can state.
    func testAFileNobodyCanReadOffersNoPressAndSaysWhy() throws {
        let rows = report(hookState: .unreadable).flatMap(\.rows)
        let hooks = try XCTUnwrap(rows.first { $0.title == "Hooks" })

        XCTAssertTrue(hooks.actions.isEmpty)
        let nextStep = try XCTUnwrap(hooks.nextStep)
        XCTAssertTrue(nextStep.contains(".claude/hooks.json"), "and says which file to go and look at")
    }

    /// Installed and never heard from is the state a menu line could only report; the window
    /// has room to say what is left to do, and the answer differs by agent.
    func testAnInstallationThatHasDeliveredNothingSaysWhatIsLeftToDo() throws {
        let sections = report(hookState: .unheard)

        let steps = sections.flatMap { $0.rows.compactMap(\.nextStep) }
        XCTAssertTrue(steps.contains { $0.contains("/reload-plugins") }, "Claude Code loads a plugin once")
        XCTAssertTrue(steps.contains { $0.contains("trust") }, "Codex fires nothing until it is told to trust")
    }

    /// Installing over a broken installation repairs it, so the press says so rather than
    /// offering to install what is already there.
    func testThePressSaysWhatItWillDoRatherThanAlwaysSayingInstall() {
        XCTAssertEqual(ToolingRules.hookActionTitle(state: .absent), "Install")
        XCTAssertEqual(ToolingRules.hookActionTitle(state: .installed), "Remove")
        XCTAssertEqual(ToolingRules.hookActionTitle(state: .unheard), "Remove")
        XCTAssertEqual(ToolingRules.hookActionTitle(state: .incomplete(missing: ["Stop"])), "Repair")
        XCTAssertEqual(ToolingRules.hookActionTitle(state: .stale(senderPaths: ["/gone"])), "Point at this build")
        XCTAssertNil(ToolingRules.hookActionTitle(state: .unreadable))
    }

    /// A listed folder gets a row of its own, named by the folder, with the press any hooks
    /// row has and one more: taking the folder off the list. And every agent says where to add
    /// one, because nothing else on the page would tell a person that an agent can have two.
    func testAListedFolderHasItsOwnRowAndEveryAgentOffersToAddOne() throws {
        let work = ToolingFolderReading(
            folder: "/Users/someone/.codex-work", isDefault: false, exists: true, state: .unheard,
            hooksPath: "/Users/someone/.codex-work/hooks.json")
        let sections = report(folders: [work])
        let codex = try XCTUnwrap(sections.first { $0.title == "Codex" })

        XCTAssertEqual(
            codex.rows.map(\.title), ["Hooks", "Hooks in /Users/someone/.codex-work", "Other folders"])
        let row = codex.rows[1]
        XCTAssertEqual(row.details, ["Writes /Users/someone/.codex-work/hooks.json"])
        XCTAssertEqual(
            row.actions.map(\.press),
            [
                .folderHooks(source: .codex, folder: "/Users/someone/.codex-work"),
                .forgetFolder(source: .codex, folder: "/Users/someone/.codex-work"),
            ])
        XCTAssertTrue(
            try XCTUnwrap(row.nextStep).contains("CODEX_HOME=/Users/someone/.codex-work"),
            "Codex approves hooks per folder, so the step says which Codex to start")
        for section in sections {
            XCTAssertEqual(
                section.rows.first { $0.title == "Other folders" }?.actions.map(\.press),
                [.addFolder(section.title == "Codex" ? .codex : .claude)])
        }
    }

    /// A listed folder that is not on disk keeps its row: installing is off and says why,
    /// forgetting stays on, because that is the repair.
    func testAFolderThatIsNotThereCannotBeInstalledIntoButCanBeForgotten() throws {
        let gone = ToolingFolderReading(
            folder: "/Users/someone/.codex-gone", isDefault: false, exists: false, state: .absent,
            hooksPath: "/Users/someone/.codex-gone/hooks.json")
        let codex = try XCTUnwrap(report(folders: [gone]).first { $0.title == "Codex" })
        let row = codex.rows[1]

        XCTAssertEqual(
            row.state, "! The folder is not there. Check the path, or forget the folder.",
            "the reason is on the row, not only on hover")
        XCTAssertEqual(row.actions.map(\.isEnabled), [false, true])
    }

    private func report(
        hookState: ToolingInstallationState = .absent,
        folders: [ToolingFolderReading] = []
    ) -> [ToolingReportSection] {
        ToolingRules.agentSections(
            hookState: { _ in hookState },
            hooksPath: { "/Users/someone/.\($0.rawValue)/hooks.json" },
            folders: { $0 == .codex ? folders : [] }
        )
    }
}
