import AgentWatchCore
import Foundation

/// What a session's fields mean, asked of the core (`session_facts_bridge`): the state its phase
/// belongs to, the place a click on it reaches, the process it lives and dies with. A session goes
/// over as the fields the answer reads.
public struct SessionFacts: Decodable, Equatable, Sendable {
    public let attention: SessionAttention
    /// The kind of place a click on the row reaches: the terminal showing a background session,
    /// where there is one, and otherwise the kind of the process itself.
    public let hostKind: SessionClientKind?
    /// The process a click walks up from to find the session's window. Never the server that
    /// holds the session: what stands above it may be one client of many.
    public let hostProcessID: Int32?
    /// The process the session lives and dies with: its own, or the server that holds it.
    public let livingProcessID: Int32?
    /// The processes an open row's tree starts from: the agent's own and the terminal showing it.
    public let rootProcessIDs: [Int32]
    /// A Codex thread in the server terminals share: its terminal is only a client of that server.
    public let runsInASharedServer: Bool
    /// A thread whose agent is a shared host: a reading of memory holds only its commands.
    public let ownsOnlyCommands: Bool
    /// A thread of ChatGPT.app, which has no process of its own.
    public let isAppThread: Bool
    /// Its agent's desktop application vouches for it, and that application's end is its own.
    public let isAppsOwn: Bool
    /// A person's own chat in a desktop client that can still be opened there.
    public let isProjectCandidate: Bool
    /// Where its folder is read from.
    public let folderSource: FolderSource
    /// The label the session's transcript is currently written under.
    public let transcriptLabel: String

    /// Where a session's folder is read from.
    public enum FolderSource: String, Decodable, Sendable {
        /// The chat's own files: many chats have one process, so its folder says nothing of one.
        case chat
        /// The session's own agent process.
        case process
        /// A closed session uses none. Named, so that an answer without it is refused.
        case nowhere
    }

    /// What is said of a session the core could not read: nothing.
    static let unknown = SessionFacts(
        attention: .quiet, hostKind: nil, hostProcessID: nil, livingProcessID: nil, rootProcessIDs: [],
        runsInASharedServer: false, ownsOnlyCommands: false, isAppThread: false, isAppsOwn: false,
        isProjectCandidate: false, folderSource: .nowhere, transcriptLabel: "")
}

extension SessionSnapshot {
    /// One question to the core: a caller that reads several facts takes them from one answer.
    public var facts: SessionFacts {
        [self].facts.first ?? .unknown
    }

    public var attention: SessionAttention { facts.attention }
}

extension Collection where Element == SessionSnapshot {
    /// The facts of every session, in order; none when the core could not read one of them.
    public var facts: [SessionFacts] {
        RustCore.ask(
            Envelope(rule: Rule(rule: "facts", sessions: map(FactsSession.init))), answering: [SessionFacts].self)
            ?? []
    }

    /// The sessions a person is shown: every one, or every one but the headless runs.
    ///
    /// A view of the sessions, not a change to them: a hidden run is still tracked and
    /// remembered, so turning the setting on shows the runs going on at that moment (ADR-0021).
    /// Without an answer every one is shown.
    public func shown(includingHeadlessRuns: Bool) -> [SessionSnapshot] {
        let sessions = Array(self)
        let rule = Rule(
            rule: "shown", sessions: sessions.map(FactsSession.init), includingHeadlessRuns: includingHeadlessRuns)
        guard let places = RustCore.ask(Envelope(rule: rule), answering: [Int].self) else { return sessions }
        return places.filter(sessions.indices.contains).map { sessions[$0] }
    }
}

extension Collection where Element == SessionSnapshot {
    /// What each row says of memory and processor, in order: what the latest reading holds of it,
    /// or nothing used for a thread whose agent is a shared host and which runs no command. The
    /// held figures alone without an answer.
    public func rowFigures(holding held: [ResourceFigure?]) -> [ResourceFigure?] {
        let rule = Rule(rule: "figures", sessions: map(FactsSession.init), held: held)
        guard let figures = RustCore.ask(Envelope(rule: rule), answering: [ResourceFigure?].self),
            figures.count == held.count
        else {
            return held
        }
        return figures
    }
}

