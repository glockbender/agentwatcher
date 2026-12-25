import AgentWatchCore
import AgentWatchCoreBridge
import AgentWatchLookup
import AppKit

/// Owns everything about the set of live sessions: ingesting events, watching for their
/// death, retiring the ones that ended, and publishing the result.
///
/// Split out of `AppDelegate` because that class cannot be instantiated in a test, and the
/// rules here — which sessions still have a watcher, when the sweep has anything to do —
/// are exactly the kind that go wrong quietly. `AppDelegate` keeps the menus and windows.
///
/// This stays in the application target on purpose; ADR-0007 says why, and the ordering
/// rules a reader might come here looking for moved to the engine with `receive`.
@MainActor
final class SessionSupervisor {
    /// How often the sweep runs while there is something for it to do, as the core sets it.
    static let maintenanceInterval = SupervisorCore.timings.maintenanceInterval

    private var engine = SessionStateEngine()
    private(set) var maintenanceTimer: Timer?
    /// Claude's plan limits from Claude Code's own snapshot and a rare run of it. `nil` in
    /// tests, which must never read the real `.claude.json` or start the real Claude Code.
    private let claudeUsage: ClaudeUsageFeed?
    private let settings: WidgetSettingsStore
    private let onChange: ([SessionSnapshot], [AgentUsageLimits]) -> Void
    private let onNotableEvent: (String) -> Void
    private let now: () -> Date
    private let heard: AgentHeardStore
    private let history: SessionHistoryStore
    /// How the app finds agents nobody has told it about. Injected so the rules around it
    /// can be exercised without a machine that happens to be running one; `nil` asks the
    /// machine, reading the records of every folder the agents are known to keep.
    private let liveAgentProcessesOverride: (() -> [DiscoveredAgentProcess]?)?
    /// When a process started, asked of the system. Injected for the same reason, and used
    /// for one thing: half the identity of a pairing, since macOS reuses process numbers.
    private let agentProcessStartedAt: (Int32) -> Date?
    /// Whether an agent still has the terminal it was started in, asked of the kernel.
    /// Injected like the two above: the state it looks for — a terminal closed while its
    /// agent stayed behind — is not one a test machine can be relied on to be in.
    private let terminalState: (Int32) -> AgentProcessLocator.TerminalState?
    /// The terminal device an agent holds on its own descriptors.
    private let terminalDevicePath: (Int32) -> String?
    /// Discards the output waiting in a terminal, which is what ends an agent that hangs
    /// without one. Injected so a test never flushes a real terminal.
    private let releaseTerminal: (String) -> Bool
    /// The processes a hang-up of an agent's terminal reaches: the agent, its shell and the
    /// `login` above it.
    private let terminalProcessChain: (Int32) -> [Int32]
    /// Sends those processes the hang-up their closed tab never did. Injected so a test
    /// never signals a real process.
    private let hangUp: ([Int32]) -> Bool
    /// Asks a headless run to stop. Injected for the same reason.
    private let terminate: (Int32) -> Bool
    /// What a click asks of the session's host, and the question asked again before a
    /// hang-up. `nil` asks the host registry; a test answers instead, because the process
    /// running it may well be in a Ghostty tab, and the registry would ask that Ghostty.
    private let focusHost: ((SessionSnapshot, [String]) -> SessionHostRegistry.FocusOutcome)?
    private let tabIsGoneWithTerminalKept: ((SessionSnapshot, [String]) -> Bool)?
    /// Told of every attempt to mark a row as having lost its terminal, with the marked row or
    /// `nil` when the engine changed nothing; for the click fixture, which records each step.
    var observeMark: ((SessionSnapshot?) -> Void)?
    /// Whether an application holds a session, in place of asking the running system; for the
    /// click fixture, whose processes are invented.
    var hasApplication: ((SessionSnapshot) -> Bool)?
    private lazy var hostRegistry = SessionHostRegistry(
        claudeHome: claudeHome,
        extraClaudeFolders: { [weak self] in self?.agentFolders.extraFolders(for: .claude) ?? [] },
        onAgentProcessExit: { [weak self] sessionID in
            self?.handleAgentProcessExit(sessionID: sessionID)
        },
        onViewerProcessExit: { [weak self] sessionID in
            self?.handleViewerProcessExit(sessionID: sessionID)
        },
        transcriptOfSession: { [weak self] snapshot in
            self?.transcriptOfSession(snapshot)
        },
        clientsOfThread: { [weak self] snapshot in
            self?.codexClients(of: snapshot) ?? []
        }
    )

    /// Claude Code's own folder under the home this app was given, where it keeps a record of
    /// every process it runs.
    private var claudeHome: URL {
        AgentFolders.defaultFolder(for: .claude, home: home)
    }

    /// Every folder each agent keeps its files in: the default ones under `home`, and the ones
    /// a person listed. Asked again on every use, so a folder added in Tooling counts from the
    /// next event, read or click.
    private var agentFolders: AgentFolders {
        AgentFolders(home: home, extra: extraAgentFolders())
    }

    /// The transcript a click on a Codex thread needs, for the thread's identifier in its name.
    ///
    /// The watcher's, when it found one. Otherwise looked for now, once for this click: the
    /// watcher reads only rows whose quiet might end without a hook, so a row at rest — the
    /// usual row to click, a finished turn — may never have had its file found. Both of
    /// Codex's folders are searched, because a thread archived in ChatGPT.app takes its file
    /// with it and its row stays. On the main thread, which the locator warns against for a
    /// timer: a click is one search of a person's history, 77 ms for 2049 Claude transcripts in
    /// a debug build (`TranscriptLocator`).
    func transcriptOfSession(_ snapshot: SessionSnapshot) -> URL? {
        if let found = transcripts.transcriptURL(forSessionWithID: snapshot.id) {
            return found
        }
        let roots = TranscriptLocator.roots(for: snapshot.source, in: agentFolders).flatMap { root in
            snapshot.source == .codex ? [root, TranscriptLocator.codexArchivedSessions(inRoot: root)] : [root]
        }
        return TranscriptLocator.locate(
            sessionLabel: snapshot.facts.transcriptLabel, source: snapshot.source, roots: roots)
    }

