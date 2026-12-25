import Foundation
import XCTest

@testable import AgentWatchCore

/// A background session has no window, but it has a door: `claude attach <job id>` opens it in any
/// terminal. These are the cases of which Ghostty tab a press takes; what is typed there is the
/// core's (`native/core/tests/background_session.rs`).
final class BackgroundSessionAttachTests: XCTestCase {
    private static let attach = "claude attach 3345bfdf"

    private let viewerTab = GhosttyTerminal(id: "D5B830AC-EA8D-4B8C-BF20-9E3FC3DE76C4", name: attach)
    private let staleTab = GhosttyTerminal(
        id: "EA251683-CAB4-429D-A26C-3F074120F240", name: "Следующие задачи по плану реализации")

    private func decision(
        among terminals: [GhosttyTerminal], line: String = attach, viewerIsRunning: Bool
    ) -> BackgroundSessionAttach.Decision {
        BackgroundSessionAttach.decision(
            among: terminals, attach: Self.attach, line: line, viewerIsRunning: viewerIsRunning)
    }

    /// Pressing twice must not open the session twice. While a viewer runs, Ghostty titles its
    /// tab after the command it runs — measured — so that tab is the one to bring forward.
    func testAPressFindsTheTabAlreadyShowingTheSession() {
        XCTAssertEqual(
            decision(among: [staleTab, viewerTab], viewerIsRunning: true), .focus(terminalID: viewerTab.id))
    }

    /// A title outlives the program that set it: measured, a tab whose shell had sat idle for
    /// a day still carried the session's name. With no viewer process behind it, a matching
    /// title is a memory of one, and the press opens a real viewer instead.
    func testATitleWithNoViewerBehindItIsNotTrusted() {
        XCTAssertEqual(decision(among: [viewerTab], viewerIsRunning: false), .openTab(typing: Self.attach))
    }

    func testWithNoTabToReuseANewOneIsOpened() {
        XCTAssertEqual(decision(among: [staleTab], viewerIsRunning: true), .openTab(typing: Self.attach))
        XCTAssertEqual(decision(among: [], viewerIsRunning: false), .openTab(typing: Self.attach))
    }

    /// Two viewers of the same job are both right, unlike two tabs sharing a session's *name*
    /// — the title here is the command with the job id in it — so one is taken rather than a
    /// third opened: the one Ghostty lists first, which is its own order, the order the tabs
    /// were opened in. Not the smaller identifier, which is a UUID and therefore no order at all.
    func testTwoViewersOfTheSameJobAreBothRightAndTheFirstListedIsTaken() {
        let second = GhosttyTerminal(id: "0A60FB95-14FB-4B57-8848-751B1AD3EC7C", name: Self.attach)
        XCTAssertEqual(
            decision(among: [viewerTab, second], viewerIsRunning: true), .focus(terminalID: viewerTab.id))
    }

    /// The line for a job of an added Claude folder names that folder. The tab is then titled
    /// after the whole line, and a second press finds it, as it finds one a person opened with an
    /// alias of their own.
    func testATabThatNamesTheFolderIsFoundByTheWholeLine() {
        let line = "env CLAUDE_CONFIG_DIR='/Users/someone/Мои агенты/.claude-work' claude attach 3345bfdf"
        func decision(_ titles: [String]) -> BackgroundSessionAttach.Decision {
            self.decision(
                among: titles.enumerated().map { GhosttyTerminal(id: "\($0.offset)", name: $0.element) },
                line: line, viewerIsRunning: true)
        }

        XCTAssertEqual(decision([]), .openTab(typing: line))
        XCTAssertEqual(decision(["shell", line]), .focus(terminalID: "1"))
        XCTAssertEqual(decision([Self.attach]), .focus(terminalID: "0"))
        XCTAssertEqual(decision([Self.attach + "0", "x" + Self.attach]), .openTab(typing: line))
    }

    /// The tab of the session itself wins over one listed earlier whose title only ends alike.
    func testTheTabWithTheExactTitleWinsOverOneThatOnlyEndsAlike() {
        let line = "env CLAUDE_CONFIG_DIR='/Users/someone/.claude-work' claude attach 3345bfdf"
        let misleading = GhosttyTerminal(id: "other", name: "ssh host claude attach 3345bfdf")
        for (title, typed) in [(line, line), (Self.attach, line), (Self.attach, Self.attach)] {
            XCTAssertEqual(
                decision(
                    among: [misleading, GhosttyTerminal(id: "viewer", name: title)], line: typed,
                    viewerIsRunning: true),
                .focus(terminalID: "viewer"), title)
        }
    }

    /// The default folder keeps the short line; only a folder somebody added is named in it.
    func testOnlyAnAddedFolderIsNamed() {
        let work = URL(fileURLWithPath: "/Users/someone/.claude-work", isDirectory: true)
        for home in ["/Users/someone/.claude", "/Users/someone/.claude/"] {
            let claudeHome = URL(fileURLWithPath: home, isDirectory: true)
            func added(_ folder: URL) -> URL? {
                BackgroundSessionAttach.addedFolder(
                    ofRecord: folder.appendingPathComponent("sessions/7.json"), claudeHome: claudeHome)
            }
            XCTAssertNil(added(claudeHome), home)
            XCTAssertEqual(added(work)?.path, work.path, home)
        }
    }
}