extension SessionAttentionCounts {
    public init(sessions: some Collection<SessionSnapshot>) {
        let rule = Rule(rule: "counts", sessions: sessions.map(FactsSession.init))
        guard let counts = RustCore.ask(Envelope(rule: rule), answering: Counts.self) else {
            self = .empty
            return
        }
        self.init(
            needsPerson: counts.needsPerson, working: counts.working, done: counts.done, quiet: counts.quiet)
    }
}

extension SessionPhase {
    /// What this phase means to a person, in the states worth acting on.
    public var attention: SessionAttention { vocabulary.attention[self] ?? .quiet }

    /// Whether the session says work is under way right now: the phases where quiet means nothing
    /// by itself, since a build runs for minutes without a word.
    public var claimsWork: Bool { vocabulary.claimsWork.contains(self) }

    /// Whether the row's age says something, and so is worth a tick.
    public var tracksFreshness: Bool { vocabulary.tracksFreshness.contains(self) }
}

extension SessionAttention {
    /// The states a person is shown, in the order everything that lists them reads them: the
    /// menu bar's cells, the summary line, the menu's choice of which sessions it lists.
    public static let counted: [SessionAttention] = vocabulary.counted
}

extension SessionBlock {
    /// The order a fresh install shows the blocks in.
    public static let defaultOrder: [SessionBlock] = SettingsWindowCore.orderDefaults().blocks
        .compactMap(SessionBlock.init(rawValue:))
}

private let vocabulary = Vocabulary(
    RustCore.require(Envelope(rule: Rule(rule: "vocabulary")), answering: VocabularyForm.self))

private struct Vocabulary {
    let attention: [SessionPhase: SessionAttention]
    let claimsWork: Set<SessionPhase>
    let tracksFreshness: Set<SessionPhase>
    let counted: [SessionAttention]

    init(_ form: VocabularyForm) {
        attention = Dictionary(form.phases.map { ($0.phase, $0.attention) }, uniquingKeysWith: { $1 })
        claimsWork = Set(form.phases.filter(\.claimsWork).map(\.phase))
        tracksFreshness = Set(form.phases.filter(\.tracksFreshness).map(\.phase))
        counted = form.counted
    }
}

private struct VocabularyForm: Decodable {
    struct Phase: Decodable {
        let phase: SessionPhase
        let attention: SessionAttention
        let claimsWork: Bool
        let tracksFreshness: Bool
    }
    let phases: [Phase]
    let counted: [SessionAttention]
}

private struct Counts: Decodable {
    let needsPerson, working, done, quiet: Int
}

private struct Envelope: Encodable {
    let op = "sessionFactsRule"
    let rule: Rule
}

private struct Rule: Encodable {
    let rule: String
    var sessions: [FactsSession]?
    var includingHeadlessRuns: Bool?
    var held: [ResourceFigure?]?
}

private struct FactsSession: Encodable {
    let id: String
    let source: AgentSource
    let phase: SessionPhase
    let hasOpenCodexQuestion: Bool
    let clientKind: SessionClientKind?
    let threadKind: SessionThreadKind?
    let agentProcessID: Int32?
    let sharedHostProcessID: Int32?
    let viewerProcessID: Int32?
    let continuedBy: [String]?

    init(_ session: SessionSnapshot) {
        id = session.id
        source = session.source
        phase = session.phase
        hasOpenCodexQuestion = session.pendingCodexQuestions?.isEmpty == false
        clientKind = session.clientKind
        threadKind = session.threadKind
        agentProcessID = session.agentProcessID
        sharedHostProcessID = session.sharedHostProcessID
        viewerProcessID = session.viewerProcessID
        continuedBy = session.continuedBy
    }
}
