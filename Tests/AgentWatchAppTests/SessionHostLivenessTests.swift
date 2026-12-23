import AgentWatchCore
import AgentWatchTestSupport
import XCTest

@testable import AgentWatchApp

/// Whether a remembered session's agent is still there. Restoring a row nothing can vouch
/// for would put a session in the widget that ended while the app was not running.
@MainActor
final class SessionHostLivenessTests: XCTestCase {
    private let moment = Date(timeIntervalSince1970: 1_700_000_000)

    /// A desktop session is vouched for by its application and never by its process. Codex
    /// leaves helper processes behind when it quits — the reason `agentApplicationTerminated`
    /// exists — so a PID check would report a session as live because a helper of a dead app
    /// is still running.
    func testADesktopSessionIsVouchedForByItsApplication() {
        var session = testSession(source: .codex, clientKind: .desktop, lastObservedAt: moment)
        session.agentProcessID = 4_242

        XCTAssertTrue(
            SessionHostRegistry.isHostAlive(
                session,
                processStartedAt: { _ in self.moment - 60 },
                isApplicationRunning: { _ in true }
            )
        )
        XCTAssertFalse(
            SessionHostRegistry.isHostAlive(
                session,
                processStartedAt: { _ in self.moment - 60 },
                isApplicationRunning: { _ in false }
            ),
            "a live helper process must not vouch for an application that has quit"
        )
    }

    /// A PID is not an identity. macOS reuses them, and a laptop that ran overnight will have
    /// wrapped around, so a remembered session can name a number that now belongs to
    /// something else entirely. A process that started after the session was last heard from
    /// cannot be the one that was sending those events.
    func testAProcessIsOnlyEvidenceIfItIsOlderThanTheLastThingHeard() {
        let cliSession = session {
            $0.clientKind = .cli
            $0.agentProcessID = 4_242
        }

        XCTAssertTrue(
            SessionHostRegistry.isHostAlive(
                cliSession,
                processStartedAt: { _ in self.moment - 3_600 },
                isApplicationRunning: { _ in false }
            )
        )
        XCTAssertFalse(
            SessionHostRegistry.isHostAlive(
                cliSession,
                processStartedAt: { _ in self.moment + 1 },
                isApplicationRunning: { _ in false }
            ),
            "a process younger than the session's own last event is somebody else's"
        )
        XCTAssertFalse(
            SessionHostRegistry.isHostAlive(
                cliSession,
                processStartedAt: { _ in nil },
                isApplicationRunning: { _ in false }
            ),
            "and a process the kernel will not name is gone"
        )
    }

    /// A Codex thread in a terminal is vouched for by its `codex`, the way a Claude session is
    /// by its agent: only the desktop application is asked instead of its process.
    func testACodexThreadInATerminalIsVouchedForByItsProcess() {
        var thread = testSession(source: .codex, clientKind: .cli, lastObservedAt: moment)
        thread.agentProcessID = 4_242

        XCTAssertTrue(
            SessionHostRegistry.isHostAlive(
                thread,
                processStartedAt: { _ in self.moment - 3_600 },
                isApplicationRunning: { _ in false }
            )
        )
        XCTAssertFalse(
            SessionHostRegistry.isHostAlive(
                thread,
                processStartedAt: { _ in nil },
                isApplicationRunning: { _ in true }
            ),
            "the desktop application running says nothing about a thread in a terminal"
        )
    }

    /// Nothing to ask, so nothing is claimed. A row the app cannot vouch for is worse than a
    /// missing one: it says a session is there, and nothing will ever take it away.
    func testASessionWithNothingToVouchForItIsNotRestored() {
        XCTAssertFalse(
            SessionHostRegistry.isHostAlive(
                session { $0.clientKind = .cli },
                processStartedAt: { _ in self.moment - 3_600 },
                isApplicationRunning: { _ in true }
            )
        )
    }

    /// Asking where a session is must never be what puts it beyond the sweep's reach.
    ///
    /// `watchedSessionIDs` is the registry's record of which sessions have a process-exit
    /// watch, and the engine reads it as "somebody will report this one's death" — so a
    /// session in it is one `markUnwatchedSessionsDisconnected` leaves alone. `associate`
    /// declines a Codex desktop session, because a PID cannot vouch for a client whose
    /// application hosts many threads in one process. A hover that created the record anyway
    /// would put that session into the set with nothing watching it, and nothing left to
    /// retire it.
    func testHoveringASessionTheRegistryDeclinedDoesNotGiveItAWatchItDoesNotHave() {
        let registry = SessionHostRegistry { _ in }
        var codex = testSession(source: .codex, clientKind: .desktop, lastObservedAt: Date())
        // A number this process really holds, so the tree above it is walkable and the first
        // branch of `application(for:)` is actually taken.
        codex.agentProcessID = getpid()

        registry.associate(codex)
        _ = registry.reach(for: codex)
        _ = registry.focus(codex)

        XCTAssertTrue(
            registry.watchedSessionIDs.isEmpty,
            "a session nothing is watching must stay visible to the sweep"
        )
    }

