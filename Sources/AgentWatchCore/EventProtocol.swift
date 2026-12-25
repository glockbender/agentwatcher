import Foundation

public enum EventKind: String, Codable, Sendable {
    case sessionStarted
    case sessionEnded
    case turnStarted
    case activityStarted
    case activityCompleted
    /// The call failed or was refused. Told apart from a completion because a completion can
    /// leave work behind and a refusal cannot.
    case activityFailed
    case userInputRequired
    case turnCompleted
    /// The turn ended in an API error rather than an answer (`StopFailure`).
    case turnFailed
    case turnRateLimited
    /// A person stopped the turn. Only Codex reports this; for Claude the same fact is
    /// readable only from the transcript, which is why reading it on silence exists.
    case turnInterrupted
}

/// What the sender learned about a session from files only the hook process can read.
///
/// Grouped rather than passed as separate parameters: every branch of the normalizer has to
/// carry these through untouched, and a list of optional strings threaded through a dozen
/// call sites is where a field quietly stops being copied.
public struct SessionDescription: Codable, Equatable, Sendable {
    /// The agent's own name for the session.
    public let title: String?
    /// The project directory's own name — never the path that leads to it.
    public let projectName: String?
    public let gitBranch: String?
    public init(
        title: String? = nil,
        projectName: String? = nil,
        gitBranch: String? = nil
    ) {
        self.title = title
        self.projectName = projectName
        self.gitBranch = gitBranch
    }

    public var isEmpty: Bool {
        title == nil && projectName == nil && gitBranch == nil
    }
}

public struct EventEnvelope: Codable, Equatable, Sendable {
    public static let currentSchemaVersion = 1

    public let schemaVersion: Int
    public let source: AgentSource
    public let sessionID: String
    public let description: SessionDescription?
    public let activityID: String?
    public let observedAt: Date
    public let kind: EventKind
    public let mode: SessionMode?
    public let activityKind: ActivityKind?
    /// Set only for a call that can still be running after its turn ends — a spawned
    /// subagent. See `SessionActivity.outlivesTurn`.
    public let activityOutlivesTurn: Bool
    /// Set for a call whose own completion does not end the work it started — a background
    /// shell. See `SessionActivity.outlivesItsCall`.
    public let activityOutlivesItsCall: Bool
    public let userInputRequestKind: UserInputRequestKind?
    /// The subagent this hook fired from inside, or `nil` for the session's main thread.
    ///
    /// On every event, because every hook carries it. See `AwaitedDialog.agentID`
    /// for what it is for and the measurement behind it.
    public let agentID: String?
    public let agentProcessID: Int32?
    /// The process that holds the session among others, when it has none of its own.
    public let sharedHostProcessID: Int32?
    public let clientKind: SessionClientKind?
    /// The session this one was copied from, when it is a copy — `/bg` and `/fork` continue a
    /// conversation in a new process under a new identifier. Labelled like `sessionID`, so it
    /// can be matched against the row the original already has. On every event, not only the
    /// start: the app may hear of a fork for the first time mid-conversation.
    public let forkedFromSessionID: String?
    /// Whether a start said the session is a copy — `source: "fork"`, the documented mark of
    /// `--fork-session`. Only a start carries it. Kept so that a copy whose original the
    /// sender could not name is said out loud rather than drawn as a second row in silence.
    public let startedAsCopy: Bool
    /// What the session still has running now that its turn has ended, one entry per task.
    ///
    /// Only `turnCompleted` carries it, because only `Stop` is given it. `nil` is not an
    /// empty list: it means this event said nothing on the subject, which every other event
    /// does.
    public let backgroundWork: [BackgroundWorkKind]?

    public init(
        schemaVersion: Int = EventEnvelope.currentSchemaVersion,
        source: AgentSource,
        sessionID: String,
        description: SessionDescription? = nil,
        activityID: String? = nil,
        observedAt: Date,
        kind: EventKind,
        mode: SessionMode? = nil,
        activityKind: ActivityKind? = nil,
        activityOutlivesTurn: Bool = false,
        activityOutlivesItsCall: Bool = false,
        userInputRequestKind: UserInputRequestKind? = nil,
        agentID: String? = nil,
        agentProcessID: Int32? = nil,
        sharedHostProcessID: Int32? = nil,
        clientKind: SessionClientKind? = nil,
        forkedFromSessionID: String? = nil,
        startedAsCopy: Bool = false,
        backgroundWork: [BackgroundWorkKind]? = nil
    ) {
        self.schemaVersion = schemaVersion
        self.source = source
        self.sessionID = sessionID
        self.description = description
        self.activityID = activityID
        self.observedAt = observedAt
        self.kind = kind
        self.mode = mode
        self.activityKind = activityKind
        self.activityOutlivesTurn = activityOutlivesTurn
        self.activityOutlivesItsCall = activityOutlivesItsCall
        self.userInputRequestKind = userInputRequestKind
        self.agentID = agentID
        self.agentProcessID = agentProcessID
        self.sharedHostProcessID = sharedHostProcessID
        self.clientKind = clientKind
        self.forkedFromSessionID = forkedFromSessionID
        self.startedAsCopy = startedAsCopy
        self.backgroundWork = backgroundWork
    }
}

