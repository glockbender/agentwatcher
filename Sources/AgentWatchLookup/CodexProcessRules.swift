import AgentWatchCore
import Foundation

/// Codex, as the kernel sees it: a desktop application or a command-line program, and nothing
/// that says which of its sessions a process is.
public struct CodexProcessRules: AgentProcessRules {
    public init() {}

    /// Nothing. Codex's desktop application hosts many threads in one process, so a process
    /// says nothing about how many sessions it holds — measured on Codex, version not
    /// recorded. A `codex` in a terminal holds one thread at a time and its hooks name it, but
    /// what would name its thread before any hook has not been looked for. See
    /// `docs/agent-processes.md`, «Почему живой агент находится только у Claude».
    public func liveSessions() -> [DiscoveredAgentProcess] {
        []
    }

    /// Which of a thread's processes carry it:
    /// `docs/agent-processes.md`, «Маркер сессии в окружении».
    public var sessionMarkerVariable: String {
        "CODEX_THREAD_ID"
    }

    /// The same two `isDesktopProcess` knows.
    public var desktopApplicationBundles: [String] {
        ["/Applications/ChatGPT.app/", "/Applications/Codex.app/"]
    }

    /// The desktop application's `codex app-server` that holds every thread's commands and MCP
    /// servers. The smaller ones started with `--listen stdio://` and `codex exec-server` are left
    /// out: nothing says yet what their children would be.
    /// `docs/agent-processes.md`, «Маркер сессии в окружении».
    public func isSharedHost(
        executableName: String,
        executablePath: () -> String?,
        arguments: () -> [String]?
    ) -> Bool {
        guard
            executableName.lowercased() == "codex",
            let path = executablePath(),
            Self.isDesktopProcess(ProcessSnapshot(processID: 0, executableName: executableName, executablePath: path))
        else {
            return false
        }
        return arguments()?.contains("app-server") == true
    }

    private static func isDesktopProcess(_ snapshot: ProcessSnapshot) -> Bool {
        guard let executablePath = snapshot.executablePath?.lowercased() else {
            return false
        }
        return executablePath.hasPrefix("/applications/chatgpt.app/")
            || executablePath.hasPrefix("/applications/codex.app/")
    }
}
