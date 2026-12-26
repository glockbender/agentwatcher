import AgentWatchCoreBridge
import AgentWatchLookup
import AgentWatchTestSupport
import Foundation
import XCTest
import os

@testable import AgentWatchApp
@testable import AgentWatchCore

final class ProjectBrowserTests: XCTestCase {
    private let now = Date(timeIntervalSince1970: 5_000)

    func testSidebarAcceptsOnlyTheThreeNavigationLinks() {
        for destination in WatchDestination.allCases {
            let url = URL(string: "agentwatch://" + destination.rawValue)
            XCTAssertEqual(url.flatMap { WatchDestination(url: $0, development: false) }, destination)
        }
        let dev = URL(string: "agentwatch-dev://waiting")!
        XCTAssertEqual(WatchDestination(url: dev, development: true), .waiting)
        XCTAssertNil(WatchDestination(url: dev, development: false))
        XCTAssertNil(WatchDestination(url: URL(string: "agentwatch://waiting")!, development: true))
        for invalid in [
            "https://projects", "agentwatch://unknown", "agentwatch://settings?execute=true",
            "agentwatch://waiting/extra", "agentwatch://user@projects",
        ] {
            XCTAssertNil(URL(string: invalid).flatMap { WatchDestination(url: $0, development: false) })
        }
    }

    @MainActor
    func testOpeningRecentSelectsTheRequestedFilterAndClearsThePreviousSearch() {
        let model = ProjectBrowserModel()
        defer { model.stop() }
        model.scope = .profiles
        model.search = "an old search"
        model.filter = .quiet
        model.message = "An old opening error"
        model.showRecent(filter: .waiting)
        XCTAssertEqual(model.scope, .recent)
        XCTAssertEqual(model.filter, .waiting)
        XCTAssertTrue(model.showsWaitingChats)
        XCTAssertTrue(model.search.isEmpty)
        XCTAssertNil(model.message)

        model.scope = .unknown
        XCTAssertFalse(model.showsWaitingChats)

        model.showRecent(filter: .all)
        XCTAssertEqual(model.scope, .recent)
        XCTAssertEqual(model.filter, .all)
        XCTAssertFalse(model.showsWaitingChats)
    }

    /// A new chat appearing while a click is being resolved rereads the list; the click still
    /// opens the chat it was made on. Only closing the window drops it.
    @MainActor
    func testAClickSurvivesARereadForANewChat() async {
        let folders = AgentFolders(
            home: FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString))
        let chat = testSession(index: 1, phase: .waitingForUser, clientKind: .desktop, lastObservedAt: now)
        let newcomer = testSession(index: 2, phase: .executing, clientKind: .desktop, lastObservedAt: now)
        let link = URL(string: "claude://resume?session=chat")!
        let model = ProjectBrowserModel()
        defer { model.stop() }
        model.locate = { _, _ in ProjectSessionLocation(link: link, directory: nil) }
        let opened = expectation(description: "the chat's link reaches macOS")
        var links: [URL] = []
        model.openLink = {
            links.append($0)
            opened.fulfill()
            return true
        }
        model.update([chat], folders: folders, claudeUsage: nil, readsTranscripts: false)

        model.open(ProjectBrowserEntry(session: chat, copy: nil))
        model.update([chat, newcomer], folders: folders, claudeUsage: nil, readsTranscripts: false)

