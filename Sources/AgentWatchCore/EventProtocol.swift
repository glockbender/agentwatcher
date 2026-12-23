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

    /// Why the event was refused, in a form safe to write into a local log.
    ///
    /// Built here rather than at the log because the interesting part — the event's declared
    /// name — arrives over a socket that any process running as this user can write to. Left
    /// raw it could put a newline into a file whose whole structure is one entry per line, or
    /// a bidirectional override that makes everything after it read backwards. The same
    /// sanitiser the description fields go through handles both.
    public var safeDescription: String {
        switch self {
        case let .unsupportedEvent(source, name):
            let named = HookIngressRequest.sanitizedText(
                name,
                limit: HookIngressRequest.maximumShortFieldLength
            )
            return
                "\(source.rawValue) sent \(named.map { "\"\($0)\"" } ?? "an event with no name"), which this app does not handle"
        case .missingSessionID:
            return "an event with no session it belongs to"
        case .missingActivityID:
            return "a tool event with no call it belongs to"
        }
    }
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

    public static let maximumSessionTitleLength = 120
    /// A directory name and a branch name are both short by nature, and a long one is a
    /// sign of something other than a directory or a branch.
    public static let maximumShortFieldLength = 60
    /// Above any number of background tasks a session plausibly has, and far below a number
    /// that would cost anything to hold. A session runs a handful; a list longer than this
    /// is not a session reporting itself.
    public static let maximumBackgroundTaskCount = 32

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

    /// The folder label as it arrived when it has a label's shape, and `nil` otherwise.
    ///
    /// The field is only ever compared with labels the app computes itself and is never shown,
    /// but anything can write to the socket, so nothing without the shape is kept.
    public static func sanitizedFolderLabel(_ raw: String?) -> String? {
        guard
            let raw,
            raw.count == 19,
            raw.hasPrefix("id_"),
            // ASCII only: `isHexDigit` also takes fullwidth digits, which no label is made of.
            raw.dropFirst(3).allSatisfy({ $0.isASCII && $0.isHexDigit && !$0.isUppercase })
        else {
            return nil
        }
        return raw
    }

    /// Keeps hostile or malformed text from reaching the widget as layout or as an
    /// unbounded string.
    ///
    /// Public because the socket is no longer the only way in: the app reads the same values
    /// out of a transcript when it catches up after a restart, and a transcript is a file on
    /// disk that anything can write to. The socket path is capped by the Rust core now
    /// (`sanitized_description`), which counts characters the same way (`Fixtures/Wire/cuts.jsonl`).
    public static func sanitized(_ raw: SessionDescription?) -> SessionDescription? {
        guard let raw else {
            return nil
        }
        let sanitized = SessionDescription(
            title: sanitizedText(raw.title, limit: maximumSessionTitleLength),
            // A directory's own name never contains a separator. ADR-0001
            // promises the app never receives a path, and this is where that promise is kept
            // rather than merely intended: the field skips `HookCaptureRedactor` entirely,
            // so a sender built from another tree could otherwise put a whole path in it.
            projectName: sanitizedText(raw.projectName, limit: maximumShortFieldLength)
                .flatMap { $0.contains("/") ? nil : $0 },
            gitBranch: sanitizedText(raw.gitBranch, limit: maximumShortFieldLength)
        )
        return sanitized.isEmpty ? nil : sanitized
    }

    /// U+202A-202E and U+2066-2069: the embeddings, overrides and isolates.
    private static let bidirectionalControls: Set<Unicode.Scalar> = [
        "\u{202A}", "\u{202B}", "\u{202C}", "\u{202D}", "\u{202E}",
        "\u{2066}", "\u{2067}", "\u{2068}", "\u{2069}",
    ]

    static func sanitizedText(_ raw: String?, limit: Int) -> String? {
        guard let raw else {
            return nil
        }
        // True control characters (general category Cc) are dropped, and so are the
        // bidirectional overrides and isolates. Not the whole `.format` category, and not
        // `CharacterSet.controlCharacters`: both cover the zero-width joiner, and removing
        // that would split a composed emoji into pieces. The overrides are separable from it
        // and are the ones that can make a label read backwards.
        let withoutControls = String(
            String.UnicodeScalarView(
                raw.unicodeScalars.map {
                    $0.properties.generalCategory == .control || Self.bidirectionalControls.contains($0)
                        ? " " : $0
                }
            )
        )
        let collapsed =
            withoutControls
            .replacingOccurrences(of: "\\s+", with: " ", options: .regularExpression)
            .trimmingCharacters(in: .whitespaces)
        guard !collapsed.isEmpty else {
            return nil
        }
        return String(collapsed.prefix(limit))
    }
}

public enum HookIngressError: Error, Equatable, Sendable {
    case unsupportedSchemaVersion(Int)
}
