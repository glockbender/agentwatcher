import AgentWatchCore
import AgentWatchCoreBridge
import AgentWatchTestSupport
import Foundation
import XCTest

@testable import AgentWatchApp

/// The Swift side of `Fixtures/SupervisorLog/`: what the event log says about sessions — the
/// name each line starts with, and every line the engine's decisions are told in. The Rust core's
/// `supervisor_log` checks itself against it (`native/core/tests/supervisor_log_fixture.rs`).
///
/// The four labels in `knownDifferences` stand in the file as the app wrote them before the rule
/// moved to the core. `AGENT_WATCH_RECORD_FIXTURES=SupervisorLogFixtureTests swift test --filter
/// SupervisorLogFixtureTests` writes the file again from the core's answers; the differences are
/// then gone, here and in the Rust test.
@MainActor
final class SupervisorLogFixtureTests: XCTestCase {
    private static let fixtures = FixtureFile.url("SupervisorLog")

    private typealias Rules = SupervisorLogRules

    func testEveryLineIsWhatWasRecorded() throws {
        let url = Self.fixtures.appendingPathComponent("notes.json")
        let lines = try FixtureFile.encoder().encode(Notes())
        guard var expected = try FixtureFile.recorded(lines, at: url, of: Self.self) else { return }
        for (recorded, core) in Self.knownDifferences {
            XCTAssertTrue(expected.contains("\"line\" : \"\(recorded)\""), recorded)
            expected = expected.replacingOccurrences(of: "\"line\" : \"\(recorded)\"", with: "\"line\" : \"\(core)\"")
        }
        XCTAssertEqual(Array(lines), Array(expected.utf8), String(decoding: lines, as: UTF8.self))
    }

    /// Labels the core writes otherwise than the file holds them
    /// (`native/core/tests/supervisor_log_fixture.rs` lists the same): a prefix that names no agent
    /// is capitalized in the file, and the core leaves it as it is. No identifier the app makes looks
    /// like these.
    private static let knownDifferences = [
        ("Nocolon · nocolon", "nocolon · nocolon"), ("Gemini · gemini:x", "gemini · gemini:x"),
        ("Claude · CLAUDE:x", "CLAUDE · CLAUDE:x"), ("Über · über:x", "über · über:x"),
    ]

    // MARK: - Inputs

    /// Identifiers as the wire makes them, and the ones a label must survive: no colon, nothing
    /// before it, an agent this app does not know, capitals, a second colon.
    nonisolated private static let ids = [
        "claude:9f2c", "codex:019a-thread", "", "nocolon", ":lead", "gemini:x", "CLAUDE:x", "claude:a:b",
        "claude", "codex:", "über:x",
    ]

    nonisolated private static func snapshot(_ id: String) -> SessionSnapshot {
        SessionSnapshot(
            id: id, source: id.hasPrefix("codex") ? .codex : .claude, arrivalIndex: 0,
            lastObservedAt: Date(timeIntervalSinceReferenceDate: 800_000_000))
    }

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

    private struct Fact: Encodable {
        let fact: String
        var kind: String?

        var value: TranscriptFact {
            let at = Date(timeIntervalSinceReferenceDate: 800_000_000)
            switch fact {
            case "codexQuestionAsked": return .codexQuestionAsked(activityID: "call_1", at: at)
            case "codexQuestionAnswered": return .codexQuestionAnswered(activityID: "call_1", at: at)
            case "codexTextSubmitted": return .codexTextSubmitted(at: at)
            case "callStarted": return .callStarted(activityID: "call_1", kind: ActivityKind(rawValue: kind!)!, at: at)
            case "callReturned": return .callReturned(activityID: "call_1", at: at)
            case "callFailed": return .callFailed(activityID: "call_1", at: at)
            case "workEnded": return .workEnded(activityID: "call_1", at: at)
            case "turnInterrupted": return .turnInterrupted(at: at)
            case "turnRateLimited": return .turnRateLimited(at: at)
            case "turnFailed": return .turnFailed(at: at)
            default: preconditionFailure("a fact the test does not know: \(fact)")
            }
        }
    }

    nonisolated private static var facts: [Fact] {
        [
            "codexQuestionAsked", "codexQuestionAnswered", "codexTextSubmitted", "callReturned", "callFailed",
            "workEnded",
            "turnInterrupted", "turnRateLimited", "turnFailed",
        ].map { Fact(fact: $0) }
            + ActivityKind.allCases.map { Fact(fact: "callStarted", kind: $0.rawValue) }
    }

    /// Fails to build when `TranscriptFact` gains a case, so that `facts` is extended with it.
    private static func listed(_ fact: TranscriptFact) {
        switch fact {
        case .codexQuestionAsked, .codexQuestionAnswered, .codexTextSubmitted, .callStarted, .callReturned,
            .callFailed, .workEnded, .turnInterrupted, .turnRateLimited, .turnFailed:
            break
        }
    }