public enum EventNormalizationError: Error, Equatable, Sendable {
    case unsupportedEvent(source: AgentSource, name: String)
    case missingSessionID
    case missingActivityID

}

public enum EventIngestionError: Error, Equatable, Sendable {
    case unsupportedSchemaVersion(Int)
}

public struct HookIngressRequest: Codable, Equatable, Sendable {
    public static let currentSchemaVersion = 1

    public let schemaVersion: Int
    public let source: AgentSource
    public let declaredEvent: String
    public let payload: JSONValue
    public let agentProcessID: Int32?
    /// The process that holds the session among others, when it has none of its own.
    public let sharedHostProcessID: Int32?
    public let clientKind: SessionClientKind?
    /// What the sender read out of the session's own files.
    ///
    /// Free text written by a model or taken from a working directory. It is sanitised where the core
    /// reads it into an event (`RustCore.event(for:observedAt:)`), not here: this type is decoded straight off the
    /// socket by a synthesized `Decodable`, which never runs the memberwise initialiser, so
    /// a cap applied here would guard only data the app produced itself and never what
    /// actually arrives.
    public let description: SessionDescription?
    /// Whether this tool call was asked to run in the background.
    ///
    /// Lifted out by the hook process rather than allowlisted inside `tool_input`: that
    /// object holds the command itself and is redacted whole, and weakening it for one
    /// boolean would open it for everything else. A flag is not content.
    ///
    /// It matters because the end of the call is not the end of the work: measured on real
    /// transcripts, a background `Bash` hands back a handle in about five seconds and the
    /// command runs on for as long as it likes.
    public let toolRunsInBackground: Bool?
    /// What the session still has running, as `Stop`'s own `background_tasks` listed it: one
    /// kind per task, and nothing else from the entry.
    ///
    /// Lifted out by the hook process for the reason above it: each entry also holds the
    /// command line, which the app has no use for. The description beside it is the model's
    /// own summary and is probably harmless — it is redacted because the whole entry is, not
    /// because anything here needs it kept out. A kind is a word from a fixed list.
    ///
    /// The app does not trust the count any more than it trusts the rest — the core's normalizer
    /// caps it, because anything running as this user can write to that socket.
    public let backgroundWork: [BackgroundWorkKind]?
    /// The folder the agent that ran this hook was started with, as `AgentFolders.label(of:)`
    /// names it — a label, never a path.
    ///
    /// What lets the Tooling page say folder by folder whether hooks there have ever run:
    /// Codex wants its hooks approved in every folder separately, and a folder whose approval
    /// is missing stays silent while another folder of the same agent reports. `nil` from a
    /// sender that predates the field, which is read as the agent's default folder.
    public let agentFolderLabel: String?

    public init(
        schemaVersion: Int = HookIngressRequest.currentSchemaVersion,
        source: AgentSource,
        declaredEvent: String,
        payload: JSONValue,
        agentProcessID: Int32? = nil,
        sharedHostProcessID: Int32? = nil,
        clientKind: SessionClientKind? = nil,
        description: SessionDescription? = nil,
        toolRunsInBackground: Bool? = nil,
        backgroundWork: [BackgroundWorkKind]? = nil,
        agentFolderLabel: String? = nil
    ) {
        self.schemaVersion = schemaVersion
        self.source = source
        self.declaredEvent = declaredEvent
        self.payload = payload
        self.agentProcessID = agentProcessID
        self.sharedHostProcessID = sharedHostProcessID
        self.clientKind = clientKind
        self.description = description
        self.toolRunsInBackground = toolRunsInBackground
        self.backgroundWork = backgroundWork
        self.agentFolderLabel = agentFolderLabel
    }
}

public enum HookIngressError: Error, Equatable, Sendable {
    case unsupportedSchemaVersion(Int)
}