    /// The `codex` programs in terminals that may be showing a thread of the shared server, asked
    /// at the click or the hover. The thread's folder is read from its transcript, so with
    /// transcripts not read only a client asked by name to resume the thread is known.
    private func codexClients(of snapshot: SessionSnapshot) -> [Int32] {
        let programs = codexProgramsNow()
        guard !programs.isEmpty else {
            return []
        }
        return SupervisorCore.codexClients(
            of: snapshot, folder: codexFolder(of: snapshot)?.path, among: programs) ?? []
    }

    /// The menu asks for every row as it opens, and one look at the machine takes 17 ms among
    /// 1074 processes in a debug build: the rows of one opening share it.
    private func codexProgramsNow() -> [CodexTerminalProgram] {
        let now = ContinuousClock.now
        if let seen = codexProgramsSeen, now - seen.at < .seconds(1) {
            return seen.programs
        }
        let programs = CodexTerminalPrograms.running()
        codexProgramsSeen = (now, programs)
        return programs
    }

    /// Read once for a thread: it is the first record of the transcript, which never changes.
    private func codexFolder(of snapshot: SessionSnapshot) -> URL? {
        guard settings.transcriptPollInterval != nil else {
            return nil
        }
        let now = ContinuousClock.now
        // An open card asks every second, and a search that finds nothing costs what one that
        // finds does: `transcriptOfSession`.
        if let known = codexFolders[snapshot.id], known.folder != nil || now - known.at < .seconds(5) {
            return known.folder
        }
        let folder = transcriptOfSession(snapshot).flatMap { transcript in
            ProjectSessionLookup.codexFolder(
                transcript: transcript, sessionLabel: snapshot.facts.transcriptLabel, files: .live)
        }
        codexFolders[snapshot.id] = (now, folder)
        return folder
    }

    private var codexProgramsSeen: (at: ContinuousClock.Instant, programs: [CodexTerminalProgram])?
    private var codexFolders: [String: (at: ContinuousClock.Instant, folder: URL?)] = [:]

    private(set) lazy var transcripts = TranscriptWatcher(
        settings: settings,
        home: home,
        extraAgentFolders: extraAgentFolders,
        now: now,
        onCodexUsage: { [weak self] in self?.publish() },
        onUpdates: { [weak self] updates in
            self?.applyTranscript(updates)
        }
    )

    /// Claude Code's own record of a process, watched only while that session is being asked
    /// something. It reports the one moment no hook and no transcript does — the dialog is
    /// gone — and nothing else.
    private(set) lazy var sessionRecords = SessionRecordWatcher(
        claudeHome: claudeHome,
        extraClaudeFolders: { [weak self] in self?.agentFolders.extraFolders(for: .claude) ?? [] },
        startTime: agentProcessStartedAt,
        onStatus: { [weak self] sessionID, status in
            self?.applySessionRecord(status, toSessionWithID: sessionID)
        }
    )
    private let home: URL
    /// The folders a person added beside each agent's default one, by agent, as paths.
    private let extraAgentFolders: () -> [AgentSource: [String]]
    private let workspaceNotifications: NotificationCenter

    init(
        settings: WidgetSettingsStore,
        home: URL = AgentWatchPaths.homeDirectory(),
        extraAgentFolders: @escaping () -> [AgentSource: [String]] = { [:] },
        heard: AgentHeardStore = AgentHeardStore(),
        history: SessionHistoryStore,
        workspaceNotifications: NotificationCenter = NSWorkspace.shared.notificationCenter,
        now: @escaping () -> Date = { .now },
        liveAgentProcesses: (() -> [DiscoveredAgentProcess]?)? = nil,
        agentProcessStartedAt: @escaping (Int32) -> Date? = AgentProcessLocator.startTime(of:),
        terminalState: @escaping (Int32) -> AgentProcessLocator.TerminalState? = AgentProcessLocator.terminalState(of:),
        terminalDevicePath: @escaping (Int32) -> String? = AgentProcessLocator.terminalDevicePath(of:),
        releaseTerminal: @escaping (String) -> Bool = ClosedTerminal.discardUnreadOutput(devicePath:),
        terminalProcessChain: @escaping (Int32) -> [Int32] = AgentProcessLocator.terminalProcessChain(from:),
        hangUp: @escaping ([Int32]) -> Bool = ClosedTerminal.hangUp(processIDs:),
        terminate: @escaping (Int32) -> Bool = HeadlessRun.terminate(processID:),
        focusHost: ((SessionSnapshot, [String]) -> SessionHostRegistry.FocusOutcome)? = nil,
        tabIsGoneWithTerminalKept: ((SessionSnapshot, [String]) -> Bool)? = nil,
        claudeUsage: ClaudeUsageFeed? = nil,
        onChange: @escaping ([SessionSnapshot], [AgentUsageLimits]) -> Void,
        onNotableEvent: @escaping (String) -> Void
    ) {
        self.settings = settings
        self.home = home
        self.extraAgentFolders = extraAgentFolders
        self.workspaceNotifications = workspaceNotifications
        self.heard = heard
        self.history = history
        self.now = now
        self.liveAgentProcessesOverride = liveAgentProcesses
        self.agentProcessStartedAt = agentProcessStartedAt
        self.terminalState = terminalState
        self.terminalDevicePath = terminalDevicePath
        self.releaseTerminal = releaseTerminal
        self.terminalProcessChain = terminalProcessChain
        self.hangUp = hangUp
        self.terminate = terminate
        self.focusHost = focusHost
        self.tabIsGoneWithTerminalKept = tabIsGoneWithTerminalKept
        self.claudeUsage = claudeUsage
        self.onChange = onChange
        self.onNotableEvent = onNotableEvent
        engine.setAgentProcesses(history.rememberedAgentProcesses)
    }

