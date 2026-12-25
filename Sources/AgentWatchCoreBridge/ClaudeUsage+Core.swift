import AgentWatchCore
import Foundation

/// Claude's plan limits as Claude Code keeps them, what it answers when asked for them, and when
/// the app may start it to ask, by the core (`claude_usage`). The policy's two facts — when it last tried and
/// whether it stopped — go with each question: the core keeps nothing between them.
public enum ClaudeUsageCore {
    /// The limits in a `.claude.json`, or `nil` when it holds none the app can trust.
    public static func limits(inConfigFile data: Data, now: Date) -> AgentUsageLimits? {
        RustCore.ask(Reading(now: now), about: data, answering: AgentUsageLimits?.self) ?? nil
    }

    /// The request for the plan's usage, as the one line written to Claude Code's standard input.
    public static func request(id: String) -> Data {
        Data(RustCore.require(Asking(rule: Request(id: id)), answering: String.self).utf8)
    }

    /// The reply to the request named `requestID`, from one line of Claude Code's output.
    /// `now` is when it arrived.
    public static func reply(in line: Data, requestID: String, now: Date) -> ClaudeUsageReply {
        let answer = RustCore.ask(ReplyReading(id: requestID, now: now), about: line, answering: ReplyAnswer.self)
        return switch (answer?.kind, answer?.limits) {
        case (.limits, let limits?): .limits(limits)
        case (.noPlanLimits, _): .noPlanLimits
        case (.refused, _): .refused
        case (.unavailableNow, _): .unavailableNow
        case (.unknownShape, _): .unknownShape
        case (.unrecognised, _), (.limits, nil), (nil, _): .unrecognised
        }
    }

    private struct Asking<Rule: Encodable>: Encodable {
        let op = "claudeUsageRule"
        let rule: Rule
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
        enum Kind: String, Decodable {
            case limits, noPlanLimits, refused, unavailableNow, unknownShape, unrecognised
        }
        let kind: Kind
        let limits: AgentUsageLimits?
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
