import AgentWatchCore
import Foundation

/// The transcript watcher's bookkeeping, kept by the Rust core
/// (`native/core/src/transcript_watcher.rs`): which file each watched row is read from and where,
/// the reads handed out and what comes back of them, catching up after a restart, and when the
/// next read is due. The timer, the reads and the files stay with the caller: each call answers
/// with what to do with them, in order, and what the caller keeps a copy of.
///
/// A call that fails answers `nil`; the debug build stops on it. A call the core refused changed
/// nothing, but one whose answer did not cross may have moved the watcher on: `state` says where
/// to. Not `Sendable`: a copy of this value asks the same memory as the original.
public struct TranscriptWatchSchedule {
    private let engine = Engine()

    /// A watcher reading every `interval`, or not at all when it is `nil`.
    public init(interval: TimeInterval?) {
        _ = engine.ask(Call(call: "new", interval: interval), answering: Answer.self)
    }

    /// A hook arrived: the next read is brought forward.
    public func noteHook(at moment: Date, now: Date) -> Answer? {
        engine.ask(Call(call: "noteHook", at: moment, now: now), answering: Answer.self)
    }

    /// The rows as they are now, kept even while reading is off.
    public func update(_ sessions: [SessionSnapshot], now: Date) -> Answer? {
        engine.ask(Call(call: "update", sessions: sessions, now: now), answering: Answer.self)
    }

    /// Forgets every row and read.
    public func stop(now: Date) -> Answer? {
        engine.ask(Call(call: "stop", now: now), answering: Answer.self)
    }

    /// The agents' folders changed; `stillListed` names the rows whose found file lies under one
    /// of its agent's folders now.
    public func foldersChanged(stillListed: Set<String>, now: Date) -> Answer? {
        engine.ask(Call(call: "foldersChanged", stillListed: stillListed.sorted(), now: now), answering: Answer.self)
    }

    /// A change of interval; `nil` turns reading off.
    public func setPollInterval(_ interval: TimeInterval?, now: Date) -> Answer? {
        engine.ask(Call(call: "setPollInterval", interval: interval, now: now), answering: Answer.self)
    }

    /// The timer armed with `generation` fired. One from before the last change of timer is
    /// ignored.
    public func timerFired(generation: UInt64, now: Date) -> Answer? {
        engine.ask(Call(call: "timerFired", generation: generation, now: now), answering: Answer.self)
    }

    /// Reads every row that needs it.
    public func poll(now: Date) -> Answer? {
        engine.ask(Call(call: "poll", now: now), answering: Answer.self)
    }

    /// Catches up rows restored from a previous launch; `taken` in the answer names the rows a
    /// read was started for.
    public func catchUp(
        _ sessions: [SessionSnapshot], waits: [String: SessionHistory.RememberedWait], now: Date
    ) -> Answer? {
        engine.ask(Call(call: "catchUp", sessions: sessions, waits: waits, now: now), answering: Answer.self)
    }

    /// What the read handed out with `generation` found. It ends the read whatever came back.
    public func finish(generation: UInt64, results: [Result], now: Date) -> Answer? {
        engine.ask(Call(call: "finish", generation: generation, results: results, now: now), answering: Answer.self)
    }

    /// Nothing changes: what the caller keeps a copy of, and no steps.
    public func state() -> Answer? {
        engine.ask(Call(call: "state"), answering: Answer.self)
    }

    /// What a call asks of the caller, and what it keeps a copy of.
    public struct Answer: Decodable, Sendable {
        public let steps: [Step]
        /// The file found for each row, by the row's identifier.
        public let files: [String: String]
        public let defaultCodexUsage: AgentUsageLimits?
        /// The rows a catch-up started a read for; `nil` for every other call.
        public let taken: Set<String>?
        /// The timer the core expects to hear from, or `nil` when none is armed.
        public let timer: Armed?
        public let readUnderWay: Bool
        /// The generation a read handed out now would carry; a read handed back under another
        /// counts as cancelled.
        public let readGeneration: UInt64

        public struct Armed: Decodable, Sendable {
            public let at: Date
            public let generation: UInt64
        }

        private enum CodingKeys: String, CodingKey {
            case steps, files, defaultCodexUsage, taken, timer, readUnderWay, readGeneration
        }

        public init(from decoder: any Decoder) throws {
            let container = try decoder.container(keyedBy: CodingKeys.self)
            steps = try container.decode([StepForm].self, forKey: .steps).compactMap(\.step)
            files = try container.decode([String: String].self, forKey: .files)
            defaultCodexUsage = try container.decodeIfPresent(AgentUsageLimits.self, forKey: .defaultCodexUsage)
            taken = try container.decodeIfPresent(Set<String>.self, forKey: .taken)
            timer = try container.decodeIfPresent(Armed.self, forKey: .timer)
            readUnderWay = try container.decode(Bool.self, forKey: .readUnderWay)
            readGeneration = try container.decode(UInt64.self, forKey: .readGeneration)
        }
    }

    public enum Step: Sendable {
        /// Arm the one-shot timer for `at`, in place of any armed before; when it fires, call
        /// `timerFired` with `generation`.
        case startTimer(at: Date, generation: UInt64)
        case stopTimer
        /// Run this read away from the main thread and hand what it found to `finish`.
        case read(Read)
        /// Cancel the read under way; its results still go to `finish`, which drops them.
        case cancelRead
        case updates([Update])
    }

