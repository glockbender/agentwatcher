import AgentWatchCore
import AgentWatchCoreBridge
import AgentWatchTestSupport
import Foundation
import XCTest

@testable import AgentWatchApp

/// The Swift side of `Fixtures/SupervisorLog/`: what the event log says about sessions — the
/// name each line starts with, and every line the app asks for. The Rust core's
/// `supervisor_log` checks itself against it (`native/core/tests/supervisor_log_fixture.rs`).
///
/// `AGENT_WATCH_RECORD_FIXTURES=SupervisorLogFixtureTests swift test --filter
/// SupervisorLogFixtureTests` writes the file again.
@MainActor
final class SupervisorLogFixtureTests: XCTestCase {
    private static let fixtures = FixtureFile.url("SupervisorLog")

    private typealias Core = SupervisorLogCore

    func testEveryLineIsWhatWasRecorded() throws {
        try FixtureFile.assertRecorded(
            try FixtureFile.encoder().encode(Notes()),
            at: Self.fixtures.appendingPathComponent("notes.json"), of: Self.self, "notes.json")
    }

    // MARK: - Inputs

    /// Identifiers as the wire makes them, and the ones a label must survive: no colon, nothing
    /// before it, an agent this app does not know, capitals, a second colon.
    nonisolated private static let ids = [
        "claude:9f2c", "codex:019a-thread", "", "nocolon", ":lead", "gemini:x", "CLAUDE:x", "claude:a:b",
        "claude", "codex:", "über:x",
    ]

    /// A refusal as the core's refused answer spells it (`native/core-ffi/src/event.rs`), plus the
    /// engine's own refusal (`ingestion`) and an error neither side knows (`other`).
    private struct Refusal: Encodable {
        let kind: String
        var version: Int?
        var source: AgentSource?
        var name: String?

        var error: Error {
            switch kind {
            case "unsupportedSchemaVersion": HookIngressError.unsupportedSchemaVersion(version ?? 0)
            case "ingestion": EventIngestionError.unsupportedSchemaVersion(version ?? 0)
            case "expectedJSONObject": HookCaptureError.expectedJSONObject
            case "unsupportedDeclaredEvent": HookCaptureError.unsupportedDeclaredEvent
            case "unsupportedEvent":
                EventNormalizationError.unsupportedEvent(source: source ?? .claude, name: name ?? "")
            case "missingSessionID": EventNormalizationError.missingSessionID
            case "missingActivityID": EventNormalizationError.missingActivityID
            default: CocoaError(.fileNoSuchFile)
            }
        }
    }

    nonisolated private static let names = [
        "Notification", "", "  ", "new\nline", "quote\"d", "bell\u{7}", "é" + String(repeating: "x", count: 300),
        String(repeating: "y", count: 64), String(repeating: "y", count: 65), "\u{202E}reversed", "tab\tname",
    ]

    nonisolated private static var refusals: [Refusal] {
        var list = [
            Refusal(kind: "unsupportedSchemaVersion", version: 2),
            Refusal(kind: "unsupportedSchemaVersion", version: 0),
            Refusal(kind: "unsupportedSchemaVersion", version: -1), Refusal(kind: "ingestion", version: 7),
            Refusal(kind: "expectedJSONObject"), Refusal(kind: "unsupportedDeclaredEvent"),
            Refusal(kind: "missingSessionID"), Refusal(kind: "missingActivityID"), Refusal(kind: "other"),
        ]
        for source in [AgentSource.claude, .codex] {
            for name in names {
                list.append(Refusal(kind: "unsupportedEvent", source: source, name: name))
            }
        }
        return list
    }

    // MARK: - What was written

    private struct Line<Input: Encodable>: Encodable {
        let input: Input
        let line: String?
    }

    private struct ID: Encodable { let id: String }
    private struct Refused: Encodable {
        let source: AgentSource
        let refusal: Refusal
    }
    private struct Closed: Encodable {
        let source: AgentSource
        let sessions: Int
    }
    private struct Restored: Encodable {
        let restored: Int
        let remembered: Int
    }

    private struct Notes: Encodable {
        var labels: [Line<ID>] = SupervisorLogFixtureTests.ids.map {
            Line(input: ID(id: $0), line: Core.label(sessionID: $0))
        }
        var refused: [Line<Refused>] = SupervisorLogFixtureTests.refusals.flatMap { refusal in
            [AgentSource.claude, .codex].map {
                Line(
                    input: Refused(source: $0, refusal: refusal),
                    line: Core.line(.refused(source: $0, error: refusal.error)))
            }
        }
        var terminalsClosed = about("claude:9f2c") { .terminalClosed(id: $0) }
        var viewersGone = about("claude:9f2c") { .viewerGone(id: $0) }
        var viewersFound = about("claude:9f2c") { .viewerFound(id: $0) }
        var removed = about("claude:9f2c") { .removed(id: $0) }
        var endedAsAsked = about("claude:9f2c") { .endedAsAsked(id: $0) }
        var beaconsReset = about("codex:019a") { .beaconReset(id: $0) }
        var dialogsGone = about("claude:9f2c") { .dialogGone(id: $0) }
        var silent = about("claude:9f2c") { .noSignal(id: $0) }
        var desktopAppsClosed: [Line<Closed>] = [(.claude, 1), (.codex, 3)].map {
            Line(
                input: Closed(source: $0, sessions: $1),
                line: Core.line(.desktopAppClosed(source: $0, sessions: $1)))
        }
        var restored: [Line<Restored>] = [(0, 2), (3, 3)].map {
            Line(
                input: Restored(restored: $0, remembered: $1),
                line: Core.line(.restored(restored: $0, remembered: $1)))
        }
        var settingsKept = about("settings.unreadable.json") { .settingsKept(name: $0) }

        private static func about(_ id: String, _ note: (String) -> Core.Note) -> [Line<ID>] {
            [Line(input: ID(id: id), line: Core.line(note(id)))]
        }
    }
}
