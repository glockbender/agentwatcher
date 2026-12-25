import AgentWatchCore
import Foundation

/// The rules about a background session's door and window, asked of the core
/// (`background_session`): which job a click attaches to, what is typed to show it, and which
/// terminal shows it already. Claude Code's records go over as their text.
public enum BackgroundSessionCore {
    public enum Job: Decodable, Equatable, Sendable {
        case job(String)
        /// Why there is none, in the event log's words.
        case missing(String)

        private enum Keys: String, CodingKey { case job, missing }

        public init(from decoder: any Decoder) throws {
            let container = try decoder.container(keyedBy: Keys.self)
            if let job = try container.decodeIfPresent(String.self, forKey: .job) {
                self = .job(job)
            } else {
                self = .missing(try container.decode(String.self, forKey: .missing))
            }
        }
    }

    /// What shows a job: `words` after `claude`, `attach` the command with no folder named, and
    /// `line` the one to type, which names the job's folder when it is not the default one.
    public struct AttachLine: Decodable, Equatable, Sendable {
        public let words: [String]
        public let attach: String
        public let line: String
    }

    /// The job to attach to, by the record of the session's process.
    public static func jobToAttach(processID: Int32?, record: String?) -> Job? {
        ask(.jobToAttach(processID: processID, record: record), Job.self)
    }

    /// `nil` when the job's identifier or the folder's path is not one that may be typed.
    /// - Parameter folder: the Claude folder the job is recorded in, `nil` for the default one.
    public static func attachLine(job: String, folder: String?) -> AttachLine? {
        ask(.attachLine(job: job, folder: folder), AttachLine?.self) ?? nil
    }

    /// Whether some terminal shows a job.
    public enum Viewing: Equatable, Sendable {
        case shown(by: Int32)
        case byNobody

        public var processID: Int32? {
            switch self {
            case .shown(let processID): processID
            case .byNobody: nil
            }
        }
    }

    /// The terminal process that shows the job `record` names, among `records`. The core names the
    /// processes whose start it needs, and each is asked for once. `nil` is no answer.
    public static func viewer(
        ofRecord record: String?, among records: [String], runningOtherRows: [Int32],
        startedAt: (Int32) -> Date?
    ) -> Viewing? {
        var started: [Started] = []
        // Each round names processes not asked about before, and there is one to a record at most.
        for _ in 0...records.count {
            let question = Rule.viewer(
                record: record, records: records, runningOtherRows: runningOtherRows, started: started)
            guard let answer = ask(question, Viewer.self) else { return nil }
            guard let needs = answer.needs, !needs.isEmpty else {
                return answer.viewer.map(Viewing.shown(by:)) ?? .byNobody
            }
            started += needs.map { Started(processID: $0, at: startedAt($0)) }
        }
        return nil
    }

    private struct Viewer: Decodable {
        let needs: [Int32]?
        let viewer: Int32?
    }

    private struct Started: Encodable {
        let processID: Int32
        let at: Date?
    }

    private static func ask<Result: Decodable>(_ rule: Rule, _ answer: Result.Type) -> Result? {
        RustCore.ask(Envelope(rule: rule), answering: answer)
    }

    private struct Envelope: Encodable {
        let op = "backgroundSessionRule"
        let rule: Rule
    }

    private enum Rule: Encodable {
        case jobToAttach(processID: Int32?, record: String?)
        case attachLine(job: String, folder: String?)
        case viewer(record: String?, records: [String], runningOtherRows: [Int32], started: [Started])

        private enum Keys: String, CodingKey {
            case rule, processID, record, job, folder, records, runningOtherRows, started
        }

        func encode(to encoder: any Encoder) throws {
            var container = encoder.container(keyedBy: Keys.self)
            switch self {
            case let .jobToAttach(processID, record):
                try container.encode("jobToAttach", forKey: .rule)
                try container.encode(processID, forKey: .processID)
                try container.encode(record, forKey: .record)
            case let .attachLine(job, folder):
                try container.encode("attachLine", forKey: .rule)
                try container.encode(job, forKey: .job)
                try container.encode(folder, forKey: .folder)
            case let .viewer(record, records, runningOtherRows, started):
                try container.encode("viewer", forKey: .rule)
                try container.encode(record, forKey: .record)
                try container.encode(records, forKey: .records)
                try container.encode(runningOtherRows, forKey: .runningOtherRows)
                try container.encode(started, forKey: .started)
            }
        }
    }
}
