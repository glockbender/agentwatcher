import AgentWatchCoreBridge
import AgentWatchTestSupport
import Foundation
import XCTest

@testable import AgentWatchApp
@testable import AgentWatchCore

/// The Swift side of `Fixtures/SupervisorRules/rules.json`: the supervisor's small rules — whether
/// the sweep has work, whether a person's Claude is working, what the question to end an agent
/// says and which process an ending may reach, which folder an event came from, and whether a
/// remembered session still has its agent.
/// Each case is the question as the core gets it and the answer. The Rust core checks itself
/// against it (`engine_bridge`, `every_supervisor_rule_answers_as_swift_did`).
///
/// `AGENT_WATCH_RECORD_FIXTURES=SupervisorRulesFixtureTests swift test --filter SupervisorRulesFixtureTests`
/// writes it again.
@MainActor
final class SupervisorRulesFixtureTests: XCTestCase {
    private static let fixture = FixtureFile.url("SupervisorRules/rules.json")

    private static let heard = Date(timeIntervalSinceReferenceDate: 800_000_000)
    /// A default folder that is the same path on every machine, so its label is too.
    private static let defaultFolder = URL(fileURLWithPath: "/var/empty/.claude", isDirectory: true)

    private enum Value: Encodable {
        case bool(Bool)
        case string(String?)
        case number(Double?)
        case phases([SessionPhase])
        case session(SessionSnapshot)
        case sessions([SessionSnapshot])
        case object([String: Value])

        func encode(to encoder: any Encoder) throws {
            var container = encoder.singleValueContainer()
            switch self {
            case .bool(let value): try container.encode(value)
            case .string(let value): try container.encode(value)
            case .number(let value): try container.encode(value)
            case .phases(let value): try container.encode(value)
            case .session(let value): try container.encode(value)
            case .sessions(let value): try container.encode(value)
            case .object(let value): try container.encode(value)
            }
        }
    }

    private struct Case: Encodable {
        let name: String
        let rule: [String: Value]
        let answer: Value
    }

    private static func session(
        _ index: Int, source: AgentSource = .claude, title: String? = "Session", projectName: String? = nil,
        phase: SessionPhase = .executing, clientKind: SessionClientKind? = .cli, viewer: Int32? = nil,
        agent: Int32? = 4_242
    ) -> SessionSnapshot {
        var session = testSession(
            index: index, source: source, title: title, projectName: projectName, phase: phase,
            clientKind: clientKind, lastObservedAt: heard)
        session.viewerProcessID = viewer
        session.agentProcessID = agent
        return session
    }