    var sessions: [SessionSnapshot] {
        orderedSnapshots()
    }

    /// The newest dated quota read from a default Codex profile transcript during this launch.
    private var defaultCodexUsage: AgentUsageLimits? {
        settings.transcriptPollInterval == nil ? nil : transcripts.defaultCodexUsage
    }

    /// What each agent's account has left, as the widget shows it under the divider and the menu
    /// under its summary: Claude's as the engine holds it, Codex's as its chats' files say.
    ///
    /// Read directly as well as published, so a redraw that no event asked for — a tooling
    /// change, say — can assemble the widget's whole state without waiting for one.
    var usageLimits: [AgentUsageLimits] {
        engine.usageLimitsBySource.values + [defaultCodexUsage].compactMap { $0 }
    }

    /// Whether the maintenance timer is currently running.
    ///
    /// Exposed because `AGENTS.md` forbids polling while there is nothing to poll for, and
    /// an invariant nothing can observe is an invariant nothing can hold you to.
    var isPolling: Bool {
        maintenanceTimer != nil
    }

    func start() {
        workspaceNotifications.addObserver(
            self,
            selector: #selector(agentApplicationTerminated(_:)),
            name: NSWorkspace.didTerminateApplicationNotification,
            object: nil
        )
        // A Mac that slept through an agent starting or ending wakes up with a stale list,
        // and waking is a notification rather than a poll.
        workspaceNotifications.addObserver(
            self,
            selector: #selector(systemDidWake(_:)),
            name: NSWorkspace.didWakeNotification,
            object: nil
        )
        restoreRememberedSessions()
        discoverAgentProcesses()
    }

    /// Puts back the sessions the last launch knew about.
    ///
    /// Only the ones something can still vouch for: a row nothing will ever retire is worse
    /// than a missing one, because it claims a session is there and no event will ever
    /// contradict it. What comes back carries no phase — see the core's `history` —
    /// so the first real hook is still what says what the session is doing.
    private func restoreRememberedSessions() {
        let remembered = history.remembered
        guard !remembered.isEmpty else {
            return
        }

        let restored = engine.restore(remembered.filter { hostRegistry.isHostAlive($0) })
        for remembered in restored {
            // Vouched for again like the agent itself: a terminal closed while the app was
            // down is no viewer, and the file's word for it would point the click at nothing.
            let snapshot = refreshViewer(
                of: remembered, engine.viewerQuestion(forSessionWithID: remembered.id, evenIfKnown: true))
            // The same call an event makes, and for the same reason: this is what will report
            // the session's death. Without it a restored row could never leave — its phase
            // claims no work, so the sweep has nothing to demote and nothing to retire.
            hostRegistry.associate(snapshot)
            // A restored session may have no pairing on record — a file written before
            // pairings existed has none — and restoring it has just proved the process is
            // the one this session was last seen in, which is all a pairing claims.
            rememberAgentProcess(of: snapshot)
        }
        // Published even when nothing came back, because this is also what rewrites the file
        // without the sessions that did not: their agents are gone, and the next launch has no
        // reason to ask about them again.
        publish()
        // After publishing, because this is the one thing the memory cannot hold: how long ago
        // the session actually did something. The one phase it can move is a remembered wait,
        // and only by the session's own evidence — see `catchUp` and `confirmRememberedWait`.
        let waits = engine.rememberedWaitsAwaitingEvidence
        let asked = transcripts.catchUp(sessions: restored, waits: waits)
        // A wait nobody answers keeps its row at `no signal` for good, so those of the sessions the
        // reader declined are given up.
        engine.giveUpUnreadWaits(read: asked)
        say(.restored(restored: restored.count, remembered: remembered.count))
    }

    private func say(_ note: SupervisorLogCore.Note) {
        SupervisorLogCore.line(note).map(onNotableEvent)
    }

    func stop() {
        maintenanceTimer?.invalidate()
        maintenanceTimer = nil
        transcripts.stop()
        sessionRecords.stop()
        workspaceNotifications.removeObserver(self)
    }

    /// Whether any session's record is being watched right now.
    ///
    /// Exposed for the reason `isPolling` is: nothing is watched while nothing waits, and an
    /// invariant nothing can observe is an invariant nothing can hold you to.
    var isWatchingSessionRecords: Bool {
        sessionRecords.isWatching
    }

    /// Whether a transcript is being read right now, for the menu to say so plainly.
    var isReadingTranscripts: Bool {
        transcripts.isPolling
    }

    /// When the transcript is next due to be read.
    ///
    /// Exposed only so a test can see that an event actually moved the schedule. The rule
    /// lives in the core (`read_schedule`); what this proves is that the reader is told.
    var nextTranscriptReadAt: Date? {
        transcripts.nextReadAt
    }

    /// How many sessions the transcript reader currently has a complaint about.
    var faultedSessionCount: Int {
        engine.snapshots.values.filter { $0.monitoringFault != nil }.count
    }

    /// Picks up a changed poll interval, including one that turned reading off.
    func transcriptSettingsChanged() {
        transcripts.settingsChanged()
    }

    func transcriptFoldersChanged() {
        transcripts.foldersChanged()
    }

    /// Without an answer a click is offered nothing.
    func reach(for snapshot: SessionSnapshot) -> SessionReach {
        asked({ ClickCore.reach(snapshot, after: $0) }, about: snapshot)
            .map { SessionReach($0.0.reach) } ?? .nowhere
    }

