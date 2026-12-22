import Foundation

/// Something that happened in a session and that no hook reports.
///
/// Every case here but `turnFailed` was measured on real transcripts before it was written down;
/// the counts are in `docs/transcript-reader.md`.
public enum TranscriptFact: Codable, Equatable, Sendable {
    /// A tool call reported back — where the successful end of a call comes from, since
    /// `PostToolUse` is not registered with either agent.
    ///
    /// Closes an activity under the same rule a hook ending would, which means it does not
    /// close background work: a background shell is answered immediately with a handle while the
    /// command runs on, so treating this as the end would close the work the moment it
    /// started. `workEnded` is the case that closes those.
    case callReturned(activityID: String, at: Date)
    /// The call failed or was refused, so no background work survives its return.
    case callFailed(activityID: String, at: Date)
    /// Work that outlived its own call has actually finished, or was killed.
    ///
    /// The only observation of that moment anywhere: the agent writes a task notification
    /// carrying the identifier of the call that started the work. Until this existed, the
    /// widget bounded such work by the start of the next turn, which is a guess.
    case workEnded(activityID: String, at: Date)
    /// A call the transcript is the only witness to has begun.
    ///
    /// The one fact here that opens an activity rather than closing one. Everything else the
    /// widget shows as running was announced by a hook first; an advisor call never is.
    ///
    /// With the kind `subagent` it opens nothing: it says that the subagent, which its own hook
    /// announces, was launched in the background, so stopping the turn does not stop it.
    case callStarted(activityID: String, kind: ActivityKind, at: Date)
    /// A Codex async question was delivered, or the user answered that exact question.
    case codexQuestionAsked(activityID: String, at: Date)
    case codexQuestionAnswered(activityID: String, at: Date)
    case codexTextSubmitted(at: Date)
    /// The turn was interrupted by a person.
    ///
    /// Measured with a control: an interrupted turn delivers no hook at all — not `Stop`, not
    /// `StopFailure` — while the same session delivered `Stop` twice for turns that ended
    /// normally. Without this the session goes on claiming it is working.
    case turnInterrupted(at: Date)
    /// The provider refused the turn for a usage limit. Codex reports it to no hook, and Claude
    /// has one of its own (`StopFailure`).
    case turnRateLimited(at: Date)
    /// The turn ended with an error of any other kind, reported to no hook either.
    case turnFailed(at: Date)

    /// When it happened, by the record's own timestamp wherever the record carried one.
    public var at: Date {
        switch self {
        case let .callReturned(_, at): at
        case let .callFailed(_, at): at
        case let .workEnded(_, at): at
        case let .callStarted(_, _, at): at
        case let .codexQuestionAsked(_, at), let .codexQuestionAnswered(_, at): at
        case let .codexTextSubmitted(at), let .turnInterrupted(at): at
        case let .turnRateLimited(at), let .turnFailed(at): at
        }
    }

    /// Whether this fact is the end of the call one dialog is about.
    ///
    /// The same rule as a live wait, including its limits: with no call named, any ending
    /// answers a dialog the main thread is waiting on, and none answers a subagent's. The
    /// transcript being read is the parent's, so an ending in it that a subagent's dialog
    /// cannot name belongs to somebody else by definition. The core's `reducer::dialog_ends`
    /// holds the same rule; this copy goes with `SessionHistory.RememberedWaitEvidence`, which
    /// calls it.
    public func ends(_ dialog: AwaitedDialog) -> Bool {
        switch self {
        case let .callReturned(id, _), let .callFailed(id, _), let .workEnded(id, _):
            return dialog.activityID.map { $0 == id } ?? (dialog.agentID == nil)
        case .callStarted, .turnInterrupted, .turnRateLimited, .turnFailed, .codexQuestionAsked, .codexQuestionAnswered,
            .codexTextSubmitted:
            return false
        }
    }
}

/// What one read of a transcript's tail produced.
public struct TranscriptIncrement: Equatable, Sendable {
    public let facts: [TranscriptFact]
    /// How far the caller may advance its saved offset: the end of the last complete line.
    ///
    /// The agent may be part-way through writing the last one, and a half-written line is not
    /// a fact — it is the same fact arriving later.
    public let consumedByteCount: Int
    /// When the newest record in this increment was written, over every line and not only the
    /// interesting ones.
    ///
    /// A session that is thinking, or writing a long answer, produces lines this reader has no
    /// facts to take from — and those lines are still proof it is alive. Without them a turn
    /// that calls no tool for three minutes is reported as silence nothing accounts for, which
    /// is a warning about a healthy session.
    ///
    /// `nil` when no line carried a timestamp this reader could parse. The caller decides what
    /// to put in its place, because only the caller knows when it read.
    public let newestRecordAt: Date?
    /// What the session said about itself in these lines. Never a lifecycle fact: nothing here
    /// moves a phase, and a session that names its model has not thereby done anything.
    public let signals: TranscriptSignals

    public init(
        facts: [TranscriptFact],
        consumedByteCount: Int,
        newestRecordAt: Date? = nil,
        signals: TranscriptSignals = TranscriptSignals()
    ) {
        self.facts = facts
        self.consumedByteCount = consumedByteCount
        self.newestRecordAt = newestRecordAt
        self.signals = signals
    }
}

public enum TranscriptReadError: Error, Equatable, Sendable {
    /// More has been appended than a live session can plausibly produce between two reads.
    ///
    /// Normal growth is 25–50 KB between reads. Anything at this scale means the offset is
    /// wrong — a resumed session, a file replaced under the same name — and parsing megabytes
    /// to find out would block the main thread for nothing. The caller re-syncs to the end of
    /// the file and reports it, because a re-sync silently skips whatever it jumped over.
    case incrementTooLarge(actualByteCount: Int)
}
