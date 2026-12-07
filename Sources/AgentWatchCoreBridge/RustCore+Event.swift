import AgentWatchCore
import CAgentWatchCore
import Foundation

extension RustCore {
    /// The event a request off the socket reports, read by the core as the app reads every
    /// hook: the schema version checked, the payload redacted again, the text beside it
    /// sanitised.
    ///
    /// Throws the errors the Swift normalizer threw before it moved to Rust —
    /// `HookIngressError`, `HookCaptureError`, `EventNormalizationError` — so whoever reports a
    /// refusal words it as before; a call that did not get as far throws `Failure`.
    public static func event(for request: HookIngressRequest, observedAt: Date) throws -> EventEnvelope {
        try event(from: request, observedAt: observedAt, call: aw_request_to_event)
    }

    /// The event a payload reports, taken as it stands: no schema check, no redaction, no
    /// sanitising — what the normalizer alone makes of it. For tests that pin the normalizer
    /// down with payloads they wrote themselves.
    public static func event(
        source: AgentSource,
        declaredEvent: String,
        payload: JSONValue,
        observedAt: Date,
        agentProcessID: Int32? = nil,
        clientKind: SessionClientKind? = nil,
        description: SessionDescription? = nil,
        toolRunsInBackground: Bool? = nil,
        backgroundWork: [BackgroundWorkKind]? = nil
    ) throws -> EventEnvelope {
        let request = HookIngressRequest(
            source: source, declaredEvent: declaredEvent, payload: payload, agentProcessID: agentProcessID,
            clientKind: clientKind, description: description, toolRunsInBackground: toolRunsInBackground,
            backgroundWork: backgroundWork)
        return try event(from: request, observedAt: observedAt, call: aw_payload_to_event)
    }

    private typealias Call = (UnsafePointer<UInt8>?, Int, UnsafeMutablePointer<AWBytes>?) -> Int32

    private static func event(from request: HookIngressRequest, observedAt: Date, call: Call) throws
        -> EventEnvelope
    {
        let message = try JSONEncoder().encode(request)
        let answer = try JSONDecoder().decode(Answer.self, from: bytes(of: message, call: call))
        if let refused = answer.refused { throw refused.error }
        guard let fields = answer.event else { throw Failure.unknown(AW_OK) }
        return fields.envelope(observedAt: observedAt)
    }

    private static func bytes(of message: Data, call: Call) throws(Failure) -> Data {
        var out = AWBytes(ptr: nil, len: 0, cap: 0)
        let status = message.withUnsafeBytes { raw in
            call(raw.bindMemory(to: UInt8.self).baseAddress, raw.count, &out)
        }
        switch status {
        case AW_OK:
            defer { aw_bytes_free(out) }
            guard let pointer = out.ptr else { return Data() }
            return Data(bytes: pointer, count: out.len)
        case AW_NOT_A_REQUEST: throw .notARequest
        case AW_PANIC: throw .panicked
        case AW_BAD_ARGUMENT: throw .badArgument
        default: throw .unknown(status)
        }
    }

    /// `{"event": …}` or `{"refused": …}`, as `native/core-ffi/src/event.rs` writes it.
    private struct Answer: Decodable {
        let event: EventFields?
        let refused: Refusal?
    }

    /// `EventEnvelope` without the time it was heard: the core only carries that through, and
    /// the app keeps its own reading of the clock rather than one rounded to nanoseconds.
    private struct EventFields: Decodable {
        let schemaVersion: Int
        let source: AgentSource
        let sessionID: String
        let description: SessionDescription?
        let activityID: String?
        let kind: EventKind
        let mode: SessionMode?
        let activityKind: ActivityKind?
        let activityOutlivesTurn: Bool
        let activityOutlivesItsCall: Bool
        let userInputRequestKind: UserInputRequestKind?
        let agentID: String?
        let agentProcessID: Int32?
        let clientKind: SessionClientKind?
        let forkedFromSessionID: String?
        let startedAsCopy: Bool
        let backgroundWork: [BackgroundWorkKind]?

        func envelope(observedAt: Date) -> EventEnvelope {
            EventEnvelope(
                schemaVersion: schemaVersion, source: source, sessionID: sessionID, description: description,
                activityID: activityID, observedAt: observedAt, kind: kind, mode: mode, activityKind: activityKind,
                activityOutlivesTurn: activityOutlivesTurn, activityOutlivesItsCall: activityOutlivesItsCall,
                userInputRequestKind: userInputRequestKind, agentID: agentID, agentProcessID: agentProcessID,
                clientKind: clientKind, forkedFromSessionID: forkedFromSessionID, startedAsCopy: startedAsCopy,
                backgroundWork: backgroundWork)
        }
    }

    private struct Refusal: Decodable {
        let kind: String
        let version: Int?
        let source: AgentSource?
        let name: String?

        var error: Error {
            switch kind {
            case "unsupportedSchemaVersion": HookIngressError.unsupportedSchemaVersion(version ?? 0)
            case "expectedJSONObject": HookCaptureError.expectedJSONObject
            case "unsupportedDeclaredEvent": HookCaptureError.unsupportedDeclaredEvent
            case "unsupportedEvent":
                source.map { EventNormalizationError.unsupportedEvent(source: $0, name: name ?? "") }
                    ?? Failure.unknown(AW_OK)
            case "missingSessionID": EventNormalizationError.missingSessionID
            case "missingActivityID": EventNormalizationError.missingActivityID
            default: Failure.unknown(AW_OK)
            }
        }
    }
}