    /// Whether the question to end the agent still holds for `session`, `nil` when it has gone.
    func endAgentQuestionHolds(for session: SessionSnapshot?) -> Bool {
        asked({ ClickCore.endAgentQuestionHolds(session, after: $0) }, about: session)?.0.holds ?? false
    }

    /// Menu lines keep their wording while the session can change, so the click is answered
    /// from the session as it is now. A line ends nothing either: a broken session's click
    /// asks, like its row's (ADR-0013).
    @discardableResult
    func focusSession(id: String, requireDesktopLink: Bool = false) -> SessionClick {
        coreClick(
            on: sessions.first(where: { $0.id == id }), id: id, menu: true, requireDesktopLink: requireDesktopLink)
    }

    /// A click that reached nothing is said out loud rather than swallowed.
    ///
    /// The row always answers a click, so "nothing happened" is a state a person can now
    /// arrive at, and an app whose whole job is noticing things should not be silent about
    /// its own. The card said as much before the click; this is the record afterwards.
    ///
    /// A broken session's click ends nothing by itself: it answers with the question, and
    /// `endAgent` carries out a yes (ADR-0013).
    @discardableResult
    func focus(_ snapshot: SessionSnapshot, requireDesktopLink: Bool = false) -> SessionClick {
        coreClick(on: snapshot, id: snapshot.id, menu: false, requireDesktopLink: requireDesktopLink)
    }

    /// The click as the core decides it: each step it asks for is taken here and sent back with
    /// the rest, until it answers with the click (ADR-0050). A refusal ends the click there, and is
    /// said: a click that did nothing without a word looks like one the app never got.
    private func coreClick(
        on snapshot: SessionSnapshot?, id: String, menu: Bool, requireDesktopLink: Bool
    ) -> SessionClick {
        var steps: [ClickCore.Step] = []
        while true {
            let answer =
                menu
                ? ClickCore.menuClick(snapshot, after: steps)
                : snapshot.flatMap { ClickCore.click($0, after: steps) }
            switch answer {
            case .done(let click, let notes)?:
                notes.forEach(onNotableEvent)
                return SessionClick(click)
            case .needs(let question)? where steps.count < ClickRules.mostSteps:
                guard let snapshot else { break }
                steps.append(take(question, for: snapshot, requireDesktopLink: requireDesktopLink))
                continue
            case .needs?, nil:
                break
            }
            let refusal =
                steps.isEmpty
                ? "the core refused the click; nothing was done"
                : "the core stopped answering the click; nothing more was done"
            onNotableEvent("\(SupervisorLogRules.label(sessionID: id)) · \(refusal)")
            return .nothingRaised
        }
    }

    /// Takes the step a click asks for: answers a question about a process, or acts.
    private func take(
        _ question: ClickCore.Question, for snapshot: SessionSnapshot, requireDesktopLink: Bool
    ) -> ClickCore.Step {
        if let step = look(question, for: snapshot) {
            return step
        }
        switch question {
        case .markTerminalClosed:
            let marked = markTerminalClosed(snapshot.id)
            if marked != nil { publish() }
            return .markTerminalClosed(session: marked)
        case .focusHost:
            let otherNames = otherSessionNames(than: snapshot)
            let outcome =
                focusHost?(snapshot, otherNames)
                ?? hostRegistry.focus(snapshot, otherSessionNames: otherNames, requireDesktopLink: requireDesktopLink)
            return .focusHost(raised: outcome.raised, tab: outcome.tab)
        case .startedAt, .terminalState, .terminalDevicePath, .terminalProcessChain, .tabIsGoneWithTerminalKept,
            .hasApplication:
            preconditionFailure("answered by look")
        }
    }

    /// Answers a question that only asks; `nil` for one that would act, which a rule that only
    /// asks must never put.
    private func look(_ question: ClickCore.Question, for snapshot: SessionSnapshot) -> ClickCore.Step? {
        switch question {
        case .startedAt(let processID):
            return .startedAt(processID: processID, at: agentProcessStartedAt(processID))
        case .terminalState(let processID):
            return .terminalState(
                processID: processID, state: terminalState(processID).map(ClickCore.TerminalState.init))
        case .terminalDevicePath(let processID):
            return .terminalDevicePath(processID: processID, path: terminalDevicePath(processID))
        case .terminalProcessChain(let processID):
            return .terminalProcessChain(processID: processID, chain: terminalProcessChain(processID))
        case .tabIsGoneWithTerminalKept:
            return .tabIsGoneWithTerminalKept(gone: tabIsGone(snapshot))
        case .hasApplication:
            return .hasApplication(has: holdsApplication(snapshot))
        case .markTerminalClosed, .focusHost:
            return nil
        }
    }

    private func tabIsGone(_ snapshot: SessionSnapshot) -> Bool {
        let otherNames = otherSessionNames(than: snapshot)
        return tabIsGoneWithTerminalKept?(snapshot, otherNames)
            ?? hostRegistry.tabIsGoneWithTerminalKept(snapshot, otherSessionNames: otherNames)
    }

    private func holdsApplication(_ snapshot: SessionSnapshot) -> Bool {
        hasApplication?(snapshot) ?? (hostRegistry.reach(for: snapshot) == .anApplication)
    }

    /// A rule that only asks, answered by the core: each question it puts is answered here and
    /// sent back with the rest (ADR-0050). `nil` when the core refused, or put a question that
    /// would act: nothing was done either way.
    private func asked<Result>(
        _ ask: ([ClickCore.Step]) -> ClickCore.Reply<Result>?, about snapshot: SessionSnapshot?
    ) -> (Result, notes: [String])? {
        var steps: [ClickCore.Step] = []
        while steps.count < ClickRules.mostSteps {
            switch ask(steps) {
            case .done(let result, let notes)?:
                return (result, notes)
            case .needs(let question)?:
                guard let snapshot else { return nil }
                guard let step = look(question, for: snapshot) else {
                    // The two sides disagree about what the rule is; a debug build says so.
                    assertionFailure("The core asked a rule that only asks to act: \(question)")
                    return nil
                }
                steps.append(step)
            case nil:
                return nil
            }
        }
        return nil
    }

