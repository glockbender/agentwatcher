import AgentWatchCoreBridge
import AgentWatchLookup
import AgentWatchTestSupport
import Foundation
import XCTest

@testable import AgentWatchApp
@testable import AgentWatchCore

/// The Swift side of `Fixtures/Click/reach.json`: what a click on a row would do, as the card and
/// the menu ask it (`reach`); whether the question to end an agent still holds; and the yes to it
/// (`endAgent`). Each is recorded with every question about a process in order, the lines the
/// rule writes, its answer, and — for the yes — what the app then did and said about it, which is
/// the shell's and not the core's. The core asks the same steps in the same order
/// (`engine_bridge`, `every_reach_and_end_asks_for_the_steps_swift_took_in_order`).
///
/// `AGENT_WATCH_RECORD_FIXTURES=1 swift test --filter ReachFixtureTests` writes it again.
@MainActor
final class ReachFixtureTests: XCTestCase {
    private static let fixture = URL(fileURLWithPath: #filePath)
        .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
        .appendingPathComponent("Fixtures/Click/reach.json")

    nonisolated private static let now = Date(timeIntervalSince1970: 1_700_000_000)
    /// Invented, and the same on every run, so the fixture is too.
    nonisolated private static let agent: Int32 = 52484
    nonisolated private static let shell: Int32 = 52482
    nonisolated private static let login: Int32 = 52480
    nonisolated private static let device = "/dev/ttys012"
    nonisolated private static let before = now.addingTimeInterval(-100)
    nonisolated private static let after = now.addingTimeInterval(100)

    enum Rule: String, Encodable {
        case reach, holds, endAgent
    }

    struct Scenario {
        let name: String
        let rule: Rule
        var clientKind: SessionClientKind? = .cli
        var processID: Int32? = ReachFixtureTests.agent
        /// The row is marked as having lost its terminal before it is asked about.
        var marked = false
        /// The session ended before it is asked about.
        var ended = false
        /// The session asked about has gone.
        var gone = false
        var hasApplication = true
        /// Answers to "when did this process start", one per question; the last one repeats.
        var started: [Date?] = [ReachFixtureTests.before]
        var state: AgentProcessLocator.TerminalState? = .attached
        var device: String? = ReachFixtureTests.device
        var chain: [Int32] = [ReachFixtureTests.agent, ReachFixtureTests.shell, ReachFixtureTests.login]
        var tabGone = true
        /// Whether ending the agent works, once the app tries.
        var works = true
    }

    static let scenarios: [Scenario] = [
        Scenario(name: "a terminal row held by an application", rule: .reach),
        Scenario(name: "a terminal row nothing holds", rule: .reach, hasApplication: false),
        Scenario(name: "a desktop chat", rule: .reach, clientKind: .desktop),
        Scenario(name: "a marked row whose terminal was taken", rule: .reach, marked: true, state: .lost),
        Scenario(
            name: "a marked row whose terminal was taken, no device left", rule: .reach, marked: true, state: .lost,
            device: nil),
        Scenario(name: "a marked row whose tab was closed", rule: .reach, marked: true),
        Scenario(name: "a marked row whose chain starts elsewhere", rule: .reach, marked: true, chain: [shell, login]),
        Scenario(name: "a marked row whose terminal never was", rule: .reach, marked: true, state: .neverHad),
        Scenario(name: "a marked row whose terminal could not be asked", rule: .reach, marked: true, state: nil),
        Scenario(name: "a marked row whose process is gone", rule: .reach, marked: true, started: [nil]),
        Scenario(name: "a marked row whose process started later", rule: .reach, marked: true, started: [after]),
        Scenario(
            name: "a marked row whose process started again while asked", rule: .reach, marked: true,
            started: [before, after], state: .lost),
        Scenario(name: "a headless run", rule: .reach, clientKind: .headless),
        Scenario(
            name: "a headless run whose process started later", rule: .reach, clientKind: .headless, started: [after]),
        Scenario(name: "a headless run with no process", rule: .reach, clientKind: .headless, processID: nil),
        Scenario(name: "the question for a marked row holds", rule: .holds, marked: true, state: .lost),
        Scenario(
            name: "the question for a marked row with nothing to end it", rule: .holds, marked: true, state: .neverHad),
        Scenario(name: "the question for a row back in its terminal", rule: .holds),
        Scenario(name: "the question for a headless run holds", rule: .holds, clientKind: .headless),
        Scenario(name: "the question for a headless run that ended", rule: .holds, clientKind: .headless, ended: true),
        Scenario(name: "the question for a session that has gone", rule: .holds, gone: true),
        Scenario(name: "yes, for a session that has gone", rule: .endAgent, gone: true),
        Scenario(name: "yes, for a headless run", rule: .endAgent, clientKind: .headless),
        Scenario(
            name: "yes, for a headless run that will not stop", rule: .endAgent, clientKind: .headless, works: false),
        Scenario(
            name: "yes, for a headless run whose process started later", rule: .endAgent, clientKind: .headless,
            started: [after]),
        Scenario(name: "yes, for a row back in its terminal", rule: .endAgent),
        Scenario(name: "yes, for a marked row whose terminal was taken", rule: .endAgent, marked: true, state: .lost),
        Scenario(
            name: "yes, for a marked row whose output stays", rule: .endAgent, marked: true, state: .lost, works: false),
        Scenario(name: "yes, for a marked row whose tab was closed", rule: .endAgent, marked: true),
        Scenario(name: "yes, for a marked row whose hang-up fails", rule: .endAgent, marked: true, works: false),
        Scenario(name: "yes, for a marked row whose tab is back", rule: .endAgent, marked: true, tabGone: false),
        Scenario(
            name: "yes, for a marked row whose process started again before the hang-up", rule: .endAgent, marked: true,
            started: [before, before, after]),
        Scenario(
            name: "yes, for a marked row whose process started again after the tab check", rule: .endAgent,
            marked: true, started: [before, before, before, after]),
        Scenario(
            name: "yes, for a marked row whose terminal never was", rule: .endAgent, marked: true, state: .neverHad),
        Scenario(name: "yes, for a marked row whose process is gone", rule: .endAgent, marked: true, started: [nil]),
    ]

    private final class Trace {
        var recording = false
        var acting = false
        var steps: [ClickCore.Step] = []
        var notes: [String] = []
        var acted: [String] = []
    }

    private struct Recorded: Encodable {
        let name: String
        let rule: Rule
        let id: String
        let session: SessionSnapshot?
        let steps: [ClickCore.Step]
        let notes: [String]
        let answer: Answer
        let acted: [String]

        func encode(to encoder: any Encoder) throws {
            var container = encoder.container(keyedBy: Keys.self)
            try container.encode(name, forKey: .name)
            try container.encode(rule, forKey: .rule)
            try container.encode(id, forKey: .id)
            try container.encode(session, forKey: .session)
            try container.encode(steps, forKey: .steps)
            try container.encode(notes, forKey: .notes)
            try container.encode(answer, forKey: .answer)
            try container.encode(acted, forKey: .acted)
        }

        private enum Keys: String, CodingKey { case name, rule, id, session, steps, notes, answer, acted }
    }

    /// The answer as the core writes it: a reach, whether the question holds, or an ending.
    private enum Answer: Encodable {
        case reach(SessionReach)
        case holds(Bool)
        case ending(AgentEnding?)

        func encode(to encoder: any Encoder) throws {
            var container = encoder.singleValueContainer()
            switch self {
            case .reach(let reach):
                switch reach {
                case .anApplication: try container.encode(Form(kind: "anApplication"))
                case .nowhere: try container.encode(Form(kind: "nowhere"))
                case .closedTerminal(let ending):
                    try container.encode(Form(kind: "closedTerminal", ending: .some(ending.map(EndingForm.init))))
                case .headlessRun(let ending):
                    try container.encode(Form(kind: "headlessRun", ending: .some(ending.map(EndingForm.init))))
                }
            case .holds(let holds): try container.encode(holds)
            case .ending(let ending): try container.encode(ending.map(EndingForm.init))
            }
        }
    }

    private struct Form: Encodable {
        let kind: String
        /// Absent for a reach with no ending to tell, `null` for one that has none.
        var ending: EndingForm??

        func encode(to encoder: any Encoder) throws {
            var container = encoder.container(keyedBy: Keys.self)
            try container.encode(kind, forKey: .kind)
            if let ending { try container.encode(ending, forKey: .ending) }
        }

        private enum Keys: String, CodingKey { case kind, ending }
    }

    private struct EndingForm: Encodable {
        let kind: String
        var devicePath: String?
        var processIDs: [Int32]?
        var processID: Int32?

        init(_ ending: AgentEnding) {
            switch ending {
            case .discardOutput(let path): (kind, devicePath) = ("discardOutput", path)
            case .hangUp(let processIDs): (kind, self.processIDs) = ("hangUp", processIDs)
            case .terminate(let processID): (kind, self.processID) = ("terminate", processID)
            }
        }
    }

    private func record(_ scenario: Scenario) -> Recorded {
        let trace = Trace()
        var started = scenario.started
        func next<T>(_ answers: inout [T]) -> T {
            answers.count > 1 ? answers.removeFirst() : answers[0]
        }
        func act(_ said: String) -> Bool {
            trace.acting = true
            trace.acted.append(said)
            return scenario.works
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
                trace.steps.append(
                    .terminalState(processID: processID, state: scenario.state.map(ClickCore.TerminalState.init)))
                return scenario.state
            },
            terminalDevicePath: { processID in
                trace.steps.append(.terminalDevicePath(processID: processID, path: scenario.device))
                return scenario.device
            },
            releaseTerminal: { path in act("discard \(path)") },
            terminalProcessChain: { processID in
                trace.steps.append(.terminalProcessChain(processID: processID, chain: scenario.chain))
                return scenario.chain
            },
            hangUp: { processIDs in act("hang up \(processIDs.map(String.init).joined(separator: " "))") },
            terminate: { processID in act("terminate \(processID)") },
            focusHost: { _, _ in
                XCTFail("nothing here brings a host forward")
                return SessionHostRegistry.FocusOutcome(raised: false, tab: .unaddressable)
            },
            tabIsGoneWithTerminalKept: { _, _ in
                trace.steps.append(.tabIsGoneWithTerminalKept(gone: scenario.tabGone))
                return scenario.tabGone
            },
            onChange: { _, _ in },
            onNotableEvent: { line in
                guard trace.recording else { return }
                if trace.acting { trace.acted.append(line) } else { trace.notes.append(line) }
            }
        )
        supervisor.hasApplication = { _ in
            if trace.recording { trace.steps.append(.hasApplication(has: scenario.hasApplication)) }
            return scenario.hasApplication
        }
        supervisor.ingest(
            testRequest(
                event: "SessionStart", sessionID: "reach", agentProcessID: scenario.processID,
                clientKind: scenario.clientKind))
        let id = scenario.gone ? "claude:gone" : supervisor.sessions[0].id
        if scenario.ended {
            supervisor.ingest(testRequest(event: "SessionEnd", sessionID: "reach"))
        }
        if scenario.marked {
            XCTAssertNotNil(supervisor.markRow(id), scenario.name)
        }
        let session = supervisor.sessions.first { $0.id == id }
        trace.recording = true
        let answer: Answer =
            switch scenario.rule {
            case .reach: .reach(supervisor.reach(for: session!))
            case .holds: .holds(supervisor.endAgentQuestionHolds(for: session))
            case .endAgent: .ending(endAgent(supervisor, id: id, trace: trace))
            }
        trace.recording = false
        return Recorded(
            name: scenario.name, rule: scenario.rule, id: id, session: session, steps: trace.steps,
            notes: trace.notes, answer: answer, acted: trace.acted)
    }

    /// The yes, with the way the rules chose read off what the app then did.
    private func endAgent(_ supervisor: SessionSupervisor, id: String, trace: Trace) -> AgentEnding? {
        supervisor.endAgent(ofSessionWithID: id)
        guard let said = trace.acted.first else { return nil }
        let words = said.split(separator: " ")
        switch words[0] {
        case "discard": return .discardOutput(devicePath: String(words[1]))
        case "hang": return .hangUp(processIDs: words.dropFirst(2).compactMap { Int32($0) })
        case "terminate": return .terminate(processID: Int32(words[1])!)
        default:
            XCTFail("an action this fixture does not know: \(said)")
            return nil
        }
    }

    private func recording(swiftRules: Bool) throws -> Data {
        let recorded = ClickRules.$usesSwiftRules.withValue(swiftRules) { Self.scenarios.map(record) }
        let encoder = JSONEncoder()
        encoder.outputFormatting = [.prettyPrinted, .sortedKeys, .withoutEscapingSlashes]
        return try encoder.encode(recorded)
    }

    /// The Swift rules write the fixture; the app's own path, through the core, must give it back.
    func testEveryReachAndYesIsWhatWasRecorded() throws {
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
