import AgentWatchCore
import Foundation

/// Claude's plan limits as Claude Code keeps them, what it answers when asked for them, and when
/// the app may start it to ask, by the core (`claude_usage`). The policy's two facts — when it last tried and
/// whether it stopped — go with each question: the core keeps nothing between them.
public enum ClaudeUsageCore {
    /// What one reading of a `.claude.json` brought.
    public struct ConfigFile: Decodable, Sendable {
        /// `nil` when the file holds none the app can trust.
        public let limits: AgentUsageLimits?
        /// Whether the file is worth reading again only once it changes. One caught in the middle
        /// of a write is not whole.
        public let isWhole: Bool
    }

    public static func configFile(_ data: Data, now: Date) -> ConfigFile? {
        RustCore.ask(Reading(now: now), about: data, answering: ConfigFile.self)
    }

    /// What Claude Code is started with to be asked, and how many seconds a run may take.
    public struct Probe: Decodable, Sendable {
        public let arguments: [String]
        public let timeout: TimeInterval
    }

    public static let probe = RustCore.require(Asking(rule: Plain(rule: "probe")), answering: Probe.self)

    /// The request for the plan's usage, as the one line written to Claude Code's standard input.
    public static func request(id: String) -> Data {
        Data(RustCore.require(Asking(rule: Request(id: id)), answering: String.self).utf8)
    }

    /// The reply to the request named `requestID`, from one line of Claude Code's output.
    /// `now` is when it arrived.
    public static func reply(in line: Data, requestID: String, now: Date) -> ClaudeUsageReply {
        guard
            let answer = RustCore.ask(ReplyReading(id: requestID, now: now), about: line, answering: ReplyAnswer.self),
            answer.kind != "unrecognised"
        else { return .unrecognised }
        if let limits = answer.limits { return .limits(limits) }
        return answer.endsAsking ? .endsAsking : .notThisTime
    }

    private struct Asking<Rule: Encodable>: Encodable {
        let op = "claudeUsageRule"
        let rule: Rule
    }

    private struct Plain: Encodable {
        let rule: String
    }

    private struct Request: Encodable {
        let rule = "request"
        let id: String
    }

    private struct ReplyReading: Encodable {
        let op = "readClaudeUsageReply"
        let id: String
        let now: Date
    }

    private struct ReplyAnswer: Decodable {
        let kind: String
        let limits: AgentUsageLimits?
        let endsAsking: Bool
    }

    /// `nil` when the core gave no answer.
    public static func shouldProbe(
        _ policy: ClaudeUsageProbePolicy, now: Date, knownLimitsObservedAt: Date?, claudeIsWorking: Bool
    ) -> Bool? {
        RustCore.ask(
            Asking(
                rule: Rule(
                    now: now, knownLimitsObservedAt: knownLimitsObservedAt, claudeIsWorking: claudeIsWorking,
                    lastAttemptAt: policy.lastAttemptAt, stopped: policy.stopped)),
            answering: Bool.self)
    }

    private struct Reading: Encodable {
        let op = "readClaudeUsage"
        let now: Date
    }

    private struct Rule: Encodable {
        let rule = "shouldProbe"
        let now: Date
        let knownLimitsObservedAt: Date?
        let claudeIsWorking: Bool
        let lastAttemptAt: Date?
        let stopped: Bool

        private enum CodingKeys: String, CodingKey {
            case rule, now, knownLimitsObservedAt, claudeIsWorking, lastAttemptAt, stopped
        }

        func encode(to encoder: any Encoder) throws {
            var container = encoder.container(keyedBy: CodingKeys.self)
            try container.encode(rule, forKey: .rule)
            try container.encode(now, forKey: .now)
            // `null`, not a missing key: the core reads both as "never".
            try container.encode(knownLimitsObservedAt, forKey: .knownLimitsObservedAt)
            try container.encode(claudeIsWorking, forKey: .claudeIsWorking)
            try container.encode(lastAttemptAt, forKey: .lastAttemptAt)
            try container.encode(stopped, forKey: .stopped)
        }
    }
}