        await fulfillment(of: [opened], timeout: 5)
        XCTAssertEqual(links, [link])
        XCTAssertNil(model.message)
    }

    /// A read the core did not answer is no sign that the chats are gone.
    @MainActor
    func testAReadWithoutAnAnswerKeepsTheChats() async throws {
        let folders = AgentFolders(
            home: FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString))
        let chat = testSession(index: 1, phase: .waitingForUser, clientKind: .desktop, lastObservedAt: now)
        let location = ProjectSessionLocation(link: URL(string: "claude://resume?session=chat")!, directory: nil)
        let answers = OSAllocatedUnfairLock(initialState: true)
        let model = ProjectBrowserModel()
        defer { model.stop() }
        model.locateAll = { _, _, _ in answers.withLock { $0 } ? [chat.id: location] : nil }
        for refresh in [false, true] {
            answers.withLock { $0 = !refresh }
            model.update([chat], folders: folders, claudeUsage: nil, readsTranscripts: false, refresh: refresh)
            XCTAssertTrue(model.reading)
            for _ in 0..<1_200 where model.reading { try await Task.sleep(for: .milliseconds(25)) }
            XCTAssertFalse(model.reading)
            XCTAssertEqual(model.entries.map(\.id), [chat.id])
        }
    }

    /// A click that finds the chat gone drops its row. A reread that looked before the chat went
    /// and answers after the click must not bring the row back.
    @MainActor
    func testARereadBegunBeforeTheClickDoesNotBringAGoneChatBack() async throws {
        let folders = AgentFolders(
            home: FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString))
        let chat = testSession(index: 1, phase: .waitingForUser, clientKind: .desktop, lastObservedAt: now)
        let location = ProjectSessionLocation(link: URL(string: "claude://resume?session=chat")!, directory: nil)
        let reads = OSAllocatedUnfairLock(initialState: 0)
        let lookedTooEarly = expectation(description: "the second read has looked")
        let clickAnswered = DispatchSemaphore(value: 0)
        let model = ProjectBrowserModel()
        defer { model.stop() }
        model.locate = { _, _ in nil }
        model.locateAll = { _, _, _ in
            let read = reads.withLock { count in
                count += 1
                return count
            }
            if read == 2 {
                lookedTooEarly.fulfill()
                _ = clickAnswered.wait(timeout: .now() + 30)
            }
            return read <= 2 ? [chat.id: location] : [:]
        }
        func finishReading() async throws {
            for _ in 0..<1_200 where model.reading { try await Task.sleep(for: .milliseconds(25)) }
            XCTAssertFalse(model.reading)
        }
        model.update([chat], folders: folders, claudeUsage: nil, readsTranscripts: false)
        try await finishReading()
        XCTAssertEqual(model.entries.map(\.id), [chat.id])

        model.update([chat], folders: folders, claudeUsage: nil, readsTranscripts: false, refresh: true)
        await fulfillment(of: [lookedTooEarly], timeout: 30)
        model.open(ProjectBrowserEntry(session: chat, copy: nil))
        for _ in 0..<1_200 where model.message == nil { try await Task.sleep(for: .milliseconds(25)) }
        XCTAssertNotNil(model.message)
        XCTAssertTrue(model.entries.isEmpty)
        clickAnswered.signal()

        try await finishReading()
        XCTAssertTrue(model.entries.isEmpty)
    }

    /// The other order: a list read after the click has found the chat, and the click's late answer
    /// that it is gone must not cost the row.
    @MainActor
    func testALateAnswerToAClickKeepsAChatTheListFoundAfterIt() async throws {
        let folders = AgentFolders(
            home: FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString))
        let chat = testSession(index: 1, phase: .waitingForUser, clientKind: .desktop, lastObservedAt: now)
        let location = ProjectSessionLocation(link: URL(string: "claude://resume?session=chat")!, directory: nil)
        let clickIsLooking = expectation(description: "the click's lookup has begun")
        let listIsRead = DispatchSemaphore(value: 0)
        let model = ProjectBrowserModel()
        defer { model.stop() }
        model.locate = { _, _ in
            clickIsLooking.fulfill()
            _ = listIsRead.wait(timeout: .now() + 30)
            return nil
        }
        model.locateAll = { _, _, _ in [chat.id: location] }
        func finishReading() async throws {
            for _ in 0..<1_200 where model.reading { try await Task.sleep(for: .milliseconds(25)) }
            XCTAssertFalse(model.reading)
        }
        model.update([chat], folders: folders, claudeUsage: nil, readsTranscripts: false)
        try await finishReading()

        model.open(ProjectBrowserEntry(session: chat, copy: nil))
        await fulfillment(of: [clickIsLooking], timeout: 30)
        model.update([chat], folders: folders, claudeUsage: nil, readsTranscripts: false, refresh: true)
        try await finishReading()
        listIsRead.signal()

        for _ in 0..<1_200 where model.message == nil { try await Task.sleep(for: .milliseconds(25)) }
        XCTAssertNotNil(model.message)
        try await finishReading()
        XCTAssertEqual(model.entries.map(\.id), [chat.id])
    }

    /// The chat came back under a new process while the click looked for the old one: the click
    /// opens it there instead of calling it gone.
    @MainActor
    func testAClickFollowsAChatToItsNewProcess() async throws {
        let folders = AgentFolders(
            home: FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString))
        let chat = testSession(
            index: 1, phase: .waitingForUser, clientKind: .desktop, agentProcessID: 100, lastObservedAt: now)
        var moved = chat
        moved.agentProcessID = 200
        let link = URL(string: "claude://resume?session=chat")!
        let location = ProjectSessionLocation(link: link, directory: nil)
        let oldIsLookedFor = expectation(description: "the old process is looked for")
        let chatHasMoved = DispatchSemaphore(value: 0)
        let opened = expectation(description: "the link is handed over")
        let model = ProjectBrowserModel()
        defer { model.stop() }
        model.locate = { snapshot, _ in
            guard snapshot.agentProcessID == 100 else { return location }
            oldIsLookedFor.fulfill()
            _ = chatHasMoved.wait(timeout: .now() + 30)
            return nil
        }
        model.locateAll = { _, _, _ in [chat.id: location] }
        model.openLink = {
            XCTAssertEqual($0, link)
            opened.fulfill()
            return true
        }
        model.update([chat], folders: folders, claudeUsage: nil, readsTranscripts: false)

        model.message = "This chat is no longer available in its desktop app."
        model.open(ProjectBrowserEntry(session: chat, copy: nil))
        await fulfillment(of: [oldIsLookedFor], timeout: 30)
        model.update([moved], folders: folders, claudeUsage: nil, readsTranscripts: false)
        // What an earlier click said is not about this one.
        XCTAssertNil(model.message)
        chatHasMoved.signal()

        await fulfillment(of: [opened], timeout: 30)
        XCTAssertNil(model.message)
    }

    /// The waiting filter and the waiting beacon's list agree: a Codex question counts while the
    /// chat keeps working, and an answered one leaves both.
    @MainActor
    func testTheWaitingFilterMatchesTheBeaconsList() {
        var question = testSession(index: 1, source: .codex, phase: .executing, lastObservedAt: now)
        question.pendingCodexQuestions = ["question-1": now]
        let reply = testSession(index: 2, phase: .waitingForUser, lastObservedAt: now)
        let working = testSession(index: 3, phase: .executing, lastObservedAt: now)
        var answered = question
        answered.pendingCodexQuestions = nil
        let beacon = WaitingChatsModel(focus: { _ in .raised }, resetBeacon: { _ in })
        for sessions in [[question, reply, working], [answered, reply, working]] {
            beacon.update(sessions)
            let filtered = ProjectBrowserCatalog.visible(
                sessions.map { ProjectBrowserEntry(session: $0, copy: nil) }, scope: .recent, filter: .waiting,
                search: "", now: now)
            XCTAssertEqual(Set((filtered ?? []).map(\.id)), Set(beacon.rows.map(\.id)))
        }
        XCTAssertEqual(beacon.rows.map(\.id), [reply.id])
    }

    func testFiltersRunBeforeLimitAndUseTheRecordedPhaseAndAge() throws {
        // Spelled-out types: the CI compiler gave up inferring this closure in time.
        let entries: [ProjectBrowserEntry] = (0...25).map { (index: Int) -> ProjectBrowserEntry in
            let first = index == 0
            let source: AgentSource = first ? .claude : .codex
            let phase: SessionPhase = first ? .waitingForUser : .executing
            let observed: Date = now.addingTimeInterval(Double(index) - 80)
            let session = testSession(
                index: index, source: source, title: "Chat \(index)", phase: phase, lastObservedAt: observed)
            return ProjectBrowserEntry(session: session, copy: nil)
        }
        func list(_ filter: ProjectBrowserFilter, search: String = "") -> [ProjectBrowserEntry] {
            (ProjectBrowserCatalog.visible(entries, scope: .recent, filter: filter, search: search, now: now) ?? [])
                .map(\.entry)
        }
        XCTAssertEqual(list(.all).count, 20)
        XCTAssertEqual(list(.all).first?.session.title, "Chat 25")
        XCTAssertEqual(list(.waiting).map(\.id), [entries[0].id])
        XCTAssertEqual(list(.working, search: "CLAUDE").count, 0)
        XCTAssertEqual(list(.all, search: "CLAUDE").map(\.id), [entries[0].id])
        let quiet: [ProjectBrowserEntry] = Array(entries[1...20].reversed())
        XCTAssertEqual(list(.quiet).map(\.id), quiet.map(\.id))
    }

    @MainActor
    func testChangingTranscriptAccessInvalidatesProjectAndArchiveEvidence() async throws {
        let scratch =
            ProcessInfo.processInfo.environment["AGENT_WATCH_TEST_SCRATCH"]
            .map { URL(fileURLWithPath: $0) } ?? FileManager.default.temporaryDirectory
        let home = scratch.appendingPathComponent(UUID().uuidString)
        let folders = AgentFolders(home: home)
        let root = TranscriptLocator.defaultRoot(for: .codex, home: home)
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        let git = Process()
        git.executableURL = URL(fileURLWithPath: "/usr/bin/git")
        git.arguments = ["-c", "init.templateDir=", "init", "--quiet", home.path]
        try git.run()
        git.waitUntilExit()
        XCTAssertEqual(git.terminationStatus, 0)
        let id = UUID().uuidString.lowercased()
        let file = root.appendingPathComponent("rollout-" + id + ".jsonl")
        let metadata: [String: Any] = ["type": "session_meta", "payload": ["id": id, "cwd": home.path]]
        var data = try JSONSerialization.data(withJSONObject: metadata)
        data.append(10)
        try data.write(to: file)
        let row = SessionSnapshot(
            id: SessionSnapshot.id(source: .codex, sessionLabel: HookCaptureRedactor.label(forRawIdentifier: id)),
            source: .codex, arrivalIndex: 0, phase: .executing, lastObservedAt: now, clientKind: .desktop)
        let model = ProjectBrowserModel()
        // The limit is not the subject here, and a busy machine takes longer than the window waits.
        model.readCopy = { GitWorkingCopy.read(in: $0, timeout: 60) }
        defer { model.stop() }
        func setReading(_ enabled: Bool) async throws {
            model.update([row], folders: folders, claudeUsage: nil, readsTranscripts: enabled)
            for _ in 0..<1_200 where model.reading { try await Task.sleep(for: .milliseconds(25)) }
            XCTAssertFalse(model.reading)
        }
        try await setReading(true)
        XCTAssertEqual(try XCTUnwrap(model.entries.first?.copy).root.path, home.resolvingSymlinksInPath().path)
        try await setReading(false)
        XCTAssertEqual(model.entries.map(\.id), [row.id])
        XCTAssertNil(model.entries.first?.copy)
        let archive = TranscriptLocator.codexArchivedSessions(inRoot: root)
        try FileManager.default.createDirectory(at: archive, withIntermediateDirectories: true)
        try FileManager.default.moveItem(at: file, to: archive.appendingPathComponent(file.lastPathComponent))
        try await setReading(true)
        XCTAssertTrue(model.entries.isEmpty)
    }

    func testCompletedTurnFollowsCurrentChatsAndProjectScopeIsNotCapped() {
        let entries = (0...22).map { index in
            ProjectBrowserEntry(
                session: testSession(
                    index: index, phase: index == 22 ? .completed : .executing,
                    lastObservedAt: now.addingTimeInterval(Double(index))), copy: nil)
        }
        let rows = (ProjectBrowserCatalog.visible(entries, scope: .unknown, filter: .all, search: "", now: now) ?? [])
            .map(\.entry)
        XCTAssertEqual(rows.count, entries.count)
        XCTAssertEqual(rows.last?.id, entries[22].id)
        XCTAssertEqual(rows.first?.id, entries[21].id)
    }
}
