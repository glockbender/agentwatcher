import AgentWatchCore
import AgentWatchCoreBridge

/// What one agent's sessions look like from the kernel's side, as the app asks: whether its
/// processes can be counted as sessions, which variable names a session in the environment of the
/// processes it starts, and which processes hold many sessions at once.
///
/// One conformance per agent, and the only place in this module that tells one agent from
/// another; `AgentProcessLocator` asks the kernel and knows no agent. Every conformance
/// answers in the same shared terms — a `DiscoveredAgentProcess`, a variable's name — and an
/// agent that cannot tell something answers with nothing rather than the question being left
/// out. Codex's processes do not count sessions; that is said once, in `CodexProcessRules`,
/// instead of as an `if source == .claude` at every caller.
///
/// The hook sender is Rust (`native/sender`) and asks the twins of these rules in
/// `native/core/src/process/agent_rules.rs`: which ancestor is the session's process, where the
/// session runs and which session a copy continues. Only the app's scanner and resource sampler
/// ask these. Why the split is by agent here and by concern elsewhere:
/// `docs/agent-integration.md`, «Где это живёт в коде».
public protocol AgentProcessRules: Sendable {
    /// Every live session of this agent that can be found from its processes alone, whether or
    /// not it has ever sent a hook — empty for an agent whose processes do not count sessions.
    func liveSessions() -> [DiscoveredAgentProcess]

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

    /// The same rules reading the records of every folder the app was told about. The plain
    /// `processRules` reads only the folder this process's own environment names; the resource
    /// sampler uses it because it reads no record at all.
    public func processRules(in folders: AgentFolders) -> any AgentProcessRules {
        switch self {
        case .claude:
            ClaudeProcessRules(
                registry: ClaudeSessionRegistry(directories: ClaudeSessionRegistry.directories(in: folders)))
        case .codex: CodexProcessRules()
        }
    }
}