    /// Ends the agent of a broken session or a headless run, once the person who clicked has
    /// said yes, and takes its row away when the session closes.
    func endAgent(ofSessionWithID id: String) {
        let session = engine.snapshots[id]
        guard let (answer, notes) = asked({ ClickCore.endAgent(id: id, session, after: $0) }, about: session) else {
            onNotableEvent(
                "\(SupervisorLogRules.label(sessionID: id)) · the core refused the answer; nothing was done")
            return
        }
        notes.forEach(onNotableEvent)
        if let ending = answer.ending, let session, carryOut(AgentEnding(ending), for: session) {
            engine.removeWhenClosed(id: id)
        }
    }

    /// Carries out the way to end an agent the rules chose, and says how it went.
    ///
    /// The core asks everything again before it chooses (`session_reach::end_agent`), because the
    /// finding that marked the row may be minutes old: the agent may have gone since, and its
    /// terminal been handed to somebody's new tab, whose output this must never throw away. The
    /// row is not touched here: the agent's exit, a moment later, is reported by the watch on its
    /// process like any other, and `endAgent` has it taken away then.
    private func carryOut(_ ending: AgentEnding, for snapshot: SessionSnapshot) -> Bool {
        switch ending {
        case .terminate(let processID): sendTerminate(processID, for: snapshot)
        case .discardOutput(let devicePath): discardOutput(at: devicePath, for: snapshot)
        case .hangUp(let processIDs): sendHangUp(processIDs, for: snapshot)
        }
    }

    // MARK: - Events

    /// Which of its agent's folders an event came from, as the heard store keeps it; `nil` when
    /// that is not known, and nothing is kept.
    private func reportingFolderKey(of request: HookIngressRequest) -> HeardFolder? {
        SupervisorRules.reportingFolder(
            of: request, defaultFolder: AgentFolders.defaultFolder(for: request.source, home: home))
    }

    @discardableResult
    func ingest(_ request: HookIngressRequest) -> EventEnvelope? {
        // Before anything is made of it, and regardless of whether anything can be: the
        // arrival is the fact that proves this agent's hooks reach the app, and an event that
        // is refused arrived just the same.
        if let folder = reportingFolderKey(of: request) {
            heard.record(request.source, folder: folder, at: now())
        }

        let event: EventEnvelope
        let snapshot: SessionSnapshot
        let arrival: SessionStateEngine.Arrival
        do {
            event = try RustCore.event(for: request, observedAt: now())
            arrival = try engine.land(event)
            // Whatever left as this event landed: its watcher goes with it, since the row it
            // watched is gone. The watcher the arriving session gets is installed by
            // `associate` below, keyed on its own identifier.
            for departure in arrival.change.rowsThatLeft {
                hostRegistry.forget(departure.row)
            }
            arrival.notes.forEach(onNotableEvent)
            guard let landedOn = arrival.change.row else { return event }
            snapshot = refreshViewer(of: landedOn, arrival.viewer)
        } catch {
            // Said out loud rather than dropped. This app's whole job is to notice things,
            // and until now the one thing it never reported was its own failure to understand
            // an event: no line, no counter, nothing anywhere. That also made a real question
            // unanswerable — whether a missing start was refused on arrival or never sent.
            say(.refused(source: request.source, error: error))
            return nil
        }
        // Both answered with the event: most hooks change neither.
        hostRegistry.associate(snapshot, watching: arrival.watchedProcessID)
        if arrival.hasNewPairing {
            rememberAgentProcess(of: snapshot)
        }
        // The reader is told before publishing, so the schedule is already pulled in by the
        // time `publish` hands it the session list.
        transcripts.noteHook(at: event.observedAt)
        publish()
        return event
    }

    /// Records which terminal shows a background session, asked of Claude Code's registry.
    ///
    /// `/bg` leaves the terminal it was typed in showing the session (`SessionSnapshot
    /// .viewerProcessID`), and the registry is the one place that says which: the record of
    /// the interactive process names the job as parked. The engine says when that is worth
    /// asking: on the row's own events while no viewer is known — the exit watch takes a known
    /// one away when its process ends — and on restore regardless, because the file's answer is
    /// from another launch.
    ///
    /// Said out loud when the answer changes, in the words the card will use, because a row
    /// that silently changed what a click on it does is one a person cannot check against.
    private func refreshViewer(
        of snapshot: SessionSnapshot, _ question: SessionStateEngine.ViewerQuestion?
    ) -> SessionSnapshot {
        // Without an answer the terminal known so far stands.
        guard let question, let viewing = viewing(question) else { return snapshot }
        let viewer = viewing.processID
        guard viewer != snapshot.viewerProcessID,
            let updated = engine.setViewer(processID: viewer, forSessionWithID: snapshot.id)
        else {
            return snapshot
        }
        say(viewer == nil ? .viewerGone(id: updated.id) : .viewerFound(id: updated.id))
        return updated
    }

    /// The terminal showing a background session has closed. The session runs on — its own
    /// process is what the row lives and dies with — but the window is gone, and a click on
    /// the row opens the session again rather than raising it.
    private func handleViewerProcessExit(sessionID: String) {
        guard
            engine.snapshots[sessionID]?.viewerProcessID != nil,
            let snapshot = engine.setViewer(processID: nil, forSessionWithID: sessionID)
        else {
            return
        }
        hostRegistry.associate(snapshot)
        publish()
        say(.viewerGone(id: snapshot.id))
    }

