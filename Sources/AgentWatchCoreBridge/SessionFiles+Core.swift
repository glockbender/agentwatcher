import AgentWatchCore
import Foundation

/// What an agent's own files are called and what they say, asked of the core
/// (`session_files_bridge`). The caller finds a file and reads its bytes.
///
/// Every step is fail-open. The shapes of these files are undocumented internals of Claude Code
/// and Codex, and they have changed before: a file of an unfamiliar shape answers "not known".
public enum SessionFilesCore {
    /// How much of a transcript's end is read for what a session says about itself: a full read
    /// of a transcript of many megabytes is never warranted (`session_description` in the core
    /// says how the size was chosen).
    public static let transcriptTailByteCount = names.transcriptTailByteCount

    /// How much of a Codex transcript's beginning holds the record of how its thread started.
    public static let codexSessionMetaByteCount = names.codexSessionMetaByteCount

    /// The most a hook's payload may be, for whoever reads one off the socket.
    public static let maximumHookByteCount = names.maximumHookByteCount

    /// The name of the folder Claude Code keeps the records of its processes in.
    public static let claudeRecordsFolder = names.claudeRecords

    /// What a session calls itself, for a row: from the end of a Claude transcript, or the name
    /// Codex's index gives the thread with this label. Capped as text from outside: a file is no
    /// safer than the socket, since anything can write to both.
    public static func description(
        in bytes: Data, source: AgentSource, sessionLabel: String
    ) -> SessionDescription? {
        read(Reading(file: "description", source: source, label: sessionLabel), bytes)
    }

    /// The folder a Codex thread was started for, from the beginning of its transcript.
    public static func codexFolder(inHead head: Data, sessionLabel: String) -> URL? {
        read(Reading(file: "codexFolder", label: sessionLabel), head)
            .map { (path: String) in URL(fileURLWithPath: path, isDirectory: true) }
    }

    /// The account's newest Codex quota in the end of one chat's transcript.
    static func codexQuota(inTail tail: Data, sessionLabel: String) -> CodexProfileUsage? {
        read(Reading(file: "codexQuota", label: sessionLabel), tail)
    }

    static func claudeRecord(in bytes: Data, processID: Int32, startedAt: Date?) -> ClaudeSessionRecord? {
        read(Reading(file: "claudeRecord", processID: processID, startedAt: startedAt), bytes)
    }

    static func claudeStatus(in bytes: Data) -> ClaudeSessionStatus? {
        read(Reading(file: "claudeStatus"), bytes)
    }

    // MARK: - Names

    struct Names: Decodable {
        struct Agent: Decodable {
            let source: AgentSource
            let folder: String
            let variable: String
            let transcripts: String
        }
        let agents: [Agent]
        let codexArchive: String
        let codexThreadIndex: String
        let newestDays: Int
        let claudeRecords: String
        let maximumHookByteCount: Int
        let transcriptTailByteCount: Int
        let codexSessionMetaByteCount: Int

        func agent(_ source: AgentSource) -> Agent {
            guard let agent = agents.first(where: { $0.source == source }) else {
                fatalError("The core names no folder of \(source)")
            }
            return agent
        }
    }

    static let names = RustCore.require(Envelope(rule: Rule(rule: "vocabulary")), answering: Names.self)

    static func label(of identifier: String) -> String {
        RustCore.ask(Envelope(rule: Rule(rule: "label", identifier: identifier)), answering: String.self) ?? ""
    }

    static func folderLabel(ofCanonicalPath path: String) -> String {
        RustCore.ask(Envelope(rule: Rule(rule: "folderLabel", canonicalPath: path)), answering: String.self) ?? ""
    }

    /// The name of Claude Code's record of a process, in `claudeRecordsFolder`.
    public static func claudeRecordName(ofProcess processID: Int32) -> String? {
        ask(Rule(rule: "claudeRecordName", processID: processID))
    }

    /// The process each of these files of the records' folder is about, `nil` for no record.
    /// `nil` for them all is no answer.
    public static func claudeRecordProcesses(ofFiles names: [String]) -> [Int32?]? {
        guard !names.isEmpty else { return [] }
        return ask(Rule(rule: "claudeRecordProcesses", names: names))
    }

