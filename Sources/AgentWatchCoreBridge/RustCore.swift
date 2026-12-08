import CAgentWatchCore
import Foundation

/// The shared core in Rust, called inside this process through `native/core-ffi`.
public enum RustCore {
    public enum Failure: Error, Equatable {
        case notARequest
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

    /// The result of one question that needs no state (`engine_bridge::query` in the core), or
    /// `nil` when the call failed; the debug build stops on that, because it means the two
    /// sides disagree about a form.
    static func ask<Result: Decodable>(_ question: some Encodable, answering: Result.Type) -> Result? {
        do {
            let message = try JSONEncoder().encode(question)
            var out = AWBytes(ptr: nil, len: 0, cap: 0)
            let status = message.withUnsafeBytes { raw in
                aw_core_call(raw.bindMemory(to: UInt8.self).baseAddress, raw.count, &out)
            }
            return try JSONDecoder().decode(Answer<Result>.self, from: bytes(status, out)).result
        } catch {
            assertionFailure("The core refused \(question): \(error)")
            return nil
        }
    }

    /// The bytes a call wrote, released on the Rust side, or the failure its status names.
    static func bytes(_ status: Int32, _ out: AWBytes) throws(Failure) -> Data {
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

    private struct Answer<Result: Decodable>: Decodable {
        let result: Result
    }
}