    /// Internal, not private: the click fixture marks a row with it before the click.
    func markTerminalClosed(_ id: String) -> SessionSnapshot? {
        let marked = engine.markTerminalClosed(forSessionWithID: id)
        observeMark?(marked)
        return marked
    }

    /// Asks a headless run to stop.
    private func sendTerminate(_ processID: Int32, for snapshot: SessionSnapshot) -> Bool {
        let sent = terminate(processID)
        onNotableEvent(
            sent
                ? "\(SupervisorLogRules.label(snapshot)) · asked the run (\(processID)) to stop with SIGTERM"
                : "\(SupervisorLogRules.label(snapshot)) · could not send SIGTERM to the run (\(processID))")
        return sent
    }

    /// Ends an agent that hangs without its terminal by discarding the output it waits on.
    private func discardOutput(at devicePath: String, for snapshot: SessionSnapshot) -> Bool {
        let discarded = releaseTerminal(devicePath)
        onNotableEvent(
            discarded
                ? "\(SupervisorLogRules.label(snapshot)) · discarded the output its closed terminal held; the agent should exit now"
                : "\(SupervisorLogRules.label(snapshot)) · could not discard the output in \(devicePath)")
        return discarded
    }

    /// Ends an agent whose tab Ghostty closed and kept, and the shell it was started from, with
    /// the hang-up the closed tab never sent.
    private func sendHangUp(_ processIDs: [Int32], for snapshot: SessionSnapshot) -> Bool {
        let processes = processIDs.map(String.init).joined(separator: " ")
        let sent = hangUp(processIDs)
        onNotableEvent(
            sent
                ? "\(SupervisorLogRules.label(snapshot)) · hung up its agent and shell (\(processes)), as closing the tab should have"
                : "\(SupervisorLogRules.label(snapshot)) · could not hang up every process of its closed tab (\(processes))"
        )
        return sent
    }

    /// What the other live rows of the same agent are called: a tab title carrying one of
    /// them is what shows that this agent's titles carry session names on this machine at all.
    ///
    /// The same agent's only, because each agent writes its own titles. A Claude tab carrying
    /// its name says nothing of a Codex whose `[tui].terminal_title` leaves the thread's name
    /// out, and taken as proof it would have the click offer to end a Codex that is fine.
    private func otherSessionNames(than snapshot: SessionSnapshot) -> [String] {
        engine.snapshots.values
            .filter { $0.id != snapshot.id && $0.source == snapshot.source && $0.phase != .sessionClosed }
            .compactMap { $0.title?.nonEmpty }
    }

    /// The terminal process attached to this session's job, from Claude Code's records of
    /// its processes, or `nil` when none is running.
    ///
    /// A process that runs another row's conversation is nobody's viewer. After `/bg` a
    /// person can go back to the original in that same terminal and work on there — the
    /// original speaks for itself, the copy becomes a row of its own — and whether Claude
    /// Code clears `parkedJobId` then is not measured; the record is not what settles it.
    private func viewing(_ question: SessionStateEngine.ViewerQuestion) -> BackgroundSessionCore.Viewing? {
        guard
            let place = ClaudeSessionRegistry.answeredRecord(
                ofProcess: question.processID, inFolders: agentFolders.folders(for: .claude),
                startTime: agentProcessStartedAt)
        else { return nil }
        guard case .file(let ownRecord) = place, let own = try? String(contentsOf: ownRecord, encoding: .utf8)
        else { return .byNobody }
        // The terminal `/bg` was typed in runs under the same Claude folder as the job.
        let sessions = ownRecord.deletingLastPathComponent()
        let records =
            ((try? FileManager.default.contentsOfDirectory(at: sessions, includingPropertiesForKeys: nil)) ?? [])
            .filter { $0.pathExtension == "json" }
            .compactMap { try? String(contentsOf: $0, encoding: .utf8) }
        return BackgroundSessionCore.viewer(
            ofRecord: own, among: records, runningOtherRows: question.runningOtherRows,
            startedAt: agentProcessStartedAt)
    }

    func remove(_ snapshot: SessionSnapshot) {
        guard engine.dismissSession(id: snapshot.id) != nil else {
            return
        }
        hostRegistry.forget(snapshot)
        publish()
        say(.removed(id: snapshot.id))
    }

    func resetCodexQuestionBeacon(forSessionWithID id: String) {
        guard let snapshot = engine.resetCodexQuestionBeacon(forSessionWithID: id, at: now()) else { return }
        publish()
        say(.beaconReset(id: snapshot.id))
    }

    private func handleAgentProcessExit(sessionID: String) {
        let notes = engine.agentProcessEnded(forSessionWithID: sessionID, at: now())
        guard !notes.isEmpty else {
            return
        }
        // The exit already proves the host is gone, so its registry entry is stale from this
        // moment; keeping it would leave a dead PID behind until manual dismissal.
        hostRegistry.forgetSession(id: sessionID)
        publish()
        notes.forEach(onNotableEvent)
    }

    // MARK: - Agents nobody announced

