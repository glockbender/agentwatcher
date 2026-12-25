import AgentWatchCore
import Foundation

/// Claude Code's own record of one of its processes, `~/.claude/sessions/<pid>.json`, as the core
/// read it (`process::ClaudeSessionRecord`). Measured, not documented — `docs/agent-processes.md`,
/// «Почему живой агент находится только у Claude».
public struct ClaudeSessionRecord: Decodable, Equatable, Sendable {
    public let processID: Int32
    /// When the process started, as the record says.
    public let startedAt: Date?
    /// The session the process runs, as the label a row and a hook know it by (ADR-0001).
    public let sessionLabel: String?
    /// Whether Claude.app started this process for one of its sessions.
    public let isDesktopSession: Bool
    /// Whether a program runs this session with no conversation window.
    public let isHeadlessRun: Bool
    /// The session's identifier inside Claude.app, `local_…`, which its link takes. Only for a
    /// session Claude.app started.
    public let desktopSessionID: String?
    /// Claude.app's link to the session the record speaks of, when it is one of its own.
    private let link: String?

    /// The record these bytes spell, when it is the one of the live process `processID`, which the
    /// kernel says started at `startedAt`. A record left by a process that went, under a number
    /// the kernel has since handed on, is `nil`.
    public init?(_ bytes: Data, ofLiveProcess processID: Int32, startedAt: Date?) {
        guard let record = SessionFilesCore.claudeRecord(in: bytes, processID: processID, startedAt: startedAt)
        else { return nil }
        self = record
    }

    /// Claude.app's link to the session with this label: only when the record speaks of it, since
    /// a process number handed out again may by now be another of Claude.app's sessions.
    public func link(toSession label: String) -> URL? {
        sessionLabel == label ? link.flatMap(URL.init(string:)) : nil
    }
}
