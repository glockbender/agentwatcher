import CryptoKit
import Foundation

public enum JSONValue: Codable, Equatable, Sendable {
    case object([String: JSONValue])
    case array([JSONValue])
    case string(String)
    case number(Double)
    case bool(Bool)
    case null

    public init(from decoder: Decoder) throws {
        let container = try decoder.singleValueContainer()

        if container.decodeNil() {
            self = .null
        } else if let value = try? container.decode(Bool.self) {
            self = .bool(value)
        } else if let value = try? container.decode(Double.self) {
            self = .number(value)
        } else if let value = try? container.decode(String.self) {
            self = .string(value)
        } else if let value = try? container.decode([String: JSONValue].self) {
            self = .object(value)
        } else {
            self = .array(try container.decode([JSONValue].self))
        }
    }

    public func encode(to encoder: Encoder) throws {
        var container = encoder.singleValueContainer()

        switch self {
        case let .object(value):
            try container.encode(value)
        case let .array(value):
            try container.encode(value)
        case let .string(value):
            try container.encode(value)
        case let .number(value):
            try container.encode(value)
        case let .bool(value):
            try container.encode(value)
        case .null:
            try container.encodeNil()
        }
    }
}

public enum HookCaptureError: Error, Equatable, Sendable {
    case expectedJSONObject
    case unsupportedDeclaredEvent
}

/// What this side needs of the redaction. The redaction itself is the core's (`capture`): the
/// sender applies it to a payload, and the app asks the core to apply it again to what arrives on
/// the socket.
public enum HookCaptureRedactor {
    /// The most a hook payload may be. Enforced by the two places that actually read bytes —
    /// the sender, off standard input, and the listener, off the socket — rather than here,
    /// which never sees any.
    public static let maximumInputByteCount = 1_048_576

    /// The label the app ends up knowing a raw identifier by.
    ///
    /// Hashed twice, and that is not an accident to be tidied away. The hook process redacts
    /// an identifier before it crosses the socket, and the app redacts whatever arrives all
    /// over again, because anything on this machine can connect to that socket and the sender
    /// is not trusted to have done its job. So `toolu_01…` reaches a snapshot as
    /// `hash(hash(toolu_01…))`.
    ///
    /// Anything that reads a raw identifier from somewhere other than the socket — the
    /// session transcript — has to arrive at exactly that string or it can correlate nothing.
    /// `HookCaptureRedactorTests` pins the two paths together, because if they drift apart the
    /// symptom is a reader that silently finds nothing rather than an error.
    public static func label(forRawIdentifier value: String) -> String {
        labelOnTheSocket(forRawIdentifier: labelOnTheSocket(forRawIdentifier: value))
    }

    /// The same identifier hashed once, as the sender puts it on the socket.
    static func labelOnTheSocket(forRawIdentifier value: String) -> String {
        let input = Data("agent-watch-hook-capture-v1:\(value)".utf8)
        let digest = SHA256.hash(data: input)
        return "id_" + digest.prefix(8).map { String(format: "%02x", $0) }.joined()
    }
}
