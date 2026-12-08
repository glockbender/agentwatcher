import AgentWatchCoreBridge
import AgentWatchTestSupport
import Foundation
import XCTest

@testable import AgentWatchCore

final class RateLimitTests: XCTestCase {
    func testRateLimitArrivesAsInactivityThroughBothRedactions() throws {
        let now = Date(timeIntervalSince1970: 1000)
        let captured = try HookCaptureRedactor.redact(
            declaredEvent: "StopFailure",
            payload: .object([
                "session_id": .string("limited-session"),
                "error": .string("rate_limit"),
            ])
        )
        let event = try RustCore.event(
            for:
                HookIngressRequest(source: .claude, declaredEvent: captured.declaredEvent, payload: captured.payload),
            observedAt: now
        )
        var engine = SessionStateEngine()
        let snapshot = try engine.ingest(event)
        XCTAssertEqual(snapshot.phase, .rateLimited)
        XCTAssertTrue(snapshot.hasWorked)
        XCTAssertEqual(snapshot.phase.attention, .quiet)
        XCTAssertEqual(SessionBlock.of(snapshot, now: now), .inactive)
    }

    func testOtherErrorsAndMalformedReasonsRemainFailures() throws {
        for reason: JSONValue in [
            .string("authentication_failed"), .string("server_error"), .string("billing_error"),
            .string("unknown"), .string("You've hit your limit"), .null, .number(429),
            .object(["error": .string("rate_limit")]),
        ] {
            let event = try hook("StopFailure", fields: ["error": reason])
            var engine = SessionStateEngine()
            XCTAssertEqual(try engine.ingest(event).phase, .failed, "\(reason)")
        }
        var engine = SessionStateEngine()
        XCTAssertEqual(try engine.ingest(hook("StopFailure")).phase, .failed)
    }

    func testTelemetryDoesNotClearTheLimitButANewPromptDoes() throws {
        var engine = SessionStateEngine()
        _ = try engine.ingest(hook("UserPromptSubmit"))
        let limited = try engine.ingest(hook("StopFailure", fields: ["error": .string("rate_limit")], seconds: 1))
        let updated = engine.applySignals(.init(contextInputTokens: 42_000), toSessionWithID: limited.id)
        XCTAssertEqual(updated?.phase, .rateLimited)
        let resumed = try engine.ingest(hook("UserPromptSubmit", seconds: 3))
        XCTAssertEqual(resumed.phase, .executing)
        XCTAssertEqual(SessionBlock.of(resumed, now: resumed.lastObservedAt), .active)
    }

    func testLimitClearsTheMainDialogAndSessionCanClose() throws {
        var engine = SessionStateEngine()
        _ = try engine.ingest(hook("PermissionRequest"))
        let limited = try engine.ingest(hook("StopFailure", fields: ["error": .string("rate_limit")], seconds: 1))
        XCTAssertEqual(limited.phase, .rateLimited)
        XCTAssertTrue(limited.unansweredDialogs.isEmpty)
        let closed = try engine.ingest(hook("SessionEnd", seconds: 2))
        XCTAssertEqual(closed.phase, .sessionClosed)
        let late = try engine.ingest(hook("StopFailure", fields: ["error": .string("rate_limit")], seconds: 3))
        XCTAssertEqual(late.phase, .sessionClosed)
    }

    func testLimitDoesNotBecomeStaleWhileWaiting() throws {
        var engine = SessionStateEngine()
        let limited = try engine.ingest(hook("StopFailure", fields: ["error": .string("rate_limit")]))
        XCTAssertEqual(SessionFreshnessEvaluator.evaluate(limited, now: limited.lastObservedAt + 3600), .current)
        XCTAssertTrue(SessionSilence.isExpected(limited))
        XCTAssertEqual(
            SessionAttentionCounts(sessions: [limited]),
            SessionAttentionCounts(needsPerson: 0, working: 0, done: 0, quiet: 1))
    }

    /// The endings that clear a limit are the core's `reducer` cases; what is left here is the
    /// memory file, which this side still writes.
    func testAnotherEndingOrLossOfStateClearsTheLimitInWhatIsRemembered() {
        let now = Date(timeIntervalSince1970: 1000)
        var limited = testSession(phase: .rateLimited, lastObservedAt: now + 1)
        limited.rateLimitReachedAt = now + 1
        let remembered = SessionHistory.remembered(limited)
        XCTAssertNil(remembered.rateLimitReachedAt)
        XCTAssertEqual(remembered.phase, .disconnected)
    }

    private func hook(
        _ name: String, fields: [String: JSONValue] = [:], seconds: TimeInterval = 0
    ) throws -> EventEnvelope {
        var payload = fields
        payload["session_id"] = .string("limited-session")
        let captured = try HookCaptureRedactor.redact(declaredEvent: name, payload: .object(payload))
        return try RustCore.event(
            for:
                HookIngressRequest(source: .claude, declaredEvent: captured.declaredEvent, payload: captured.payload),
            observedAt: Date(timeIntervalSince1970: 1000 + seconds)
        )
    }

}