    /// The core takes the terminal's process off such a row; the watch on it has to go as well,
    /// or closing the terminal closes a thread that goes on in ChatGPT.app.
    func testAThreadTakenUpInTheDesktopApplicationIsNoLongerWatchedInItsTerminal() {
        let registry = SessionHostRegistry { _ in }
        var thread = testSession(source: .codex, clientKind: .cli, lastObservedAt: Date())
        thread.agentProcessID = getpid()
        registry.associate(thread)
        XCTAssertEqual(registry.watchedSessionIDs, [thread.id])

        thread.clientKind = .desktop
        thread.agentProcessID = nil
        registry.associate(thread)

        XCTAssertTrue(registry.watchedSessionIDs.isEmpty)
    }

    /// The same rule, now asked by name, because two paths need it and only one used to ask.
    ///
    /// Vouching for a remembered row asked it. Deciding which application to raise did not,
    /// and walked the tree from whatever process now holds the number — so a session whose
    /// agent had exited could hand a click a stranger's application to bring forward.
    func testWhetherTheNumberIsStillTheAgentIsOneRuleBothPathsAsk() {
        XCTAssertTrue(
            SessionHostRegistry.isStillTheAgent(
                agentProcessID: 4_242,
                lastObservedAt: moment,
                processStartedAt: { _ in self.moment - 3_600 }
            )
        )
        XCTAssertFalse(
            SessionHostRegistry.isStillTheAgent(
                agentProcessID: 4_242,
                lastObservedAt: moment,
                processStartedAt: { _ in self.moment + 1 }
            ),
            "a process younger than the session's last event is a reused number"
        )
        XCTAssertFalse(
            SessionHostRegistry.isStillTheAgent(
                agentProcessID: 4_242,
                lastObservedAt: moment,
                processStartedAt: { _ in nil }
            ),
            "and a number the kernel will not name holds nothing"
        )
    }

    /// A background session's press opens a terminal tab with `claude attach` instead of
    /// raising a window, and the job to attach to is read from Claude Code's own record of
    /// the process. When there is no record, the outcome says so — the alternative is a
    /// press that does nothing and a log line that says only that.
    func testABackgroundSessionWithNoRecordOfItsProcessSaysSo() throws {
        let registry = SessionHostRegistry(claudeHome: try temporaryClaudeHome()) { _ in }
        var background = testSession(clientKind: .background, lastObservedAt: moment)
        background.agentProcessID = 4_242

        let outcome = registry.focus(background)

        XCTAssertFalse(outcome.raised)
        XCTAssertEqual(outcome.tab, .missing("Claude Code keeps no record of process 4242"))
    }

