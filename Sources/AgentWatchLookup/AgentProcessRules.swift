import AgentWatchCore
import AgentWatchCoreBridge

/// What one agent's processes look like from the kernel's side, as the resource sampler asks:
/// which variable names a session in the environment of the processes it starts, and which
/// processes hold many sessions at once. Which processes are sessions is the core's to say
/// (`AgentProcessScanner`).
public protocol AgentProcessRules: Sendable {
    /// The environment variable in which the agent names its session for every process it
    /// starts. The value is raw, for the redactor.
    var sessionMarkerVariable: String { get }

    /// The desktop applications that run this agent's sessions, as the folders of their
    /// bundles, each ending in a slash. Their own processes are counted apart from the agents.
    var desktopApplicationBundles: [String] { get }

    /// Which kind of host a process is, when it holds many sessions at once and names none of
    /// them, so that its tree has to be split by the markers below it.
    ///
    /// The path and the arguments are asked for only when the name makes it worth it: the
    /// resource sampler asks this of every process on the machine.
    func sharedHost(executableName: String, executablePath: () -> String?, arguments: () -> [String]?)
        -> SharedHostKind?
}

/// Whose a process that holds many sessions is.
public enum SharedHostKind: Equatable, Sendable {
    /// The agent's desktop application's: its sessions are the application's chats.
    case application
    /// A background server of its own, which runs the sessions of every terminal.
    case server
}

extension AgentSource {
    /// The rules for this agent's processes. The one place in this module that switches over
    /// the agents.
    public var processRules: any AgentProcessRules {
        switch self {
        case .claude: ClaudeProcessRules()
        case .codex: CodexProcessRules()
        }
    }
}
