import AgentWatchCoreBridge
import Foundation
import XCTest

@testable import AgentWatchCore

final class TranscriptLifecycleProvenanceTests: XCTestCase {
    private let now = Date(timeIntervalSince1970: 10_000)
    private let marker = "[Request interrupted by user]"
    private let notification =
        "<task-notification>\n<task-id>task-1</task-id>\n<tool-use-id>call-1</tool-use-id>\n<status>completed</status>\n</task-notification>"

    func testAssistantExplanationsAndUserQuotationsNeverBecomeLifecycleFacts() throws {
        for role in ["assistant", "user"] {
            for text in [marker, marker + " is the diagnostic string.", "Quoted: " + marker, notification] {
                let facts = try read(role: role, content: [["type": "text", "text": text]])
                XCTAssertTrue(facts.isEmpty, "\(role): \(text)")
                XCTAssertTrue(try read(role: role, content: text).isEmpty)
            }
        }
    }

    /// Claude Code writes a launch in the background into the result of the call, with the
    /// identifier the subagent's own hooks carry. A subagent the turn waits for has no `isAsync`,
    /// and one that a subagent launched is not the session's. Measured on Claude Code 2.1.354.
    func testALaunchInTheBackgroundNamesTheSubagentItsHooksName() throws {
        func result(_ metadata: [String: Any]) throws -> [TranscriptFact] {
            try read(
                role: "user", content: [["type": "tool_result", "tool_use_id": "call-1", "content": "launched"]],
                metadata: metadata)
        }
        let returned = TranscriptFact.callReturned(
            activityID: HookCaptureRedactor.label(forRawIdentifier: "call-1"), at: now)
        let launch: [String: Any] = ["isAsync": true, "status": "async_launched", "agentId": "agent-1"]

        // The second is a finished subagent sent a message: it starts again in the background.
        for launched in [launch, ["success": true, "resumedAgentId": "agent-1"]] {
            XCTAssertEqual(
                try result(["toolUseResult": launched]),
                [
                    returned,
                    .callStarted(
                        activityID: HookCaptureRedactor.label(forRawIdentifier: "agent-1"), kind: .subagent, at: now),
                ], "\(launched)")
        }
        let others: [[String: Any]] = [
            ["toolUseResult": launch, "isSidechain": true],
            ["toolUseResult": ["agentId": "agent-1", "status": "completed"]],
            ["toolUseResult": ["isAsync": true, "agentId": ""]],
            ["toolUseResult": ["resumedAgentId": "agent-1"], "isSidechain": true],
            ["toolUseResult": "launched"],
        ]
        for metadata in others {
            XCTAssertEqual(try result(metadata), [returned], "\(metadata)")
        }
    }

    func testAnInterruptionRequiresTheExactServiceRecord() throws {
        for text in [marker, "[Request interrupted by user for tool use]"] {
            XCTAssertEqual(
                try read(
                    role: "user", content: [["type": "text", "text": text]],
                    metadata: ["interruptedMessageId": "message-1"]),
                [.turnInterrupted(at: now)]
            )
        }
        for text in [marker + " quoted", "> " + marker, "[Request interrupted by user unexpectedly]"] {
            XCTAssertTrue(
                try read(
                    role: "user", content: [["type": "text", "text": text]],
                    metadata: ["interruptedMessageId": "message-1"]
                ).isEmpty)
        }
        XCTAssertTrue(
            try read(
                role: "assistant", content: [["type": "text", "text": marker]],
                metadata: ["interruptedMessageId": "message-1"]
            ).isEmpty)
        XCTAssertTrue(
            try read(
                role: "user", content: [["type": "text", "text": marker], ["type": "text", "text": "Explanation"]],
                metadata: ["interruptedMessageId": "message-1"]
            ).isEmpty)
    }

    /// The record of an interruption may name no interrupted message and say only that Claude Code
    /// wrote it: so were all 55 such records of 2.1.334 to 2.1.353 on one Mac, with either marker,
    /// measured on Claude Code 2.1.353.
    func testAHarnessRecordInterruptsTheTurnWithoutNamingAMessage() throws {
        let written = ["rowSource": "harness"]
        for text in [marker, "[Request interrupted by user for tool use]"] {
            XCTAssertEqual(
                try read(role: "user", content: [["type": "text", "text": text]], metadata: written),
                [.turnInterrupted(at: now)], text)
            XCTAssertTrue(
                try read(role: "user", content: [["type": "text", "text": text + " quoted"]], metadata: written)
                    .isEmpty, text)
            for other in [
                ["promptSource": "typed"], ["rowSource": "local", "promptSource": "sdk"], ["rowSource": ""],
            ] {
                XCTAssertTrue(
                    try read(role: "user", content: [["type": "text", "text": text]], metadata: other).isEmpty,
                    "\(other)")
            }
        }
    }