    private func cases() throws -> [Case] {
        var cases: [Case] = []

        let retentions: [(String, ClosedSessionRetention)] = [
            ("kept until dismissed", .manual), ("kept ten minutes", .after(600)),
        ]
        for (said, retention) in retentions {
            let keep: Value = .number(retention == .manual ? nil : retention.seconds)
            cases.append(
                Case(
                    name: "no rows, \(said)",
                    rule: ["rule": .string("hasMaintenanceWork"), "phases": .phases([]), "keepClosedFor": keep],
                    answer: .bool(SupervisorRules.hasMaintenanceWork(sessions: [], retention: retention))))
            for phase in SessionPhase.allCases {
                let sessions = [Self.session(0, phase: phase)]
                cases.append(
                    Case(
                        name: "one row \(phase.rawValue), \(said)",
                        rule: [
                            "rule": .string("hasMaintenanceWork"), "phases": .phases([phase]), "keepClosedFor": keep,
                        ],
                        answer: .bool(SupervisorRules.hasMaintenanceWork(sessions: sessions, retention: retention))))
            }
        }

        let working: [(String, [SessionSnapshot])] = [
            ("nobody", []),
            ("a Claude session in a terminal working", [Self.session(0)]),
            ("a Claude session of unknown kind working", [Self.session(0, clientKind: nil)]),
            ("a headless Claude run working", [Self.session(0, clientKind: .headless)]),
            ("a Codex thread working", [Self.session(0, source: .codex)]),
            ("a Claude session finished", [Self.session(0, phase: .completed)]),
            ("a Claude session waiting for the person", [Self.session(0, phase: .waitingForUser)]),
            (
                "a headless run and a Codex thread working, a Claude session idle",
                [
                    Self.session(0, clientKind: .headless), Self.session(1, source: .codex),
                    Self.session(2, phase: .idle),
                ]
            ),
        ]
        for (said, sessions) in working {
            cases.append(
                Case(
                    name: "Claude working: \(said)",
                    rule: ["rule": .string("claudeIsWorking"), "sessions": .sessions(sessions)],
                    answer: .bool(SupervisorRules.claudeIsWorking(sessions))))
        }

        let questions: [(String, SessionSnapshot)] = [
            ("a named session in a terminal", Self.session(0, title: "Fix the build", projectName: "app")),
            ("an unnamed session in a project", Self.session(0, title: nil, projectName: "app")),
            ("a session named nothing in a project", Self.session(0, title: "", projectName: "app")),
            ("a session named a space", Self.session(0, title: " ", projectName: "app")),
            ("a session with no name and no project", Self.session(0, title: nil, projectName: "")),
            ("a headless run", Self.session(0, clientKind: .headless)),
            ("a background session with no viewer", Self.session(0, clientKind: .background)),
            ("a background session shown in a terminal", Self.session(0, clientKind: .background, viewer: 777)),
            ("a session of unknown kind", Self.session(0, clientKind: nil)),
        ]
        for (said, open) in questions {
            var session = open
            if session.clientKind != .headless { session.phase = .terminalClosed }
            let question = try XCTUnwrap(SupervisorRules.endAgentQuestion(for: session), said)
            let reason =
                switch question.reason {
                case .closedTerminal: "closedTerminal"
                case .headlessRun: "headlessRun"
                }
            cases.append(
                Case(
                    name: "end agent: \(said)",
                    rule: ["rule": .string("endAgentQuestion"), "session": .session(session)],
                    answer: .object([
                        "reason": .string(reason), "name": .string(question.name),
                    ])))
        }

        let reached = Self.session(0, title: "Fix the build", projectName: "app")
        XCTAssertNil(SupervisorRules.endAgentQuestion(for: reached))
        cases.append(
            Case(
                name: "end agent: a session whose terminal is still there",
                rule: ["rule": .string("endAgentQuestion"), "session": .session(reached)], answer: .string(nil)))

        let own: Int32 = 100
        let processes: [(String, Int32)] = [
            ("an agent", 7_220), ("the lowest it may reach", 2), ("zero, the app's group", 0), ("launchd", 1),
            ("a negative number, a group", -7_220), ("the app itself", own), ("the largest number", .max),
            ("the smallest number", .min),
        ]
        for (said, process) in processes {
            cases.append(
                Case(
                    name: "may terminate: \(said)",
                    rule: [
                        "rule": .string("mayTerminate"), "processID": .number(Double(process)),
                        "ownProcessID": .number(Double(own)),
                    ],
                    answer: .bool(SupervisorRules.mayTerminate(process, ownProcessID: own))))
        }

        let defaultLabel = AgentFolders.label(of: Self.defaultFolder)
        let labels: [(String, String?)] = [
            ("no label", nil),
            ("the default folder's label", defaultLabel),
            ("a listed folder's label", "id_0123456789abcdef"),
            ("a label with capitals", "id_0123456789ABCDEF"),
            ("a label too short", "id_0123"),
            ("a label of another shape", "folder"),
            (
                "a label in fullwidth digits",
                "id_\u{FF10}\u{FF11}\u{FF12}\u{FF13}\u{FF14}\u{FF15}\u{FF16}\u{FF17}\u{FF18}\u{FF19}\u{FF41}\u{FF42}\u{FF43}\u{FF44}\u{FF45}\u{FF46}"
            ),
        ]
        for (said, label) in labels {
            let request = HookIngressRequest(
                source: .claude, declaredEvent: "Stop", payload: .object(["session_id": .string("s")]),
                agentFolderLabel: label)
            let folder: Value =
                switch try XCTUnwrap(
                    SupervisorRules.reportingFolder(of: request, defaultFolder: Self.defaultFolder), said)
                {
                case .default: .object(["kind": .string("default")])
                case .listed(let label): .object(["kind": .string("listed"), "label": .string(label)])
                }
            cases.append(
                Case(
                    name: "reporting folder: \(said)",
                    rule: [
                        "rule": .string("reportingFolder"), "label": .string(label),
                        "defaultFolder": .string(AgentFolders.canonicalPath(of: Self.defaultFolder)),
                    ],
                    answer: folder))
        }

        let alive: [(String, SessionSnapshot, Date?, Bool)] = [
            (
                "a terminal session whose process started before it was heard", Self.session(0), Self.heard - 3_600,
                false
            ),
            ("a terminal session whose process started as it was heard", Self.session(0), Self.heard, false),
            ("a terminal session whose process started after", Self.session(0), Self.heard + 0.5, false),
            ("a terminal session whose process is gone", Self.session(0), nil, true),
            ("a terminal session with no process", Self.session(0, agent: nil), nil, true),
            ("a Codex thread in a terminal", Self.session(0, source: .codex), Self.heard - 60, false),
            (
                "a Codex desktop thread whose app quit while a helper runs",
                Self.session(0, source: .codex, clientKind: .desktop), Self.heard - 60, false
            ),
            (
                "a Codex desktop thread whose app runs", Self.session(0, source: .codex, clientKind: .desktop),
                nil, true
            ),
            (
                "a Claude desktop chat, vouched for by its process, not an app",
                Self.session(0, clientKind: .desktop), Self.heard - 60, false
            ),
            ("a Claude desktop chat whose process is gone", Self.session(0, clientKind: .desktop), nil, true),
            ("a headless run", Self.session(0, clientKind: .headless), Self.heard - 60, false),
        ]
        for (said, session, startedAt, appRunning) in alive {
            let running = session.source.desktopBundleIdentifier.map { _ in appRunning }
            cases.append(
                Case(
                    name: "host alive: \(said)",
                    rule: [
                        "rule": .string("isHostAlive"), "session": .session(session),
                        "startedAt": .number(startedAt?.timeIntervalSinceReferenceDate),
                        "desktopAppRunning": running.map(Value.bool) ?? .string(nil),
                    ],
                    answer: .bool(
                        SupervisorRules.isHostAlive(
                            session, processStartedAt: { _ in startedAt }, isApplicationRunning: { _ in appRunning }))
                ))
        }
        return cases
    }

