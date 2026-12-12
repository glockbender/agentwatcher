import AgentWatchCore
import AgentWatchCoreBridge
import AgentWatchLookup
import AgentWatchTestSupport
import Foundation
import XCTest

@testable import AgentWatchApp

/// The Swift side of `Fixtures/Click/clicks.json`: for each click on a row or a menu line, every
/// question about a process and every step the app took, in order, with its answer, the lines
/// for the log and what the click came to. The Rust core's `session_reach::click` checks itself
/// against it (`engine_bridge`, `every_click_asks_for_the_steps_swift_took_in_order`): the order is
/// part of the rule.
///
/// Every process fact is invented, and nothing comes forward on the screen or is signalled.
///
/// `AGENT_WATCH_RECORD_FIXTURES=1 swift test --filter ClickFixtureTests` writes it again.
@MainActor
final class ClickFixtureTests: XCTestCase {
    private static let fixture = URL(fileURLWithPath: #filePath)
        .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
        .appendingPathComponent("Fixtures/Click/clicks.json")

    nonisolated private static let now = Date(timeIntervalSince1970: 1_700_000_000)
    /// Invented, and the same on every run, so the fixture is too. The exit watch on it reports
    /// on the main queue, after the click it could change is recorded.
    nonisolated private static let agent: Int32 = 52484
    nonisolated private static let shell: Int32 = 52482
    nonisolated private static let login: Int32 = 52480
    nonisolated private static let device = "/dev/ttys012"
    nonisolated private static let before = now.addingTimeInterval(-100)
    nonisolated private static let after = now.addingTimeInterval(100)

    enum Where: String, Encodable {
        case row, menu, menuGone, menuClosed
    }

    /// What bringing the host forward comes to, as `SessionHostRegistry.FocusOutcome` says it.
    struct Focus {
        let raised: Bool
        let tab: TabFocusAttempt
    }

    struct Scenario {
        let name: String
        var clientKind: SessionClientKind? = .cli
        var processID: Int32? = ClickFixtureTests.agent
        /// The phase the clicked row is drawn with, when not the engine's own.
        var phase: SessionPhase?
        var place: Where = .row
        /// Answers to "when did this process start", one per question; the last one repeats.
        var started: [Date?] = [ClickFixtureTests.before]
        var states: [AgentProcessLocator.TerminalState?] = [.attached]
        var device: String? = ClickFixtureTests.device
        var chain: [Int32] = [ClickFixtureTests.agent, ClickFixtureTests.shell, ClickFixtureTests.login]
        var focus = Focus(raised: true, tab: .asked)
    }

    static let scenarios: [Scenario] = [
        Scenario(name: "a terminal row comes forward with its tab"),
        Scenario(name: "nothing comes forward", focus: .init(raised: false, tab: .unaddressable)),
        Scenario(name: "only the window comes forward", focus: .init(raised: true, tab: .missing("no tab found"))),
        Scenario(name: "nothing comes forward, with a reason", focus: .init(raised: false, tab: .missing("no job"))),
        Scenario(name: "the terminal could not be asked", states: [nil]),
        Scenario(name: "a row that lost its terminal at the click is marked and asks", states: [.lost]),
        Scenario(
            name: "a row marked at the click whose process started again asks nothing", started: [before, after],
            states: [.lost]),
        Scenario(name: "a lost terminal with no device left asks nothing", states: [.lost], device: nil),
        Scenario(
            name: "a tab gone with the terminal kept marks the row and asks to hang up",
            focus: .init(raised: false, tab: .gone("Ghostty holds 5 terminals and shows 4"))),
        Scenario(
            name: "a tab gone whose chain starts elsewhere asks nothing", chain: [shell, login],
            focus: .init(raised: false, tab: .gone("Ghostty holds 5 terminals and shows 4"))),
        Scenario(
            name: "a desktop chat said to have lost its tab is not marked", clientKind: .desktop,
            focus: .init(raised: false, tab: .gone("Ghostty holds 5 terminals and shows 4"))),
        Scenario(name: "a marked row asks to discard the output", phase: .terminalClosed, states: [.lost]),
        Scenario(
            name: "a marked row whose terminal never was asks nothing", phase: .terminalClosed, states: [.neverHad]),
        Scenario(name: "a marked row whose process is gone asks nothing", phase: .terminalClosed, started: [nil]),
        Scenario(
            name: "a marked row whose process started later asks nothing", phase: .terminalClosed, started: [after],
            states: [.lost]),
        Scenario(name: "a headless run asks to stop", clientKind: .headless),
        Scenario(
            name: "a headless run whose process started later has nothing", clientKind: .headless, started: [after]),
        Scenario(name: "a headless run with no process has nothing", clientKind: .headless, processID: nil),
        Scenario(name: "a desktop chat comes forward", clientKind: .desktop),
        Scenario(name: "a row with no process comes forward", processID: nil),
        Scenario(name: "a menu line comes forward", place: .menu),
        Scenario(name: "a menu line whose session lost its terminal asks", place: .menu, states: [.lost]),
        Scenario(name: "a menu line whose session has gone", place: .menuGone),
        Scenario(name: "a menu line whose session has ended", place: .menuClosed),
    ]

    private final class Trace {
        var recording = false
        var steps: [ClickCore.Step] = []
        var notes: [String] = []
    }

    private struct ClickForm: Encodable {
        let kind: String
        let ending: EndingForm?

        init(_ click: SessionClick) {
            switch click {
            case .raised: (kind, ending) = ("raised", nil)
            case .nothingRaised: (kind, ending) = ("nothingRaised", nil)
            case .asksToEndAgent(let way): (kind, ending) = ("asksToEndAgent", EndingForm(way))
            }
        }
    }

    private struct EndingForm: Encodable {
        let kind: String
        var devicePath: String?
        var processIDs: [Int32]?
        var processID: Int32?

        init(_ ending: AgentEnding) {
            switch ending {
            case .discardOutput(let path): (kind, devicePath) = ("discardOutput", path)
            case .hangUp(let ids): (kind, processIDs) = ("hangUp", ids)
            case .terminate(let id): (kind, processID) = ("terminate", id)
            }
        }
    }

    private struct Recorded: Encodable {
        let name: String
        let place: Where
        let session: SessionSnapshot?
        let steps: [ClickCore.Step]
        let notes: [String]
        let click: ClickForm

        func encode(to encoder: any Encoder) throws {
            var container = encoder.container(keyedBy: Keys.self)
            try container.encode(name, forKey: .name)
            try container.encode(place, forKey: .place)
            try container.encode(session, forKey: .session)
            try container.encode(steps, forKey: .steps)
            try container.encode(notes, forKey: .notes)
            try container.encode(click, forKey: .click)
        }

        private enum Keys: String, CodingKey { case name, place, session, steps, notes, click }
    }

    private func record(_ scenario: Scenario) -> Recorded {
        let trace = Trace()
        var started = scenario.started
        var states = scenario.states
        func next<T>(_ answers: inout [T]) -> T {
            answers.count > 1 ? answers.removeFirst() : answers[0]
        }
        let scratch = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        let supervisor = SessionSupervisor(
            settings: WidgetSettingsStore(preferences: try! isolatedPreferences()),
            home: scratch.appendingPathComponent("home"),
            heard: AgentHeardStore(directoryURL: scratch.appendingPathComponent("heard")),
            history: SessionHistoryStore(directoryURL: scratch.appendingPathComponent("history")),
            now: { Self.now },
            liveAgentProcesses: { [] },
            agentProcessStartedAt: { processID in
                guard trace.recording else { return Self.before }
                let at = next(&started)
                trace.steps.append(.startedAt(processID: processID, at: at))
                return at
            },
            terminalState: { processID in
                guard trace.recording else { return .attached }
                let state = next(&states)
                trace.steps.append(
                    .terminalState(
                        processID: processID, state: state.map { ClickCore.TerminalState(rawValue: Self.name($0))! }))
                return state
            },
            terminalDevicePath: { processID in
                trace.steps.append(.terminalDevicePath(processID: processID, path: scenario.device))
                return scenario.device
            },
            releaseTerminal: { _ in
                XCTFail("a click never releases a terminal")
                return false
            },
            terminalProcessChain: { processID in
                trace.steps.append(.terminalProcessChain(processID: processID, chain: scenario.chain))
                return scenario.chain
            },
            hangUp: { _ in
                XCTFail("a click never hangs up")
                return false
            },
            terminate: { _ in
                XCTFail("a click never ends a run")
                return false
            },
            focusHost: { _, _ in
                trace.steps.append(.focusHost(raised: scenario.focus.raised, tab: scenario.focus.tab))
                return SessionHostRegistry.FocusOutcome(raised: scenario.focus.raised, tab: scenario.focus.tab)
            },
            tabIsGoneWithTerminalKept: { _, _ in
                XCTFail("a click never asks this")
                return false
            },
            onChange: { _, _ in },
            onNotableEvent: { line in
                if trace.recording { trace.notes.append(line) }
            }
        )
        supervisor.observeMark = { marked in
            if trace.recording { trace.steps.append(.markTerminalClosed(session: marked)) }
        }
        supervisor.ingest(
            testRequest(
                event: "SessionStart", sessionID: "click", agentProcessID: scenario.processID,
                clientKind: scenario.clientKind))
        if scenario.place == .menuClosed {
            supervisor.ingest(testRequest(event: "SessionEnd", sessionID: "click"))
        }
        var session = supervisor.sessions.first
        if let phase = scenario.phase { session?.phase = phase }
        trace.recording = true
        let click: SessionClick =
            switch scenario.place {
            case .row: supervisor.focus(session!)
            case .menu, .menuClosed: supervisor.focusSession(id: session!.id)
            case .menuGone: supervisor.focusSession(id: "claude:gone")
            }
        trace.recording = false
        return Recorded(
            name: scenario.name, place: scenario.place, session: scenario.place == .menuGone ? nil : session,
            steps: trace.steps, notes: trace.notes, click: ClickForm(click))
    }

    nonisolated private static func name(_ state: AgentProcessLocator.TerminalState) -> String {
        switch state {
        case .attached: "attached"
        case .lost: "lost"
        case .neverHad: "neverHad"
        }
    }

    private func recording(swiftRules: Bool) throws -> Data {
        let recorded = ClickRules.$usesSwiftRules.withValue(swiftRules) { Self.scenarios.map(record) }
        let encoder = JSONEncoder()
        encoder.outputFormatting = [.prettyPrinted, .sortedKeys, .withoutEscapingSlashes]
        return try encoder.encode(recorded)
    }

    /// The Swift rules write the fixture; the app's own path, through the core, must give it back.
    func testEveryClickIsWhatWasRecorded() throws {
        let swift = try recording(swiftRules: true)
        if ProcessInfo.processInfo.environment["AGENT_WATCH_RECORD_FIXTURES"] == "1" {
            try swift.write(to: Self.fixture)
            return
        }
        let recorded = String(decoding: try Data(contentsOf: Self.fixture), as: UTF8.self)
        XCTAssertEqual(String(decoding: swift, as: UTF8.self), recorded, "the Swift rules")
        XCTAssertEqual(String(decoding: try recording(swiftRules: false), as: UTF8.self), recorded, "the core")
    }
}