    /// The end of what `notification` names: the call, and the task, which is a subagent's own name.
    private var ended: [TranscriptFact] {
        ["call-1", "task-1"].map {
            .workEnded(activityID: HookCaptureRedactor.label(forRawIdentifier: $0), at: now)
        }
    }

    /// A task that ends while the agent works is told to the running turn, in an attachment.
    /// Measured on Claude Code 2.1.354.
    func testATaskNotificationHandedToTheRunningTurnEndsTheWorkToo() throws {
        func read(_ prompt: String, from kind: String, isSidechain: Bool = false) throws -> [TranscriptFact] {
            try self.read(record: [
                "type": "attachment", "isSidechain": isSidechain,
                "attachment": ["type": "queued_command", "prompt": prompt, "origin": ["kind": kind]],
            ])
        }
        XCTAssertEqual(try read(notification, from: "task-notification"), ended)
        // Work that did not finish may name no call.
        let stopped = notification.replacingOccurrences(of: "completed", with: "stopped")
            .replacingOccurrences(of: "<tool-use-id>call-1</tool-use-id>\n", with: "")
        XCTAssertFalse(stopped.contains("call-1"))
        XCTAssertEqual(try read(stopped, from: "task-notification"), Array(ended.dropFirst()))
        XCTAssertEqual(try read(notification, from: "human"), [])
        XCTAssertEqual(try read(notification, from: "task-notification", isSidechain: true), [])
        XCTAssertEqual(
            try read(notification.replacingOccurrences(of: "completed", with: "running"), from: "task-notification"),
            [])
    }

    func testOnlyASystemTaskNotificationCanEndBackgroundWork() throws {
        let metadata: [String: Any] = ["promptSource": "system", "origin": ["kind": "task-notification"]]
        XCTAssertEqual(
            try read(role: "user", content: notification, metadata: metadata),
            ended
        )
        XCTAssertTrue(try read(role: "assistant", content: notification, metadata: metadata).isEmpty)
        XCTAssertTrue(try read(role: "user", content: notification, metadata: ["promptSource": "system"]).isEmpty)
        XCTAssertTrue(
            try read(role: "user", content: notification, metadata: ["origin": ["kind": "task-notification"]]).isEmpty)
        XCTAssertTrue(try read(role: "user", content: "Example: " + notification, metadata: metadata).isEmpty)
        XCTAssertTrue(
            try read(
                role: "user", content: notification.replacingOccurrences(of: "completed", with: "running"),
                metadata: metadata
            ).isEmpty)
    }

    func testAnAssistantExplanationLeavesTheLiveSessionWorking() throws {
        var engine = SessionStateEngine()
        let snapshot = try engine.ingest(
            EventEnvelope(source: .claude, sessionID: "session", observedAt: now, kind: .turnStarted))
        for fact in try read(
            role: "assistant", content: [["type": "text", "text": marker + " is the diagnostic string."]])
        {
            engine.apply(fact, toSessionWithID: snapshot.id)
        }
        XCTAssertEqual(engine.snapshots[snapshot.id]?.phase, .executing)
    }

    func testAFailedBackgroundLaunchEndsThroughTheTranscriptWithoutAFailureHook() throws {
        var engine = SessionStateEngine()
        let session = try engine.ingest(
            EventEnvelope(source: .claude, sessionID: "session", observedAt: now, kind: .turnStarted))
        let callID = HookCaptureRedactor.label(forRawIdentifier: "call-1")
        try engine.ingest(
            EventEnvelope(
                source: .claude, sessionID: "session", activityID: callID, observedAt: now, kind: .activityStarted,
                activityKind: .shell, activityOutlivesTurn: true, activityOutlivesItsCall: true))
        let facts = try read(
            role: "user", content: [["type": "tool_result", "tool_use_id": "call-1", "is_error": true]])
        XCTAssertEqual(facts, [.callFailed(activityID: callID, at: now)])
        for fact in facts { engine.apply(fact, toSessionWithID: session.id) }
        let stopped = try engine.ingest(
            EventEnvelope(source: .claude, sessionID: "session", observedAt: now + 1, kind: .turnCompleted))
        XCTAssertTrue(stopped.activities.isEmpty)
        XCTAssertEqual(stopped.phase, .completed)
    }

    private func read(role: String, content: Any, metadata: [String: Any] = [:]) throws -> [TranscriptFact] {
        var record = metadata
        record["type"] = role
        record["message"] = ["role": role, "content": content]
        return try read(record: record)
    }

    private func read(record: [String: Any]) throws -> [TranscriptFact] {
        var bytes = try JSONSerialization.data(withJSONObject: record)
        bytes.append(0x0A)
        return try TranscriptReader.read(increment: bytes, source: .claude, observedAt: now).facts
    }
}