    /// Puts a row on the widget for every live agent the app has never heard from, and takes
    /// away the rows whose agent has gone.
    ///
    /// A session the app was not running for is invisible otherwise, and no event is coming
    /// to fix that: the next hook arrives with the next turn, and a session waiting for a
    /// person may never take one.
    ///
    /// Deliberately not on a timer of its own. `AGENTS.md` forbids polling while there is
    /// nothing to poll for, so this runs where the app already had a reason to look: at
    /// launch, when the Mac wakes, and when the menu is opened. The maintenance sweep calls
    /// it too, but that is a bonus rather than a trigger — the sweep runs only while some
    /// session claims work, and a widget whose only rows are discovered ones runs no sweep
    /// at all.
    ///
    /// What that leaves uncovered is an agent starting while the app runs and its hooks stay
    /// silent. The menu already says when an agent has never been heard from, which is the
    /// honest answer to that case.
    func discoverAgentProcesses() {
        // A search without an answer changes nothing: taken for an empty list, it would drop every
        // row found by its process and forget which session each agent belongs to.
        let search = liveAgentProcessesOverride ?? { AgentProcessScanner.liveAgentProcesses(in: self.agentFolders) }
        guard let live = search() else {
            return
        }
        let pairingsBefore = engine.agentProcesses
        // The core passes over a dismissed row itself, and forgets the pairings of the processes
        // that are gone.
        let change = engine.reconcileDiscoveredProcesses(live)
        // Every row, not only the ones this scan built: a session that spoke is the commoner
        // case, and until a restart the reported one was exactly that. After the reconcile,
        // so a row built a moment ago is asked too. Here because nothing announces a closed
        // terminal — the agent does not exit, so no exit watch fires — and the triggers this
        // scan already has are the ones allowed.
        let markedTerminalClosed = engine.terminalsToAsk
            .filter { terminalState($0.processID) == .lost }
            .compactMap { markTerminalClosed($0.id) }
        // A forgotten pairing is a change with no row to show for it, and it still has to
        // reach the file: publishing is the only thing that writes, and skipping it would
        // leave the list growing on disk for as long as the app kept running.
        if !change.isEmpty || !markedTerminalClosed.isEmpty || engine.agentProcesses != pairingsBefore {
            for id in change.removedIDs {
                hostRegistry.forgetSession(id: id)
            }
            for snapshot in change.added {
                // The same watch a session gets from its first hook. It is what will take
                // the row away again, and without it a row whose agent quits would sit there
                // until somebody dismissed it.
                hostRegistry.associate(snapshot)
            }
            change.notes.forEach(onNotableEvent)
            // After the arrivals, so a row found and marked by one scan reads in that order.
            for snapshot in markedTerminalClosed {
                say(.terminalClosed(id: snapshot.id))
            }
            publish()
        }
        // Outside that, because a scan that changed nothing is exactly when the last one's
        // declined catch-up gets its second chance.
        catchUpRecognisedRows()
    }

    /// Asks the transcript of every row that knows which session it is.
    ///
    /// Only those rows: the rest have no file anyone can say is theirs, which is what
    /// `DiscoveredAgentProcess` means by never guessing one.
    ///
    /// Every one of them on every scan, not only the rows this scan added, because a
    /// catch-up can be declined. A row whose silence is expected gets no scheduled reads, so
    /// a declined catch-up would leave it nameless for the whole launch. The reader asks
    /// again by itself when it declined for a read already running — at launch the restored
    /// sessions are always being read when the scan runs — but not when reading was turned
    /// off, and this is what asks once it is back on. A row that was read already holds a
    /// watch, and the reader passes over it.
    ///
    /// Called after publishing, never before: the reader drops every watch the published
    /// list does not contain, so a read asked for ahead of the list it belongs to is a read
    /// thrown away. `restoreRememberedSessions` does the same.
    private func catchUpRecognisedRows() {
        let recognised = engine.recognisedRows
        guard !recognised.isEmpty else {
            return
        }
        transcripts.catchUp(sessions: recognised)
    }

    /// Writes down which session a process is, so that a later scan or launch can recognise it.
    private func rememberAgentProcess(of snapshot: SessionSnapshot) {
        engine.rememberAgentProcess(ofSessionWithID: snapshot.id, startedAt: agentProcessStartedAt)
    }

    @objc private func systemDidWake(_ notification: Notification) {
        discoverAgentProcesses()
    }

    /// Quitting the agent's application is an observed fact. A PID check is not usable here:
    /// Codex leaves helper processes behind, so they would read as still running.
    @objc private func agentApplicationTerminated(_ notification: Notification) {
        guard
            let application = notification.userInfo?[NSWorkspace.applicationUserInfoKey] as? NSRunningApplication,
            let source = AgentSource(desktopBundleIdentifier: application.bundleIdentifier)
        else {
            return
        }

        let closed = engine.markDesktopSessionsClosed(source: source, at: now())
        guard !closed.isEmpty else {
            return
        }
        for snapshot in closed {
            hostRegistry.forget(snapshot)
        }
        publish()
        say(.desktopAppClosed(source: source, sessions: closed.count))
    }

    // MARK: - Maintenance

    /// Retires sessions the widget should stop showing, and demotes ones nobody can vouch
    /// for to "no signal".
    func runMaintenance() {
        let moment = now()
        // Free: this sweep exists only while some session claims work, and the scan costs
        // about a millisecond. It is not what makes discovery work — see
        // `discoverAgentProcesses` for the triggers that do.
        discoverAgentProcesses()
        tickClaudeUsage()
        // Without an answer nobody is called silent: the next sweep asks again.
        let disconnected =
            externallyWatchedSessionIDs().map { watched in
                engine.markUnwatchedSessionsDisconnected(
                    now: moment, after: SupervisorCore.timings.disconnectAfter, watchedSessionIDs: watched)
            } ?? []
        let retired: [String] =
            switch settings.closedSessionRetention {
            case .manual: []
            case let .after(seconds): engine.removeExpiredClosedSessions(now: moment, retention: seconds)
            }

        guard !disconnected.isEmpty || !retired.isEmpty else {
            updateMaintenanceTimer()
            return
        }
        for id in retired {
            hostRegistry.forgetSession(id: id)
        }
        for snapshot in disconnected {
            say(.noSignal(id: snapshot.id))
        }
        publish()
    }

    private func tickClaudeUsage() {
        claudeUsage?.tick(
            knownLimitsObservedAt: { [weak self] in self?.engine.usageLimitsBySource[.claude]?.observedAt },
            claudeIsWorking: Self.claudeIsWorking(engine.snapshots.values),
            deliver: { [weak self] limits in self?.applyUsageLimits(limits) }
        )
    }

