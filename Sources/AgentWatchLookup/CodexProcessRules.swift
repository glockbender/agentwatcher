import AgentWatchCore
import Foundation

/// Codex, as the kernel sees it: a desktop application or a command-line program, and nothing
/// that says which of its sessions a process is.
public struct CodexProcessRules: AgentProcessRules {
    public init() {}

    /// Which of a thread's processes carry it:
    /// `docs/agent-processes.md`, «Маркер сессии в окружении».
    public var sessionMarkerVariable: String {
        "CODEX_THREAD_ID"
    }

    public var desktopApplicationBundles: [String] {
        ["/Applications/ChatGPT.app/", "/Applications/Codex.app/"]
    }

    /// The desktop application's `codex app-server` that holds every thread's commands and MCP
    /// servers, and the background server that runs the threads of every terminal, marked
    /// `--managed-daemon` — measured on Codex 0.179.0. The smaller ones started with
    /// `--listen stdio://` and `codex exec-server` are left out: nothing says yet what their
    /// children would be.
    /// `docs/agent-processes.md`, «Маркер сессии в окружении».
    public func sharedHost(
        executableName: String,
        executablePath: () -> String?,
        arguments: () -> [String]?
    ) -> SharedHostKind? {
        guard
            executableName.lowercased() == "codex",
            let path = executablePath(),
            let arguments = arguments(), arguments.contains("app-server")
        else {
            return nil
        }
        if desktopApplicationBundles.contains(where: { path.lowercased().hasPrefix($0.lowercased()) }) {
            return .application
        }
        return arguments.contains("--managed-daemon") ? .server : nil
    }
}