    nonisolated private static let faults: [MonitoringFault] = [
        .transcriptNotFound, .transcriptUnreadable, .transcriptResynchronized, .unexplainedSilence,
    ]

    // MARK: - What was written

    private struct Line<Input: Encodable>: Encodable {
        let input: Input
        let line: String?
    }

    private struct ID: Encodable { let id: String }
    private struct Withheld: Encodable {
        let source: AgentSource
        let sessionLabel: String
        let withheld: String?
    }
    private struct Continued: Encodable {
        let id: String
        let inBackground: Bool
        let foldedOwnRow: Bool
    }
    private struct Release: Encodable {
        let id: String
        let copyCount: Int
        let rowWasClosed: Bool
    }
    private struct Refused: Encodable {
        let source: AgentSource
        let refusal: Refusal
    }
    private struct FactNote: Encodable {
        let id: String
        let fact: Fact
    }
    private struct Fault: Encodable {
        let id: String
        let fault: String?
        let detail: String?
    }

    private struct Notes: Encodable {
        var labels: [Line<ID>] = SupervisorLogFixtureTests.ids.map {
            Line(input: ID(id: $0), line: Rules.label(sessionID: $0))
        }
        var withheld: [Line<Withheld>] = {
            var list: [Line<Withheld>] = []
            let cases: [(String?, RowChange.Withholding?)] = [
                ("announcedItself", .announcedItself), ("endedWithoutWorking", .endedWithoutWorking),
                ("endedAfterItsRowWasDismissed", .endedAfterItsRowWasDismissed), (nil, nil),
            ]
            for (source, label) in [(AgentSource.claude, "9f2c"), (.codex, "019a"), (.claude, "")] {
                for (name, withholding) in cases {
                    let event = EventEnvelope(
                        source: source, sessionID: label, observedAt: .now, kind: .sessionStarted)
                    list.append(
                        Line(
                            input: Withheld(source: source, sessionLabel: label, withheld: name),
                            line: Rules.withheldNote(for: event, withheld: withholding)))
                }
            }
            return list
        }()
        var continued: [Line<Continued>] = [(false, false), (true, false), (false, true), (true, true)].map {
            Line(
                input: Continued(id: "claude:9f2c", inBackground: $0, foldedOwnRow: $1),
                line: Rules.continuedNote(for: snapshot("claude:9f2c"), inBackground: $0, foldedOwnRow: $1))
        }
        var releases: [Line<Release>] = [(0, false), (1, false), (2, false), (5, false), (0, true), (1, true)].map {
            Line(
                input: Release(id: "codex:019a", copyCount: $0, rowWasClosed: $1),
                line: Rules.releaseNote(for: snapshot("codex:019a"), copyCount: $0, rowWasClosed: $1))
        }
        var unnamedCopies: [Line<ID>] = ["claude:9f2c", "codex:019a"].map {
            Line(input: ID(id: $0), line: Rules.unnamedCopyNote(for: snapshot($0)))
        }
        var terminalsClosed: [Line<ID>] = ["claude:9f2c"].map {
            Line(input: ID(id: $0), line: Rules.terminalClosedNote(for: snapshot($0)))
        }
        var viewersGone: [Line<ID>] = ["claude:9f2c"].map {
            Line(input: ID(id: $0), line: Rules.viewerGoneNote(for: snapshot($0)))
        }
        var viewersFound: [Line<ID>] = ["claude:9f2c"].map {
            Line(input: ID(id: $0), line: Rules.viewerFoundNote(for: snapshot($0)))
        }
        var refused: [Line<Refused>] = SupervisorLogFixtureTests.refusals.flatMap { refusal in
            [AgentSource.claude, .codex].map {
                Line(
                    input: Refused(source: $0, refusal: refusal),
                    line: Rules.refusedNote(source: $0, error: refusal.error))
            }
        }
        var transcriptFacts: [Line<FactNote>] = SupervisorLogFixtureTests.facts.map {
            Line(
                input: FactNote(id: "codex:019a", fact: $0),
                line: Rules.transcriptFactNote(for: snapshot("codex:019a"), fact: $0.value))
        }
        var refusedFacts: [Line<FactNote>] = SupervisorLogFixtureTests.facts.map {
            Line(
                input: FactNote(id: "codex:gone", fact: $0),
                line: Rules.refusedFactNote(sessionID: "codex:gone", fact: $0.value))
        }
        var faults: [Line<Fault>] = {
            var list: [Line<Fault>] = []
            for fault in [nil] + SupervisorLogFixtureTests.faults.map(Optional.some) {
                for detail in [nil, "", "read · step"] as [String?] {
                    list.append(
                        Line(
                            input: Fault(id: "claude:9f2c", fault: fault.map { "\($0)" }, detail: detail),
                            line: Rules.faultNote(for: snapshot("claude:9f2c"), fault: fault, detail: detail)))
                }
            }
            return list
        }()
    }

    // MARK: -

}