    private func recording() throws -> Data {
        // Not `let cases`: the GitHub runner's Swift crashed on that line (failed to produce
        // diagnostic), probably over a closure naming the method its own constant shadows.
        let recorded: [Case] = try self.cases()
        return try FixtureFile.encoder().encode(recorded)
    }

    /// The app's own path, through the bridge, gives back what the core answers alone.
    func testEveryRuleAnswersWhatWasRecorded() throws {
        try FixtureFile.assertRecorded(try recording(), at: Self.fixture, of: Self.self)
    }

    /// The answers of the rules an ending rests on, written out.
    func testTheCoreAnswersEachRule() {
        let session = Self.session(0, clientKind: .headless)
        XCTAssertEqual(SupervisorCore.hasMaintenanceWork(phases: [.executing], keepClosedFor: nil), true)
        XCTAssertEqual(SupervisorCore.claudeIsWorking([session]), false)
        XCTAssertEqual(SupervisorCore.endAgentQuestion(session)?.reason, .headlessRun)
        for (process, may) in [
            (7_220, true), (2, true), (.max, true), (0, false), (1, false), (-1, false),
            (-7_220, false), (100, false), (.min, false),
        ] as [(Int32, Bool)] {
            XCTAssertEqual(SupervisorCore.mayTerminate(process, ownProcessID: 100), may, "\(process)")
        }
        XCTAssertEqual(SupervisorCore.reportingFolder(label: nil, defaultFolder: "/var/empty/.claude"), .default)
        XCTAssertEqual(SupervisorCore.isHostAlive(session, startedAt: nil, desktopAppRunning: nil), false)
    }

    /// The rule is the core's alone (`native/core/tests/codex_clients.rs`); here is that its
    /// question and answer cross the bridge.
    func testTheCoreFindsTheClientsOfACodexThread() {
        let label = HookCaptureRedactor.label(forRawIdentifier: "thread-1")
        let thread = SessionSnapshot(
            id: SessionSnapshot.id(source: .codex, sessionLabel: label), source: .codex, arrivalIndex: 0,
            lastObservedAt: Date(timeIntervalSince1970: 1_000), sharedHostProcessID: 897)
        let programs = [
            CodexTerminalProgram(processID: 10, arguments: ["codex", "go"], workingDirectory: "/p/alpha"),
            CodexTerminalProgram(processID: 11, arguments: ["codex"], workingDirectory: "/p/beta"),
            CodexTerminalProgram(processID: 12, arguments: ["codex"], workingDirectory: nil),
        ]
        XCTAssertEqual(SupervisorCore.codexClients(of: thread, folder: "/p/alpha", among: programs), [10])
        XCTAssertEqual(SupervisorCore.codexClients(of: thread, folder: nil, among: programs), [])
        let resumed = CodexTerminalProgram(
            processID: 13, arguments: ["codex", "resume", "thread-1"], workingDirectory: nil)
        XCTAssertEqual(
            SupervisorCore.codexClients(of: thread, folder: "/p/alpha", among: programs + [resumed]), [13])
    }
}
