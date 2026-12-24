import CAgentWatchCore
import Foundation
import os

/// The shared core in Rust, called inside this process through `native/core-ffi`.
public enum RustCore {
    public enum Failure: Error, Equatable {
        /// The core read the question and gave no answer: not a request, or an op it refused.
        case refused
        /// The core panicked. Caught on the Rust side: unwinding into Swift is undefined.
        case panicked
        case badArgument
        case unknown(Int32)
    }

    /// The request in `message`, written back as the core writes a request: its JSON, then a
    /// line feed.
    public static func normalizedRequest(_ message: Data) throws(Failure) -> Data {
        var out = AWBytes(ptr: nil, len: 0, cap: 0)
        let status = message.withUnsafeBytes { raw in
            aw_request_normalize(raw.bindMemory(to: UInt8.self).baseAddress, raw.count, &out)
        }
        return try bytes(status, out)
    }

    /// The result of one question that needs no state, or `nil` when the call failed; the debug
    /// build stops on that, because it means the two sides disagree about a form.
    ///
    /// With `bytes`, the question is about bytes the caller read (`engine_bridge::query_about`
    /// in the core), which travel beside it as they are; without, it is a rule asked through
    /// JSON alone (`engine_bridge::query`). A failure names the question's type and nothing
    /// in it: a question about a transcript carries what a person wrote.
    static func ask<Result: Decodable>(
        _ question: some Encodable,
        about bytes: Data? = nil,
        answering: Result.Type
    ) -> Result? {
        do {
            let message = try JSONEncoder().encode(question)
            var out = AWBytes(ptr: nil, len: 0, cap: 0)
            let status = message.withUnsafeBytes { raw in
                let question = raw.bindMemory(to: UInt8.self).baseAddress
                guard let bytes else {
                    return aw_core_call(question, raw.count, &out)
                }
                return bytes.withUnsafeBytes { payload in
                    aw_core_read(
                        question, raw.count, payload.bindMemory(to: UInt8.self).baseAddress, payload.count, &out)
                }
            }
            return try JSONDecoder().decode(Answer<Result>.self, from: self.bytes(status, out)).result
        } catch {
            refused(type(of: question), error)
            return nil
        }
    }

    /// The result of a question made only of names this app and the core both hold: words, titles,
    /// what is built in. Nothing from outside is in it, so a refusal means that the two halves of
    /// one build do not fit together, and the app stops (ADR-0071).
    static func require<Result: Decodable>(_ question: some Encodable, answering: Result.Type) -> Result {
        guard let result = ask(question, answering: answering) else {
            fatalError("The core has no answer to \(type(of: question))")
        }
        return result
    }

    /// Reports a question the core did not answer. A release build has nothing else to say it:
    /// the caller then does nothing, or shows what it was given (ADR-0071). Only the question's type is named; the
    /// error stays private in the log, because a question about a transcript carries what a
    /// person wrote. Each type once a launch: an engine that refuses everything would otherwise
    /// write a line for every hook.
    static func refused(_ question: Any.Type, _ error: any Error) {
        let name = String(describing: question)
        if reported.withLock({ $0.insert(name).inserted }) {
            log.error("The core refused a \(name, privacy: .public): \(String(describing: error), privacy: .private)")
        }
        assertionFailure("The core refused a \(question): \(error)")
    }

    private static let log = Logger(
        subsystem: Bundle.main.bundleIdentifier ?? "com.glockbender.agentwatch", category: "core")
    private static let reported = OSAllocatedUnfairLock(initialState: Set<String>())

    /// The bytes a call wrote, released on the Rust side, or the failure its status names.
    static func bytes(_ status: Int32, _ out: AWBytes) throws(Failure) -> Data {
        switch status {
        case AW_OK:
            defer { aw_bytes_free(out) }
            guard let pointer = out.ptr else { return Data() }
            return Data(bytes: pointer, count: out.len)
        case AW_REFUSED: throw .refused
        case AW_PANIC: throw .panicked
        case AW_BAD_ARGUMENT: throw .badArgument
        default: throw .unknown(status)
        }
    }

    private struct Answer<Result: Decodable>: Decodable {
        let result: Result
    }
}