    /// Which of the records found for one process counts, by its place; `nil` for none.
    /// `startedAt` is when the system says the process started.
    public static func claudeRecord(
        among records: [Data], ofProcess processID: Int32, startedAt: Date?
    ) -> Int? {
        let texts = records.map { String(decoding: $0, as: UTF8.self) }
        return ask(
            Rule(rule: "claudeRecordAmong", processID: processID, records: texts, startedAt: startedAt))
    }

    /// Which of several readings of one account's quota is taken, by the moments they were made.
    static func newestQuota(observedAt: [Date]) -> Int? {
        ask(Rule(rule: "newestQuota", observedAt: observedAt))
    }

    private static func ask<Answer: Decodable>(_ rule: Rule) -> Answer? {
        RustCore.ask(Envelope(rule: rule), answering: Answer?.self) ?? nil
    }

    /// Which of `added` count beside the default folder, by their place. Without an answer
    /// they all do: a folder that is left out takes its hooks and its sessions out of sight.
    /// The paths go over in one spelling, as `AgentInstallCore.Place` says.
    static func listed(besides defaultPath: String, added: [String]) -> [Int] {
        guard !added.isEmpty else { return [] }
        return RustCore.ask(
            Envelope(
                rule: Rule(
                    rule: "listed", default: defaultPath.precomposedStringWithCanonicalMapping,
                    added: added.map(\.precomposedStringWithCanonicalMapping))), answering: [Int].self)
            ?? Array(added.indices)
    }

    private static func read<Answer: Decodable>(_ reading: Reading, _ bytes: Data) -> Answer? {
        RustCore.ask(FileQuestion(reading: reading), about: bytes, answering: Answer?.self) ?? nil
    }

    private struct Envelope: Encodable {
        let op = "sessionFilesRule"
        let rule: Rule
    }

    private struct Rule: Encodable {
        let rule: String
        var identifier: String?
        var canonicalPath: String?
        var `default`: String?
        var added: [String]?
        var processID: Int32?
        var names: [String]?
        var records: [String]?
        var startedAt: Date?
        var observedAt: [Date]?
    }

    private struct FileQuestion: Encodable {
        let op = "readSessionFile"
        let reading: Reading
    }

    private struct Reading: Encodable {
        let file: String
        var source: AgentSource?
        var label: String?
        var processID: Int32?
        var startedAt: Date?
    }
}

/// The label the app knows a raw identifier by.
public enum HookCaptureRedactor {
    /// What the core's redaction (`capture`) makes of a raw identifier that crossed the socket.
    /// Anything that reads one from somewhere else — a transcript, a process's environment — has
    /// to arrive at exactly that label, or it can correlate nothing.
    public static func label(forRawIdentifier value: String) -> String {
        SessionFilesCore.label(of: value)
    }
}

extension ClaudeSessionStatus {
    /// What Claude Code's record of a process says its session is doing, or `nil` for anything
    /// that cannot be read with certainty: this value can only end a wait, and ending one on a
    /// misread would hide the signal the widget exists to deliver.
    public init?(sessionRecord data: Data) {
        guard let status = SessionFilesCore.claudeStatus(in: data) else { return nil }
        self = status
    }
}

/// One dated reading of the default Codex quota from one chat. The tokens belong to that chat
/// only.
public struct CodexProfileUsage: Decodable, Equatable, Sendable {
    public let limits: AgentUsageLimits
    public let chatTokens: Int?
    public let sessionLabel: String

    /// The newest reading in the end of one chat's transcript.
    public static func latest(inTail tail: Data, sessionLabel: String) -> Self? {
        SessionFilesCore.codexQuota(inTail: tail, sessionLabel: sessionLabel)
    }

    /// The one of several chats' readings that speaks for the account now.
    public static func newest(of readings: [Self]) -> Self? {
        guard let place = SessionFilesCore.newestQuota(observedAt: readings.map(\.limits.observedAt)),
            readings.indices.contains(place)
        else { return nil }
        return readings[place]
    }
}
