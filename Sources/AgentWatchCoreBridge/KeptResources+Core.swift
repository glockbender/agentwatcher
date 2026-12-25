import AgentWatchCore
import Foundation

/// Each session's peak memory and processor time, kept by the Rust core
/// (`native/core/src/resource_history.rs`), and when they go to disk. Reading and writing
/// `session-resources.json` stay with the caller.
///
/// A call that fails changes nothing and answers with nothing to write; the debug build stops on
/// it. Not `Sendable`: a copy of this value asks the same memory as the original.
public struct KeptResources {
    private let engine = Engine()
    /// Whether an open session was measured, so that its end has to be told: until then a change
    /// of the open sessions writes nothing.
    public private(set) var awaitsAnEnd = false

    /// Goes on from what `file` held; bytes that are not the file are no records. `nil` when the
    /// core did not read them.
    public init?(file: Data) {
        guard
            engine.ask(Call(call: "start", file: String(decoding: file, as: UTF8.self)), answering: Answer.self) != nil
        else { return nil }
    }

    /// Nothing kept yet.
    public init() {}

    public mutating func add(_ report: ResourceReport) {
        guard let basis = report.basis else {
            return
        }
        _ = run(Call(call: "add", report: basis))
    }

    /// The file's text when a measured session has ended, by closing or by its row leaving the
    /// list.
    public mutating func openSessionsChanged(_ open: Set<String>) -> String? {
        run(Call(call: "openSessionsChanged", open: open))
    }

    /// The file's text with every record there is.
    public mutating func save() -> String? {
        run(Call(call: "save"))
    }

    private mutating func run(_ call: Call) -> String? {
        guard let answer = engine.ask(call, answering: Answer.self) else {
            return nil
        }
        awaitsAnEnd = answer.awaitsAnEnd
        return answer.file
    }

    private struct Call: Encodable {
        let op = "resourceHistory"
        let call: String
        var file: String?
        var report: String?
        var open: Set<String>?
    }

    private struct Answer: Decodable {
        let file: String?
        let awaitsAnEnd: Bool
    }
}