    public struct Read: Decodable, Sendable {
        public let generation: UInt64
        /// Catching up after a restart: find the file and ask its age, its tail and the wait.
        public let isCatchUp: Bool
        public let jobs: [Job]
    }

    /// One row's read.
    public struct Job: Decodable, Sendable {
        public let sessionID: String
        public let source: AgentSource
        /// The label the file is looked for under — `SessionSnapshot.transcriptLabel`.
        public let sessionLabel: String
        /// The path of the file found before, or `nil` when it is to be looked for.
        public let file: String?
        /// Where the read starts in a found file.
        public let offset: UInt64
        /// Whether a file not found has waited out its grace and may be reported.
        public let reportsNotFound: Bool
        /// When the row began to be watched: the boundary of the first live read.
        public let liveSince: Date?
        /// The wait the row was remembered in, when the file is asked about one.
        public let rememberedWait: SessionHistory.RememberedWait?
        /// The one read a Codex turn gets after its Stop.
        public let isFinalRead: Bool
        /// The Codex subagents the row waits for a person on behalf of, by the labels their own
        /// files are found under.
        public let askingSubagents: [String]
    }

    /// What one job's read found.
    public struct Result: Encodable, Sendable {
        public let sessionID: String
        /// The path of the file found, or `nil` when it was not found or could not be read.
        public let file: String?
        public let offset: UInt64
        public let facts: [TranscriptFact]
        public let fault: MonitoringFault?
        public let faultDetail: String?
        public let newestRecordAt: Date?
        public let signals: TranscriptSignals
        public let codexUsage: AgentUsageLimits?
        public let description: SessionDescription?
        public let waitEvidence: SessionHistory.RememberedWaitEvidence?

        public init(
            sessionID: String, file: String?, offset: UInt64, facts: [TranscriptFact], fault: MonitoringFault?,
            faultDetail: String?, newestRecordAt: Date?, signals: TranscriptSignals, codexUsage: AgentUsageLimits?,
            description: SessionDescription?, waitEvidence: SessionHistory.RememberedWaitEvidence?
        ) {
            self.sessionID = sessionID
            self.file = file
            self.offset = offset
            self.facts = facts
            self.fault = fault
            self.faultDetail = faultDetail
            self.newestRecordAt = newestRecordAt
            self.signals = signals
            self.codexUsage = codexUsage
            self.description = description
            self.waitEvidence = waitEvidence
        }
    }

    /// What one read of one row produced, as the core answers it and takes it back
    /// (`SessionStateEngine.apply`).
    public struct Update: Codable, Sendable {
        public let sessionID: String
        public let facts: [TranscriptFact]
        /// What the app is no longer sure of, or `nil` when the read went normally. Replaces
        /// whatever the row carried, so a fault that has cleared is cleared here.
        public let fault: MonitoringFault?
        /// Which step of the read failed and what the system called it, for the log line alone:
        /// the row shows the sentence a person can act on.
        public let faultDetail: String?
        /// When the newest line this read picked up was written, or `nil` when the file did not
        /// grow. Set even when nothing in those lines was a fact: growth is proof of life.
        public let newestRecordAt: Date?
        /// Everything the row has said about itself so far, not only what this read found.
        public let signals: TranscriptSignals
        /// What the session calls itself, read from the end of its file while catching up after a
        /// restart; `nil` on an ordinary poll.
        public let description: SessionDescription?
        /// What the file says about a remembered wait; `nil` means it could not be answered, which
        /// retracts the wait (`SessionStateEngine.confirmRememberedWait`).
        public let waitEvidence: SessionHistory.RememberedWaitEvidence?

        public init(
            sessionID: String, facts: [TranscriptFact], fault: MonitoringFault?, faultDetail: String? = nil,
            newestRecordAt: Date? = nil, signals: TranscriptSignals = TranscriptSignals(),
            description: SessionDescription? = nil,
            waitEvidence: SessionHistory.RememberedWaitEvidence? = nil
        ) {
            self.sessionID = sessionID
            self.facts = facts
            self.fault = fault
            self.faultDetail = faultDetail
            self.newestRecordAt = newestRecordAt
            self.signals = signals
            self.description = description
            self.waitEvidence = waitEvidence
        }
    }
}

// MARK: - Forms, under the labels the core reads

private struct Call: Encodable {
    let op = "transcripts"
    let call: String
    var interval: TimeInterval?
    var at: Date?
    var sessions: [SessionSnapshot]?
    var stillListed: [String]?
    var generation: UInt64?
    var waits: [String: SessionHistory.RememberedWait]?
    var results: [TranscriptWatchSchedule.Result]?
    var now: Date?
}

/// A step this version does not know is left out; the debug build stops on it.
private struct StepForm: Decodable {
    let step: TranscriptWatchSchedule.Step?

    private enum CodingKeys: String, CodingKey {
        case step, at, generation, isCatchUp, jobs, updates
    }

    init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        let name = try container.decode(String.self, forKey: .step)
        switch name {
        case "startTimer":
            step = .startTimer(
                at: try container.decode(Date.self, forKey: .at),
                generation: try container.decode(UInt64.self, forKey: .generation))
        case "stopTimer": step = .stopTimer
        case "read": step = .read(try TranscriptWatchSchedule.Read(from: decoder))
        case "cancelRead": step = .cancelRead
        case "updates": step = .updates(try container.decode([TranscriptWatchSchedule.Update].self, forKey: .updates))
        default:
            assertionFailure("The core named a watcher step this version does not know: \(name)")
            step = nil
        }
    }
}
