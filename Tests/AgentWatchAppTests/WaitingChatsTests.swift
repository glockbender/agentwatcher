import AgentWatchCoreBridge
import AgentWatchTestSupport
import AppKit
import XCTest

@testable import AgentWatchApp
@testable import AgentWatchCore
@testable import AgentWatchLookup

@MainActor
final class WaitingChatsTests: XCTestCase {
    func testEqualCountsStillReplaceAnsweredChatsAndFocusOnlyTheSelectedConversation() {
        let start = Date(timeIntervalSince1970: 100)
        let first = testSession(index: 1, source: .codex, phase: .waitingForUser, lastObservedAt: start)
        let second = testSession(
            index: 2, source: .claude, phase: .waitingForUser, lastObservedAt: start.addingTimeInterval(1))
        let headless = testSession(index: 3, phase: .waitingForUser, clientKind: .headless, lastObservedAt: start)
        let third = testSession(
            index: 4, source: .codex, phase: .waitingForUser, lastObservedAt: start.addingTimeInterval(2))
        var focused: [String] = []
        let model = WaitingChatsModel(
            focus: { id in
                focused.append(id)
                return .raised
            }, resetBeacon: { _ in })

        model.update([first, headless, second])
        XCTAssertEqual(model.rows.map(\.id), [second.id, first.id])
        model.open(first.id)
        model.update([third, second])
        XCTAssertEqual(model.rows.map(\.id), [third.id, second.id])
        model.open(first.id)
        model.open(second.id)
        XCTAssertEqual(focused, [first.id, second.id])
        model.update([])
        XCTAssertTrue(model.rows.isEmpty)
    }

    func testSearchCanFindTerminalChatsAndKnownProjectFoldersWithoutCappingTheWaitingList() {
        let now = Date(timeIntervalSince1970: 100)
        var terminalChats = (1...25).map {
            testSession(index: $0, phase: .waitingForUser, clientKind: .cli, lastObservedAt: now)
        }
        terminalChats[24].gitBranch = "Beacon-Fix"
        let desktop = testSession(source: .codex, phase: .waitingForUser, clientKind: .desktop, lastObservedAt: now)
        let root = URL(fileURLWithPath: "/workspace/shared-project")
        let project = GitWorkingCopy(commonDirectory: root.appendingPathComponent(".git"), root: root)
        let entries = [ProjectBrowserEntry(session: desktop, copy: project)]
        let model = WaitingChatsModel(focus: { _ in .raised }, resetBeacon: { _ in })
        model.update(terminalChats + [desktop])

        XCTAssertEqual(model.visibleRows(search: "", projectEntries: entries).count, 26)
        XCTAssertEqual(
            model.visibleRows(search: "  beacon-fix ", projectEntries: entries).map(\.id), [terminalChats[24].id])
        XCTAssertEqual(model.visibleRows(search: "shared-project", projectEntries: entries).map(\.id), [desktop.id])
    }

    func testCodexCanKeepWorkingWhileItsQuestionIsInTheList() {
        var session = testSession(source: .codex, phase: .executing, lastObservedAt: .now)
        session.pendingCodexQuestions = ["question-1": .now]
        let model = WaitingChatsModel(focus: { _ in .raised }, resetBeacon: { _ in })
        model.update([session])
        XCTAssertEqual(model.rows.map(\.id), [session.id])
        session.pendingCodexQuestions = nil
        model.update([session])
        XCTAssertTrue(model.rows.isEmpty)
    }

    func testOnlyTheSelectedCodexChatWithAnAsyncQuestionCanResetItsBeacon() {
        var first = testSession(index: 1, source: .codex, phase: .executing, lastObservedAt: .now)
        first.pendingCodexQuestions = ["q1": .now]
        var second = testSession(index: 2, source: .codex, phase: .executing, lastObservedAt: .now)
        second.pendingCodexQuestions = ["q2": .now]
        let permission = testSession(index: 3, source: .codex, phase: .waitingForUser, lastObservedAt: .now)
        var resetIDs: [String] = []
        let model = WaitingChatsModel(focus: { _ in .nothingRaised }, resetBeacon: { resetIDs.append($0) })
        model.update([first, second, permission])
        XCTAssertEqual(Set(model.rows.filter(\.canResetBeacon).map(\.id)), Set([first.id, second.id]))
        model.resetBeacon(for: permission.id)
        model.resetBeacon(for: second.id)
        XCTAssertEqual(resetIDs, [second.id])
    }

    func testDesktopBeaconSucceedsOnlyWhenTheSelectedChatLinkWasSent() throws {
        var opened: [URL] = []
        var accepted = true
        func follow(_ route: SessionHostRegistry.TabRoute) -> TabFocusAttempt {
            guard case let .desktopClient(url) = route else {
                XCTFail("Expected a chat link")
                return .unaddressable
            }
            opened.append(url)
            return accepted ? .asked : .missing("No handler")
        }
        func open(_ route: SessionHostRegistry.TabRoute) throws -> SessionHostRegistry.FocusOutcome {
            let plan = try XCTUnwrap(
                SupervisorCore.focusPlan(
                    hostKind: .desktop, route: route.kind, requireDesktopLink: true, desktopApplication: true))
            return SessionHostRegistry.carryOut(
                plan, along: route,
                raise: { _ in
                    XCTFail("The link brings the client forward")
                    return true
                }, follow: follow)
        }
        let missing = try open(.noTab(.missing("No matching transcript")))
        XCTAssertFalse(missing.raised)
        XCTAssertEqual(missing.tab, .missing("No matching transcript"))
        XCTAssertTrue(opened.isEmpty)
        for target in ["codex://threads/test-thread", "claude://code/continue?session=local_test"] {
            let url = try XCTUnwrap(URL(string: target))
            accepted = false
            XCTAssertFalse(try open(.desktopClient(url)).raised)
            accepted = true
            XCTAssertTrue(try open(.desktopClient(url)).raised)
            XCTAssertEqual(opened.suffix(2), [url, url])
        }
    }

    func testUnavailableChatCanBeRetriedWhileItStillNeedsAnAnswer() {
        let session = testSession(phase: .waitingForUser, lastObservedAt: .now)
        var result = SessionClick.nothingRaised
        let model = WaitingChatsModel(focus: { _ in result }, resetBeacon: { _ in })
        model.update([session])
        model.open(session.id)
        XCTAssertEqual(model.unavailableID, session.id)
        result = .raised
        model.open(session.id)
        XCTAssertNil(model.unavailableID)
    }
}
