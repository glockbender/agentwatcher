import AgentWatchCore
import Foundation

/// Claude's plan limits as Claude Code keeps them, and when the app may start it to ask for
/// them, asked of the core (`claude_usage`). The policy's two facts — when it last tried and
/// whether it stopped — go with each question: the core keeps nothing between them.
public enum ClaudeUsageCore {
    /// The limits in a `.claude.json`. The outer `nil` is no answer, or bytes the core does not
    /// read as JSON — Foundation reads nesting deeper than the core does, so the caller asks it;
    /// the inner, a file that holds none the app can trust.
    public static func limits(inConfigFile data: Data, now: Date) -> AgentUsageLimits?? {
        guard let answer = RustCore.ask(Reading(now: now), about: data, answering: ReadingAnswer.self),
            answer.notJson != true
        else {
            return nil
        }
        return .some(answer.limits)
    }

    private struct ReadingAnswer: Decodable {
        let limits: AgentUsageLimits?
        let notJson: Bool?
    }

    public static func shouldProbe(
        _ policy: ClaudeUsageProbePolicy, now: Date, knownLimitsObservedAt: Date?, claudeIsWorking: Bool
    ) -> Bool? {
        RustCore.ask(
            Envelope(
                rule: Rule(
                    now: now, knownLimitsObservedAt: knownLimitsObservedAt, claudeIsWorking: claudeIsWorking,
                    lastAttemptAt: policy.lastAttemptAt, stopped: policy.stopped)),
            answering: Bool.self)
    }

    private struct Reading: Encodable {
        let op = "readClaudeUsage"
        let now: Date
    }

    private struct Envelope: Encodable {
        let op = "claudeUsageRule"
        let rule: Rule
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
