import AgentWatchCore

/// Claude Code, as the resource sampler asks about it: one process is one session.
public struct ClaudeProcessRules: AgentProcessRules {
    public init() {}

    /// The identifier, not `CLAUDE_PID`: not every child has the number, and Claude.app continues
    /// a session in a new process under the same identifier.
    /// `docs/agent-processes.md`, «Маркер сессии в окружении».
    public var sessionMarkerVariable: String {
        "CLAUDE_CODE_SESSION_ID"
    }

    public var desktopApplicationBundles: [String] {
        ["/Applications/Claude.app/"]
    }

    /// Never: one `claude` process is one session.
    public func sharedHost(
        executableName: String,
        executablePath: () -> String?,
        arguments: () -> [String]?
    ) -> SharedHostKind? {
        nil
    }
}