    /// A person's Claude session is spending the plan right now. A headless run is left out:
    /// it is some program's, and the app's own usage run would otherwise justify itself.
    static func claudeIsWorking(_ sessions: some Collection<SessionSnapshot>) -> Bool {
        SupervisorRules.claudeIsWorking(sessions)
    }

    /// Limits found outside an event — Claude Code's snapshot or the app's own run of it.
    func applyUsageLimits(_ limits: AgentUsageLimits) {
        if engine.mergeUsageLimits(limits) {
            publish()
        }
    }

    /// Whether the sweep has anything it could act on.
    ///
    /// Keyed on work, not on sessions: a finished session sitting in `completed`, or a closed
    /// one under "keep until dismissed", can never produce work, and waking every fifteen
    /// seconds for it would be polling in the resting state.
    static func hasMaintenanceWork(
        sessions: some Collection<SessionSnapshot>,
        retention: ClosedSessionRetention
    ) -> Bool {
        SupervisorRules.hasMaintenanceWork(sessions: sessions, retention: retention)
    }

    /// Sessions whose death some watcher will report on its own: a live process-exit watch,
    /// or a desktop application that is running now and will announce its own termination.
    /// A desktop session whose application is already gone is deliberately not counted —
    /// nothing is left to send that notification. `nil` when the core did not say which
    /// sessions an application vouches for.
    ///
    /// One lookup per bundle identifier, not one per session: the answer is the same for
    /// every session of a source, and this runs on the maintenance sweep.
    private func externallyWatchedSessionIDs() -> Set<String>? {
        var identifiers = hostRegistry.watchedSessionIDs
        var isRunning: [String: Bool] = [:]
        let sessions = Array(engine.snapshots.values)
        let facts = sessions.facts
        guard facts.count == sessions.count else { return nil }
        for (snapshot, facts) in zip(sessions, facts) where facts.isAppsOwn {
            guard let bundleIdentifier = snapshot.source.desktopBundleIdentifier else {
                continue
            }
            let running =
                isRunning[bundleIdentifier]
                ?? !NSRunningApplication.runningApplications(withBundleIdentifier: bundleIdentifier).isEmpty
            isRunning[bundleIdentifier] = running
            if running {
                identifiers.insert(snapshot.id)
            }
        }
        return identifiers
    }

    // MARK: - Claude Code's own record of the session

    /// Claude Code says the session is no longer waiting for anybody.
    ///
    /// The only thing this can do is end a wait, and the engine enforces the rest: not a
    /// Codex row, not a row that is not waiting, and not a status from before the dialog
    /// opened — `PermissionRequest` reaches this app before the dialog is on screen, so the
    /// record still says `busy` at that moment.
    private func applySessionRecord(_ status: ClaudeSessionStatus, toSessionWithID sessionID: String) {
        guard let snapshot = engine.apply(status, toSessionWithID: sessionID) else {
            return
        }
        say(.dialogGone(id: snapshot.id))
        publish()
    }

    // MARK: - The transcript

    /// Folds one poll's worth of transcript into the sessions.
    ///
    /// Both sources run in parallel and nearly always agree, so only a disagreement is
    /// logged: a fact the transcript delivered that the hooks did not. Logging the agreements
    /// too would bury the handful of lines this exists to produce.
    ///
    /// Reachable from a test rather than private, for the same reason `isPolling` is: this
    /// is where the two sources meet, and a rule nothing can observe is a rule nothing can
    /// hold you to.
    func applyTranscript(_ updates: [TranscriptUpdate]) {
        let (changed, notes) = engine.apply(updates)
        notes.forEach(onNotableEvent)
        guard changed else {
            return
        }
        publish()
    }

    func publish() {
        // First, so nothing that reads the rows ever sees the closed row of a session whose
        // agent a person asked to end.
        removeRowsEndedOnRequest()
        let snapshots = orderedSnapshots()
        // The waits go with the snapshots, because a row under check says `no signal` while
        // the file still has to remember what it is waiting for. Without them a publish
        // during the check — and `restoreRememberedSessions` makes one — writes the demoted
        // row and the wait is gone before its transcript has answered.
        history.update(
            snapshots,
            awaiting: engine.rememberedWaitsAwaitingEvidence,
            agentProcesses: engine.agentProcesses,
            at: now()
        )
        onChange(snapshots, usageLimits)
        updateMaintenanceTimer()
        transcripts.update(sessions: snapshots)
        sessionRecords.update(sessions: snapshots)
    }

    /// The rows the engine takes away because their agent ended as asked
    /// (`SessionStateEngine.takeRowsEndedAsAsked`), with what the app holds on them.
    private func removeRowsEndedOnRequest() {
        for row in engine.takeRowsEndedAsAsked() {
            hostRegistry.forget(row)
            say(.endedAsAsked(id: row.id))
        }
    }

    /// Sorted, because `snapshots` is a dictionary and its order changes on rehash. The
    /// widget skips a report equal to the one before it — that is what keeps the row under
    /// the pointer alive — and an unordered list would report a change on every rehash.
    private func orderedSnapshots() -> [SessionSnapshot] {
        engine.snapshots.values.sorted { $0.arrivalIndex < $1.arrivalIndex }
    }

    private func updateMaintenanceTimer() {
        guard
            Self.hasMaintenanceWork(
                sessions: engine.snapshots.values,
                retention: settings.closedSessionRetention
            )
        else {
            maintenanceTimer?.invalidate()
            maintenanceTimer = nil
            return
        }
        guard maintenanceTimer == nil else {
            return
        }

        maintenanceTimer = Timer.scheduledTimer(
            withTimeInterval: Self.maintenanceInterval,
            repeats: true
        ) { [weak self] _ in
            Task { @MainActor [weak self] in
                self?.runMaintenance()
            }
        }
    }
}