    /// An interactive session has a record too, with no job in it. Only a background session
    /// reaches this code, so a record without a job is Claude Code's file changing shape —
    /// worth a line that says which file, not a silent press.
    func testABackgroundSessionWhoseRecordNamesNoJobSaysSo() throws {
        let home = try temporaryClaudeHome()
        try Data(#"{"pid":"4242","kind":"interactive","name":"unnamed"}"#.utf8)
            .write(to: BackgroundSessionAttach.sessionRecordURL(claudeHome: home, agentProcessID: 4_242))
        let registry = SessionHostRegistry(claudeHome: home) { _ in }
        var background = testSession(clientKind: .background, lastObservedAt: moment)
        background.agentProcessID = 4_242

        let outcome = registry.focus(background)

        XCTAssertFalse(outcome.raised)
        XCTAssertEqual(outcome.tab, .missing("Claude Code's record of the process names no job to attach to"))
    }

    /// A background session shown in a terminal is reached the way a terminal session is:
    /// through the terminal's process tree, never through `claude attach` — which would open
    /// the session a second time beside the tab already showing it.
    func testABackgroundSessionShownInATerminalIsReachedLikeATerminalSession() throws {
        let registry = SessionHostRegistry(claudeHome: try temporaryClaudeHome()) { _ in }
        var background = testSession(clientKind: .background, lastObservedAt: moment)
        background.agentProcessID = 4_242
        background.viewerProcessID = 4_243

        let outcome = registry.focus(background)

        XCTAssertFalse(outcome.raised, "no such process, so nothing to raise")
        XCTAssertEqual(outcome.tab, .unaddressable, "the terminal's way, not the attach's")
    }

    /// A background session with no terminal showing it has no application, by definition of
    /// what background means: its tree ends at `launchd`. So none is named for it — not from
    /// a walk, and not from memory either. The memory is the trap: a hover while the terminal
    /// still showed it remembered that terminal's application, and once the terminal was gone
    /// the card promised to bring it forward while the click attached instead.
    func testABackgroundSessionWithNoTerminalShowingItHasNothingToBringForward() throws {
        let registry = SessionHostRegistry(claudeHome: try temporaryClaudeHome()) { _ in }
        // This process, whose tree does reach an application on a developer's machine — the
        // terminal or the IDE the tests run from — which is exactly what must not be named.
        var background = testSession(clientKind: .background, lastObservedAt: Date())
        background.agentProcessID = getpid()

        XCTAssertEqual(registry.reach(for: background), .nowhere)
    }

    /// A `codex exec` run is the one Codex process that holds a single session, so its exit
    /// ends the run and is watched like a Claude agent's. Above it is only the program that
    /// started it — here the test runner's terminal or IDE — which is nothing to bring forward.
    func testAHeadlessCodexRunIsWatchedByItsProcessAndReachesNoApplication() {
        let registry = SessionHostRegistry { _ in }
        var run = testSession(source: .codex, clientKind: .headless, lastObservedAt: Date())
        run.agentProcessID = getpid()

        registry.associate(run)

        XCTAssertEqual(registry.watchedSessionIDs, [run.id])
        XCTAssertEqual(registry.reach(for: run), .nowhere)
    }

    /// A Codex thread in a terminal has a process of its own, as a run does: the `codex` its
    /// hooks run under. Its exit ends the thread and is watched like a Claude agent's.
    func testACodexThreadInATerminalIsWatchedByItsProcess() {
        let registry = SessionHostRegistry { _ in }
        var thread = testSession(source: .codex, clientKind: .cli, lastObservedAt: Date())
        thread.agentProcessID = getpid()

        registry.associate(thread)

        XCTAssertEqual(registry.watchedSessionIDs, [thread.id])
    }

    /// A thread in the server terminals share is watched by the server, whose end is its end. What
    /// a click reaches is asked of the clients alone, never of what stands above the server.
    func testACodexThreadInTheSharedServerIsWatchedByTheServerAndReachedThroughItsClients() {
        var asked: [String] = []
        let registry = SessionHostRegistry(
            onAgentProcessExit: { _ in },
            clientsOfThread: { thread in
                asked.append(thread.id)
                return []
            })
        var thread = testSession(source: .codex, clientKind: .cli, lastObservedAt: Date())
        thread.sharedHostProcessID = getpid()

        registry.associate(thread)

        XCTAssertEqual(registry.watchedSessionIDs, [thread.id])
        XCTAssertEqual(registry.reach(for: thread), .nowhere)
        XCTAssertEqual(asked, [thread.id])
        XCTAssertTrue(
            SessionHostRegistry.isHostAlive(
                thread, processStartedAt: { _ in .distantPast }, isApplicationRunning: { _ in false }))
        XCTAssertFalse(
            SessionHostRegistry.isHostAlive(
                thread, processStartedAt: { _ in nil }, isApplicationRunning: { _ in true }))
    }

    /// Several clients may fit one thread. A click goes on only when all of them are in one
    /// application: any other window may not hold the thread.
    func testAClickGoesToTheOneApplicationAllClientsAreIn() {
        XCTAssertEqual(SessionHostRegistry.onlyApplication(of: [500]), 500)
        XCTAssertEqual(SessionHostRegistry.onlyApplication(of: [500, 500]), 500)
        XCTAssertNil(SessionHostRegistry.onlyApplication(of: [500, 600]))
        XCTAssertNil(SessionHostRegistry.onlyApplication(of: [500, nil]))
        XCTAssertNil(SessionHostRegistry.onlyApplication(of: [nil, nil]))
        XCTAssertNil(SessionHostRegistry.onlyApplication(of: []))
    }

    /// A `~/.claude` of this test's own, with the `sessions` folder Claude Code keeps there.
    private func temporaryClaudeHome() throws -> URL {
        let home = FileManager.default.temporaryDirectory
            .appendingPathComponent("agent-watch-tests-\(UUID().uuidString)", isDirectory: true)
            .appendingPathComponent(".claude", isDirectory: true)
        try FileManager.default.createDirectory(
            at: home.appendingPathComponent("sessions", isDirectory: true),
            withIntermediateDirectories: true
        )
        addTeardownBlock {
            try? FileManager.default.removeItem(at: home.deletingLastPathComponent())
        }
        return home
    }

    private func session(_ configure: (inout SessionSnapshot) -> Void) -> SessionSnapshot {
        var session = testSession(lastObservedAt: moment)
        configure(&session)
        return session
    }
}
