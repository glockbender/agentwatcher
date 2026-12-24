import AgentWatchCoreBridge
import Foundation
import XCTest

@testable import AgentWatchCore

/// The label this side spells for an identifier it reads off disk, held to the one the core gives
/// the same identifier off the socket. The redaction itself is the core's
/// (`native/core/tests/capture.rs`).
final class HookCaptureRedactorTests: XCTestCase {
    /// Pins the two ways an identifier can reach a snapshot to the same string.
    ///
    /// One way is the socket: the hook process redacts, the app redacts again because it does
    /// not trust whatever connected to it. The other is `label(forRawIdentifier:)`, used by
    /// anything reading a raw identifier off disk. When the two differ, a correlation made from
    /// a transcript finds nothing, which reads like a broken transcript.
    func testAnIdentifierOffDiskLandsOnTheSameLabelAsOneOffTheSocket() throws {
        let raw = "toolu_01CePmLevgH5XrWyBCgawVe9"

        let fromTheSocket = try event(
            "PostToolUse",
            ["session_id": onTheSocket("s"), "tool_use_id": onTheSocket(raw), "tool_name": .string("Bash")])

        XCTAssertEqual(
            fromTheSocket.activityID, HookCaptureRedactor.label(forRawIdentifier: raw),
            "a transcript reader could correlate nothing if these two drifted apart")
    }

    /// The original a fork was copied from has to land on the very label its own row already
    /// carries, or the two can never be matched. Both keys hold a session identifier, so both
    /// go the same way.
    func testTheSessionAForkContinuesIsLabelledLikeAnySessionIdentifier() throws {
        let original = "ab007d7a-9ae2-4888-8b57-2920b3cc1bb9"

        let fork = try event(
            "SessionStart",
            [
                "session_id": onTheSocket("b95a16c1-8449-41f9-8487-5b3e0ad5e052"),
                "forked_from_session_id": onTheSocket(original), "source": .string("fork"),
            ])

        XCTAssertEqual(fork.forkedFromSessionID, HookCaptureRedactor.label(forRawIdentifier: original))
    }

    private func onTheSocket(_ raw: String) -> JSONValue {
        .string(HookCaptureRedactor.labelOnTheSocket(forRawIdentifier: raw))
    }

    private func event(_ name: String, _ payload: [String: JSONValue]) throws -> EventEnvelope {
        try RustCore.event(
            for: HookIngressRequest(source: .claude, declaredEvent: name, payload: .object(payload)),
            observedAt: Date(timeIntervalSince1970: 0))
    }
}
