import AgentWatchCore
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
    /// Slow on purpose. Retiring a closed session and demoting an unwatched one are both
    /// cheap and neither is time-critical.
    static let maintenanceInterval: TimeInterval = 15

    private var engine = SessionStateEngine()
    private var maintenanceTimer: Timer?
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
    private let liveAgentProcessesOverride: (() -> [DiscoveredAgentProcess])?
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
    /// Which session each live agent process is, by process number.
    ///
    /// Written down the moment a hook tells the app both halves, kept across restarts, and
    /// dropped as soon as the process is gone. It is the only honest way back from a running
    /// process to the session it is: a session's row leaves the app long before its agent
    /// stops — dismissed by hand, or swept after a silence — and without this pairing the
    /// next scan can only put up a row with no name, for a session whose name has been in
    /// its transcript all along.
    private lazy var sessionsByAgentProcess: [Int32: RememberedAgentProcess] = Dictionary(
        history.rememberedAgentProcesses.map { ($0.processID, $0) },
        uniquingKeysWith: { first, _ in first }
    )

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
    /// timer: a click is one search of a few hundred names, 3 to 23 ms when the locator was measured.
    func transcriptOfSession(_ snapshot: SessionSnapshot) -> URL? {
        if let found = transcripts.transcriptURL(forSessionWithID: snapshot.id) {
            return found
        }
        let roots = TranscriptLocator.roots(for: snapshot.source, in: agentFolders).flatMap { root in
            snapshot.source == .codex ? [root, TranscriptLocator.codexArchivedSessions(inRoot: root)] : [root]
        }
        return TranscriptLocator.locate(sessionLabel: snapshot.transcriptLabel, source: snapshot.source, roots: roots)
    }

    private lazy var transcripts = TranscriptWatcher(
        settings: settings,
        home: home,
        extraAgentFolders: extraAgentFolders,
        now: now,
        onUpdates: { [weak self] updates in
            self?.applyTranscript(updates)
        }
    )

    /// Claude Code's own record of a process, watched only while that session is being asked
    /// something. It reports the one moment no hook and no transcript does — the dialog is
    /// gone — and nothing else.
    private lazy var sessionRecords = SessionRecordWatcher(
        claudeHome: claudeHome,
        extraClaudeFolders: { [weak self] in self?.agentFolders.extraFolders(for: .claude) ?? [] },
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
        liveAgentProcesses: (() -> [DiscoveredAgentProcess])? = nil,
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
    }

    var sessions: [SessionSnapshot] {
        orderedSnapshots()
    }

    /// The newest dated quota read from a default Codex profile transcript during this launch.
    var defaultCodexUsage: AgentUsageLimits? {
        settings.transcriptPollInterval == nil ? nil : transcripts.defaultCodexUsage
    }

    /// What each agent's account has left, as the widget shows it under the divider.
    ///
    /// Read directly as well as published, so a redraw that no event asked for — a tooling
    /// change, say — can assemble the widget's whole state without waiting for one.
    var usageLimits: [AgentUsageLimits] {
        Array(engine.usageLimitsBySource.values)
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
    /// contradict it. What comes back carries no phase — see `SessionHistory.remembered` —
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
            let snapshot = refreshViewer(of: remembered, evenIfKnown: true)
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
        // A wait nobody answers keeps its row at `no signal` for good, so a session the
        // reader declined is answered here instead, with the only honest answer available:
        // nothing was read, so nothing is claimed.
        for id in waits.keys where !asked.contains(id) {
            engine.confirmRememberedWait(forSessionWithID: id, evidence: nil)
        }
        onNotableEvent("restored \(restored.count) of \(remembered.count) session(s) from the last launch")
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
    /// lives in `TranscriptReadSchedule`; what this proves is that the reader is told.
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

    func reach(for snapshot: SessionSnapshot) -> SessionReach {
        // Before the host: the process tree still leads to the IDE the terminal was in, and
        // raising it would show a window with no tab left for this session.
        guard snapshot.phase != .terminalClosed else {
            return .closedTerminal(closedTerminalEnding(of: snapshot))
        }
        if snapshot.hostKind == .headless {
            return .headlessRun(headlessRunEnding(of: snapshot))
        }
        return hostRegistry.reach(for: snapshot)
    }

    /// How a click would end a headless run: by its process, while that is still the run's.
    private func headlessRunEnding(of snapshot: SessionSnapshot) -> AgentEnding? {
        guard
            snapshot.phase != .sessionClosed,
            let agentProcessID = snapshot.agentProcessID,
            SessionHostRegistry.isStillTheAgent(
                agentProcessID: agentProcessID, lastObservedAt: snapshot.lastObservedAt,
                processStartedAt: agentProcessStartedAt)
        else {
            return nil
        }
        return .terminate(processID: agentProcessID)
    }

    /// How a click would end the agent of a row marked closed, read from the kernel alone:
    /// this is asked on every hover, and a hover sends Ghostty nothing.
    private func closedTerminalEnding(of snapshot: SessionSnapshot) -> AgentEnding? {
        guard let agentProcessID = snapshot.agentProcessID else {
            return nil
        }
        switch terminalState(agentProcessID) {
        case .lost:
            return terminalDevicePath(agentProcessID).map { .discardOutput(devicePath: $0) }
        case .attached:
            // Only a click that found the tab gone marks a row whose agent still has its
            // terminal, so this is the Ghostty case. The numbers are shown for a person to
            // run by hand, so they are shown only while they are still this agent's.
            guard
                SessionHostRegistry.isStillTheAgent(
                    agentProcessID: agentProcessID, lastObservedAt: snapshot.lastObservedAt,
                    processStartedAt: agentProcessStartedAt)
            else {
                return nil
            }
            let chain = terminalProcessChain(agentProcessID)
            return chain.isEmpty ? nil : .hangUp(processIDs: chain)
        case .neverHad, nil:
            return nil
        }
    }

    /// Menu lines keep their wording while the session can change, so the click is answered
    /// from the session as it is now. A line ends nothing either: a broken session's click
    /// asks, like its row's (ADR-0013).
    @discardableResult
    func focusSession(id: String, requireDesktopLink: Bool = false) -> SessionClick {
        guard let snapshot = sessions.first(where: { $0.id == id }) else {
            onNotableEvent("Menu · the session was gone before the click; nothing to bring forward")
            return .nothingRaised
        }
        guard snapshot.phase != .sessionClosed else {
            onNotableEvent("Menu · the session ended while the menu was open; nothing was done")
            return .nothingRaised
        }
        return focus(snapshot, requireDesktopLink: requireDesktopLink)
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
        if snapshot.phase == .terminalClosed {
            return askToEndAgent(of: snapshot)
        }
        // No window to raise: what is above a run is the program that started it, and the
        // one thing a click can do for the run is end it (ADR-0021).
        if snapshot.hostKind == .headless {
            guard let ending = headlessRunEnding(of: snapshot) else {
                onNotableEvent("\(Self.label(snapshot)) · a headless run, and nothing here can end it")
                return .nothingRaised
            }
            return .asksToEndAgent(ending)
        }
        // Asked at the click as well as on a scan, because a click is exactly when a person
        // wants the answer.
        if let marked = markTerminalClosed(snapshot) {
            publish()
            onNotableEvent(Self.terminalClosedNote(for: marked))
            return askToEndAgent(of: marked)
        }
        let otherNames = otherSessionNames(than: snapshot)
        let outcome =
            focusHost?(snapshot, otherNames)
            ?? hostRegistry.focus(snapshot, otherSessionNames: otherNames, requireDesktopLink: requireDesktopLink)
        // The other way a terminal is closed with its agent left behind.
        if case let .gone(evidence) = outcome.tab {
            guard let marked = engine.markTerminalClosed(forSessionWithID: snapshot.id) else {
                onNotableEvent("\(Self.label(snapshot)) · \(evidence); nothing to bring forward")
                return .nothingRaised
            }
            publish()
            onNotableEvent("\(Self.label(marked)) · its tab is gone and the terminal kept: \(evidence)")
            return askToEndAgent(of: marked)
        }
        if !outcome.raised {
            // With the reason when there is one: a background session's click can fail on the
            // way to its terminal — no record of the process, no job in it, Ghostty declining
            // — and "nothing to bring forward" alone would hide which.
            if case .missing(let reason) = outcome.tab {
                onNotableEvent("\(Self.label(snapshot)) · \(reason); nothing to bring forward")
            } else {
                onNotableEvent("\(Self.label(snapshot)) · nothing to bring forward")
            }
        } else if case .missing(let reason) = outcome.tab {
            onNotableEvent("\(Self.label(snapshot)) · \(reason); window only")
        }
        return outcome.raised ? .raised : .nothingRaised
    }

    /// The question a broken session's click puts, or nothing when no way here can end its
    /// agent — a question whose yes could do nothing would be a lie.
    private func askToEndAgent(of snapshot: SessionSnapshot) -> SessionClick {
        guard let ending = closedTerminalEnding(of: snapshot) else {
            onNotableEvent("\(Self.label(snapshot)) · terminal closed, and nothing here can end its agent")
            return .nothingRaised
        }
        return .asksToEndAgent(ending)
    }

    /// Ends the agent of a broken session or a headless run, once the person who clicked has
    /// said yes, and takes its row away when the session closes.
    func endAgent(ofSessionWithID id: String) {
        guard let snapshot = engine.snapshots[id] else {
            onNotableEvent("\(Self.label(sessionID: id)) · the session was gone before the answer; nothing was done")
            return
        }
        if snapshot.hostKind == .headless {
            if terminateRun(of: snapshot) {
                engine.removeWhenClosed(id: id)
            }
            return
        }
        guard snapshot.phase == .terminalClosed else {
            onNotableEvent("\(Self.label(snapshot)) · no longer without its terminal; nothing was done")
            return
        }
        if releaseAgent(of: snapshot) {
            engine.removeWhenClosed(id: id)
        }
    }

    // MARK: - Events

    /// Which of its agent's folders an event came from, as the heard store keeps it.
    ///
    /// A label the default folder also has is the default folder, and so is no label: a sender
    /// that predates the field ran from there, since nothing else was supported then. A label
    /// nobody listed is kept as it is, so a folder added later already knows it was heard.
    private func reportingFolderKey(of request: HookIngressRequest) -> HeardFolder {
        guard
            let label = HookIngressRequest.sanitizedFolderLabel(request.agentFolderLabel),
            label != AgentFolders.label(of: AgentFolders.defaultFolder(for: request.source, home: home))
        else {
            return .default
        }
        return .listed(label: label)
    }

    @discardableResult
    func ingest(_ request: HookIngressRequest) -> EventEnvelope? {
        // Before anything is made of it, and regardless of whether anything can be: the
        // arrival is the fact that proves this agent's hooks reach the app, and an event that
        // is refused arrived just the same.
        heard.record(request.source, folder: reportingFolderKey(of: request), at: now())

        let event: EventEnvelope
        var snapshot: SessionSnapshot
        do {
            event = try HookIngressProcessor.normalize(request, observedAt: now())
            let change = try engine.receive(event)
            // Whatever left as this event landed: its watcher goes with it, since the row it
            // watched is gone. The watcher the arriving session gets is installed by
            // `associate` below, keyed on its own identifier.
            for departure in change.rowsThatLeft {
                hostRegistry.forget(departure.row)
                if departure.reason == .itsProcessNowRunsAnother {
                    onNotableEvent(
                        "\(Self.label(departure.row)) · closed session dropped; its process now runs another")
                }
            }
            // Said out loud, both times. A row that never appeared is otherwise
            // indistinguishable from an event that never arrived — the one failure a monitor
            // is not allowed to have.
            guard let landedOn = change.row else {
                onNotableEvent(Self.withheldNote(for: event, withheld: change.withheld))
                return event
            }
            snapshot = landedOn
            // Not on a start that names no original: the copy's process first runs the
            // two-second session `--resume` leaves behind, and claiming the terminal for that
            // stub is a line in the log about a row retired a moment later, followed by the
            // same line for the copy. Any later hook of a row asks again.
            if event.kind != .sessionStarted || event.forkedFromSessionID != nil {
                snapshot = refreshViewer(of: snapshot)
            }
            // Said once, when it happens — a row that silently changed its process and the kind
            // of place it runs in, or that silently split in two, would be one a person cannot
            // check against. The engine says what it decided; every later event of the copy
            // lands on the row without a word.
            switch change.note {
            case let .continued(foldedOwnRow):
                let place = event.clientKind == .background ? "in the background" : "in another process"
                let folding = foldedOwnRow ? "; the copy's own row folded in" : ""
                onNotableEvent("\(Self.label(snapshot)) · continued \(place) by a copy of the session\(folding)")
            case let .released(copies, rowWasClosed):
                // Two different things, and the difference is the whole news. Either the row
                // has split — the session and its copy both run — or the copy had ended and
                // closed the row, and the session behind it turns out to be alive.
                onNotableEvent(Self.releaseNote(for: snapshot, copies: copies, rowWasClosed: rowWasClosed))
            case nil:
                // The documented mark of a copy, with nothing to join: the sender could not
                // name the original — a spelling of the arguments it does not know, or a copy
                // made without new arguments at all. Said out loud, because the alternative is
                // a second row for one conversation appearing in silence, which is the very
                // thing the rule above exists to stop.
                if event.kind == .sessionStarted, event.startedAsCopy, event.forkedFromSessionID == nil {
                    onNotableEvent(
                        "\(Self.label(snapshot)) · started as a copy of a session this app cannot name; a row of its own"
                    )
                }
            }
        } catch {
            // Said out loud rather than dropped. This app's whole job is to notice things,
            // and until now the one thing it never reported was its own failure to understand
            // an event: no line, no counter, nothing anywhere. That also made a real question
            // unanswerable — whether a missing start was refused on arrival or never sent.
            onNotableEvent("\(request.source.rawValue.capitalized) · refused \(Self.refusal(error))")
            return nil
        }
        hostRegistry.associate(snapshot)
        rememberAgentProcess(of: snapshot)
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
    /// the interactive process names the job as parked. Asked on the row's own events while
    /// no viewer is known — the exit watch takes a known one away when its process ends, and
    /// a person may open the session in a terminal again at any time — and on restore
    /// regardless, because the file's answer is from another launch. A row built from a
    /// process is left alone: it has no hooks, and its process is all it is.
    ///
    /// Said out loud when the answer changes, in the words the card will use, because a row
    /// that silently changed what a click on it does is one a person cannot check against.
    private func refreshViewer(of snapshot: SessionSnapshot, evenIfKnown: Bool = false) -> SessionSnapshot {
        guard snapshot.clientKind == .background, snapshot.discoveredProcess == nil,
            snapshot.phase != .sessionClosed
        else {
            return snapshot
        }
        guard evenIfKnown || snapshot.viewerProcessID == nil else {
            return snapshot
        }
        let viewer = viewerProcessID(of: snapshot)
        guard viewer != snapshot.viewerProcessID,
            let updated = engine.setViewer(processID: viewer, forSessionWithID: snapshot.id)
        else {
            return snapshot
        }
        onNotableEvent(
            viewer != nil
                ? "\(Self.label(updated)) · on screen in the terminal that sent it to the background; a click goes there"
                : Self.viewerGoneNote(for: updated))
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
        onNotableEvent(Self.viewerGoneNote(for: snapshot))
    }

    private static func releaseNote(for snapshot: SessionSnapshot, copies: [String], rowWasClosed: Bool) -> String {
        guard !rowWasClosed else {
            return
                "\(label(snapshot)) · reopened: the copy that closed this row had ended, and the session itself works on"
        }
        return copies.count == 1
            ? "\(label(snapshot)) · works on beside its copy; the copy is a row of its own from here on"
            : "\(label(snapshot)) · works on beside its copies; they are rows of their own from here on"
    }

    private static func withheldNote(for event: EventEnvelope, withheld: RowChange.Withholding?) -> String {
        let label = label(sessionID: SessionSnapshot.id(source: event.source, sessionLabel: event.sessionID))
        switch withheld {
        case .endedWithoutWorking:
            return "\(label) · background session ended without taking a turn; it never had a row"
        case .endedAfterItsRowWasDismissed:
            return "\(label) · a removed session reported its end; no row for it"
        case .announcedItself, nil:
            return "\(label) · background session started; no row until it takes a turn"
        }
    }

    /// Marks the row when its agent's terminal is gone, and answers with it when that
    /// changed anything. A terminal session only — the engine refuses the rest, and the
    /// kernel is not asked about a row it would refuse.
    private func markTerminalClosed(_ snapshot: SessionSnapshot) -> SessionSnapshot? {
        guard
            snapshot.clientKind == .cli,
            snapshot.phase != .terminalClosed,
            let agentProcessID = snapshot.agentProcessID,
            terminalState(agentProcessID) == .lost
        else {
            return nil
        }
        return engine.markTerminalClosed(forSessionWithID: snapshot.id)
    }

    /// Ends the agent a closed terminal left behind, in the way that fits how the terminal
    /// was closed.
    ///
    /// Everything is asked again first, because the finding that marked the row may be
    /// minutes old: the agent may have gone since, and its terminal been handed to somebody's
    /// new tab, whose output this must never throw away. The row is not touched here: the
    /// agent's exit, a moment later, is reported by the watch on its process like any other,
    /// and `endAgent` takes the row away then. Answers whether the ending went out.
    private func releaseAgent(of snapshot: SessionSnapshot) -> Bool {
        switch snapshot.agentProcessID.flatMap(terminalState) {
        case .lost:
            return discardOutput(of: snapshot)
        case .attached:
            return hangUpAgent(of: snapshot)
        case .neverHad, nil:
            onNotableEvent("\(Self.label(snapshot)) · its agent no longer hangs without a terminal; nothing was done")
            return false
        }
    }

    /// Asks a headless run to stop, once its process is still the run's. The row is not
    /// touched here: the run's `SessionEnd`, or the watch on its process, closes it.
    private func terminateRun(of snapshot: SessionSnapshot) -> Bool {
        guard case let .terminate(processID)? = headlessRunEnding(of: snapshot) else {
            onNotableEvent("\(Self.label(snapshot)) · the run has ended or its process is gone; nothing was sent")
            return false
        }
        let sent = terminate(processID)
        onNotableEvent(
            sent
                ? "\(Self.label(snapshot)) · asked the run (\(processID)) to stop with SIGTERM"
                : "\(Self.label(snapshot)) · could not send SIGTERM to the run (\(processID))")
        return sent
    }

    /// Ends an agent that hangs without its terminal by discarding the output it waits on.
    private func discardOutput(of snapshot: SessionSnapshot) -> Bool {
        guard let agentProcessID = snapshot.agentProcessID, let devicePath = terminalDevicePath(agentProcessID) else {
            onNotableEvent("\(Self.label(snapshot)) · no descriptor of its agent names a terminal; nothing to discard")
            return false
        }
        let discarded = releaseTerminal(devicePath)
        onNotableEvent(
            discarded
                ? "\(Self.label(snapshot)) · discarded the output its closed terminal held; the agent should exit now"
                : "\(Self.label(snapshot)) · could not discard the output in \(devicePath)")
        return discarded
    }

    /// Ends an agent whose tab Ghostty closed and kept, and the shell it was started from,
    /// with the hang-up the closed tab never sent — once it is still the same process and its
    /// tab is still gone.
    private func hangUpAgent(of snapshot: SessionSnapshot) -> Bool {
        guard
            let agentProcessID = snapshot.agentProcessID,
            SessionHostRegistry.isStillTheAgent(
                agentProcessID: agentProcessID,
                lastObservedAt: snapshot.lastObservedAt,
                processStartedAt: agentProcessStartedAt
            )
        else {
            onNotableEvent("\(Self.label(snapshot)) · its agent is gone; nothing was sent")
            return false
        }
        let otherNames = otherSessionNames(than: snapshot)
        guard
            tabIsGoneWithTerminalKept?(snapshot, otherNames)
                ?? hostRegistry.tabIsGoneWithTerminalKept(snapshot, otherSessionNames: otherNames)
        else {
            onNotableEvent("\(Self.label(snapshot)) · its tab is no longer missing from Ghostty; nothing was sent")
            return false
        }
        let chain = terminalProcessChain(agentProcessID)
        guard chain.first == agentProcessID else {
            onNotableEvent("\(Self.label(snapshot)) · its agent has no terminal to hang up; nothing was sent")
            return false
        }
        let processes = chain.map(String.init).joined(separator: " ")
        let sent = hangUp(chain)
        onNotableEvent(
            sent
                ? "\(Self.label(snapshot)) · hung up its agent and shell (\(processes)), as closing the tab should have"
                : "\(Self.label(snapshot)) · could not hang up every process of its closed tab (\(processes))")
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

    private static func terminalClosedNote(for snapshot: SessionSnapshot) -> String {
        "\(label(snapshot)) · terminal closed; its agent hangs without it"
    }

    private static func viewerGoneNote(for snapshot: SessionSnapshot) -> String {
        "\(label(snapshot)) · its terminal is gone; a click now opens it with `claude attach`"
    }

    /// The terminal process attached to this session's job, from Claude Code's records of
    /// its processes, or `nil` when none is running.
    private func viewerProcessID(of snapshot: SessionSnapshot) -> Int32? {
        guard
            let agentProcessID = snapshot.agentProcessID,
            let own = try? Data(
                contentsOf: BackgroundSessionAttach.sessionRecordURL(
                    claudeHome: claudeHome, agentProcessID: agentProcessID)),
            let jobID = BackgroundSessionAttach.jobID(inSessionRecord: own)
        else {
            return nil
        }
        let sessions = claudeHome.appendingPathComponent("sessions", isDirectory: true)
        let records =
            ((try? FileManager.default.contentsOfDirectory(at: sessions, includingPropertiesForKeys: nil)) ?? [])
            .filter { $0.pathExtension == "json" }
            .compactMap { try? Data(contentsOf: $0) }
        // A process that runs another row's conversation is nobody's viewer. After `/bg` a
        // person can go back to the original in that same terminal and work on there — the
        // original speaks for itself, the copy becomes a row of its own — and whether Claude
        // Code clears `parkedJobId` then is not measured; the record is not what settles it.
        // A row the scan built from the process is not a conversation the app knows of: the
        // app may have started with no memory of the session `/bg` was typed in, and then the
        // terminal is a live `claude` with nothing heard from it. Named as the viewer it is
        // claimed, and the next scan withdraws that row.
        let runningAnotherRow = Set(
            engine.snapshots.values
                .filter { $0.id != snapshot.id && $0.phase != .sessionClosed && $0.discoveredProcess == nil }
                .compactMap(\.agentProcessID))
        return BackgroundSessionAttach.viewerProcessID(ofJob: jobID, inSessionRecords: records) {
            processID, recordedStart in
            guard !runningAnotherRow.contains(processID), let startedAt = agentProcessStartedAt(processID) else {
                return false
            }
            // A number handed out again belongs to a stranger. Claude Code writes its own
            // reading of the start into the record; the two clocks are compared loosely.
            guard let recordedStart else {
                return true
            }
            return ClaudeSessionRecord.starts(recordedStart, match: startedAt)
        }
    }

    func remove(_ snapshot: SessionSnapshot) {
        guard engine.dismissSession(id: snapshot.id) != nil else {
            return
        }
        hostRegistry.forget(snapshot)
        publish()
        onNotableEvent("\(Self.label(snapshot)) · session removed")
    }

    func resetCodexQuestionBeacon(forSessionWithID id: String) {
        guard let snapshot = engine.resetCodexQuestionBeacon(forSessionWithID: id, at: now()) else { return }
        publish()
        onNotableEvent("\(Self.label(snapshot)) · Codex question beacon reset")
    }

    private func handleAgentProcessExit(sessionID: String) {
        // A row built from a process is not a session that ended — it is a row that was
        // never more than the process it named. Closing it would leave a tombstone for a
        // session nobody ever saw anything about, and under "remove closed sessions by
        // hand" that tombstone would stay until it was dismissed.
        if let discovered = engine.snapshots[sessionID], discovered.discoveredProcess != nil {
            engine.removeSession(id: sessionID)
            hostRegistry.forgetSession(id: sessionID)
            publish()
            onNotableEvent("\(Self.label(discovered)) · agent process ended")
            return
        }
        guard let snapshot = engine.markSessionClosed(id: sessionID, at: now()) else {
            return
        }
        // The exit already proves the host is gone, so its registry entry is stale from this
        // moment; keeping it would leave a dead PID behind until manual dismissal.
        hostRegistry.forget(snapshot)
        publish()
        onNotableEvent("\(Self.label(snapshot)) · session closed")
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
        let live = (liveAgentProcessesOverride?() ?? AgentProcessScanner.liveAgentProcesses(in: agentFolders))
            .map(recognised)
        // Dismissals are not pruned here, and that is deliberate. The set lives one launch
        // and holds one string per press of a button, so nothing about it can grow; while
        // pruning it against the live processes could *undo* a press — a dismissed session
        // whose agent is running but has no pairing yet would come back as a nameless row,
        // because its identifier is the session's and the row's would be the process's.
        //
        // Pairings are pruned, because those do grow: they are written to the file, and one
        // is added for every session ever heard from.
        let pairingsBefore = sessionsByAgentProcess
        let liveProcessLabels = Set(live.map(\.processLabel))
        sessionsByAgentProcess = sessionsByAgentProcess.filter { liveProcessLabels.contains($0.value.processLabel) }

        let change = engine.reconcileDiscoveredProcesses(
            live.filter { !engine.wasDismissed($0.snapshotID) }
        )
        // Every row, not only the ones this scan built: a session that spoke is the commoner
        // case, and until a restart the reported one was exactly that. After the reconcile,
        // so a row built a moment ago is asked too. Here because nothing announces a closed
        // terminal — the agent does not exit, so no exit watch fires — and the triggers this
        // scan already has are the ones allowed.
        let markedTerminalClosed = engine.snapshots.values
            .sorted { $0.arrivalIndex < $1.arrivalIndex }
            .compactMap(markTerminalClosed)
        // A forgotten pairing is a change with no row to show for it, and it still has to
        // reach the file: publishing is the only thing that writes, and skipping it would
        // leave the list growing on disk for as long as the app kept running.
        if !change.isEmpty || !markedTerminalClosed.isEmpty || sessionsByAgentProcess != pairingsBefore {
            for id in change.removedIDs {
                hostRegistry.forgetSession(id: id)
                // Said out loud, like the arrival above. A row that leaves silently is the
                // one thing a person cannot check against: "it came back" and "it never
                // left" look identical on the widget.
                onNotableEvent("\(Self.label(sessionID: id)) · agent gone; row withdrawn")
            }
            for snapshot in change.added {
                // The same watch a session gets from its first hook. It is what will take
                // the row away again, and without it a row whose agent quits would sit there
                // until somebody dismissed it.
                hostRegistry.associate(snapshot)
                onNotableEvent("\(Self.label(snapshot)) · agent running, nothing heard from it")
            }
            // After the arrivals, so a row found and marked by one scan reads in that order.
            for snapshot in markedTerminalClosed {
                onNotableEvent(Self.terminalClosedNote(for: snapshot))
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
        let recognised = engine.snapshots.values
            .filter { $0.discoveredProcess?.knownSessionLabel != nil }
            .sorted { $0.arrivalIndex < $1.arrivalIndex }
        guard !recognised.isEmpty else {
            return
        }
        transcripts.catchUp(sessions: recognised)
    }

    /// The same process, told which session it is when a hook has said so before.
    ///
    /// A hook's pairing is put over the session the scan read from Claude Code's record, should
    /// the two ever differ. They have not been seen to (`ClaudeProcessRules.session`), so this
    /// keeps what a pairing always did rather than choosing between them.
    ///
    /// The source has to match as well as the number: the pairing's label is half of a
    /// session identifier, and pinning it to the wrong agent would invent an identifier for
    /// a session that does not exist.
    private func recognised(_ process: DiscoveredAgentProcess) -> DiscoveredAgentProcess {
        guard
            let pairing = sessionsByAgentProcess[process.processID],
            pairing.processLabel == process.processLabel,
            pairing.source == process.source
        else {
            return process
        }
        return process.knowing(sessionLabel: pairing.sessionLabel)
    }

    /// Writes down which session a process is, so that a later launch can recognise it.
    ///
    /// Only for a session that has spoken for itself. A row built from a process would pair
    /// a process with its own name, which says nothing that the process did not already say.
    private func rememberAgentProcess(of snapshot: SessionSnapshot) {
        guard snapshot.discoveredProcess == nil, let processID = snapshot.agentProcessID else {
            return
        }
        // Asking the system when the process started is a `sysctl`, and this runs on every
        // hook. A number already paired with this session is every hook after the first, and
        // the answer for it cannot have changed: the pairing goes when the process does.
        guard sessionsByAgentProcess[processID]?.sessionLabel != snapshot.sessionLabel else {
            return
        }
        guard let startedAt = agentProcessStartedAt(processID) else {
            return
        }
        sessionsByAgentProcess[processID] = RememberedAgentProcess(
            source: snapshot.source,
            processID: processID,
            startedAt: startedAt,
            sessionLabel: snapshot.sessionLabel
        )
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
        onNotableEvent("\(source.rawValue.capitalized) · desktop app closed \(closed.count) session(s)")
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
        let disconnected = engine.markUnwatchedSessionsDisconnected(
            now: moment,
            after: SessionFreshnessEvaluator.defaultDisconnectAfter,
            watchedSessionIDs: externallyWatchedSessionIDs()
        )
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
            onNotableEvent("\(Self.label(snapshot)) · no signal")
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
        sessions.contains { snapshot in
            snapshot.source == .claude && snapshot.clientKind != .headless
                && SessionFreshnessEvaluator.tracksFreshness(for: snapshot.phase)
        }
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
        sessions.contains { snapshot in
            SessionFreshnessEvaluator.tracksFreshness(for: snapshot.phase)
                || (snapshot.phase == .sessionClosed && retention != .manual)
        }
    }

    /// Sessions whose death some watcher will report on its own: a live process-exit watch,
    /// or a desktop application that is running now and will announce its own termination.
    /// A desktop session whose application is already gone is deliberately not counted —
    /// nothing is left to send that notification.
    ///
    /// One lookup per bundle identifier, not one per session: the answer is the same for
    /// every session of a source, and this runs on the maintenance sweep.
    private func externallyWatchedSessionIDs() -> Set<String> {
        var identifiers = hostRegistry.watchedSessionIDs
        var isRunning: [String: Bool] = [:]
        for snapshot in engine.snapshots.values where snapshot.clientKind == .desktop {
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
        // Same shape as the transcript's lines, because the two are read side by side.
        onNotableEvent("\(Self.label(snapshot)) · record · the dialog is gone")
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
        var changed = false
        for update in updates {
            // Every fact moves the age a row shows, whether or not it also changed the
            // session, so any fact at all is worth republishing for.
            changed = changed || !update.facts.isEmpty
            for fact in update.facts {
                guard let snapshot = engine.apply(fact, toSessionWithID: update.sessionID) else {
                    // Applying nothing has two meanings, and only one is worth a line. A fact
                    // about a session that is still here changed nothing because the hooks had
                    // already said the same — the ordinary case, and a line for each would bury
                    // the handful this log exists to produce. A fact about a session that is
                    // gone was thrown away, and that is the transcript's half of the refusal a
                    // hook already gets: without it a missing ending cannot be told apart from
                    // one that arrived and was dropped. No session means no agent to name it
                    // by, so the line carries the id the read was scheduled under.
                    if engine.snapshots[update.sessionID] == nil {
                        onNotableEvent(
                            "\(update.sessionID) · transcript · refused \(Self.name(of: fact)) — no such session")
                    }
                    continue
                }
                // Same shape as a hook line, because the two kinds are read side by side.
                onNotableEvent("\(Self.label(snapshot)) · transcript · \(Self.name(of: fact))")
            }
            // After the facts and never before. A fact is weighed against the age it has to be
            // newer than, and moving the age first would let this same increment answer that
            // question — an interruption would be judged stale by the very lines it arrived
            // with.
            if let at = update.newestRecordAt,
                engine.markObserved(at: at, forSessionWithID: update.sessionID) != nil
            {
                changed = true
            }

            // Not announced, unlike a fact. These move on their own schedule — the context
            // count changes every turn — and a debug log carrying them would drown the handful
            // of lines it exists to show.
            if engine.applySignals(update.signals, toSessionWithID: update.sessionID) != nil {
                changed = true
            }

            // Same reasoning, and the same silence. A name read from the file is what the
            // session answers to now; the remembered one is what it answered to when the app
            // last ran.
            if let description = update.description,
                engine.applyDescription(description, toSessionWithID: update.sessionID) != nil
            {
                changed = true
            }

            // Last of the four, because it is the only one that can move a phase, and it may
            // do so only on what the three above have just read out of the same file.
            if engine.rememberedWaitsAwaitingEvidence[update.sessionID] != nil,
                let waiting = engine.confirmRememberedWait(
                    forSessionWithID: update.sessionID,
                    evidence: update.waitEvidence
                )
            {
                changed = true
                onNotableEvent("\(Self.label(waiting)) · still waiting for you, as its transcript agrees")
            }

            if let snapshot = engine.setMonitoringFault(update.fault, forSessionWithID: update.sessionID) {
                changed = true
                let name = Self.label(snapshot)
                onNotableEvent(
                    update.fault.map { fault in
                        // The detail only ever comes with a fault, and only from a read that
                        // failed at a named step — a silence fault has none, and says all
                        // there is to say without one.
                        [name, monitoringFaultSummary(for: fault), update.faultDetail]
                            .compactMap { $0 }
                            .joined(separator: " · ")
                    } ?? "\(name) · monitoring recovered"
                )
            }
        }
        guard changed else {
            return
        }
        publish()
    }

    /// Why an event was refused, safe to write into a local log.
    ///
    /// Only the normalisation error carries anything that came off the socket, and it
    /// sanitises that itself. The rest are protocol numbers.
    private static func refusal(_ error: Error) -> String {
        switch error {
        case let error as HookCaptureError:
            // The first gate, and the one an unregistered hook name meets: the redactor
            // refuses a name that is not on the allowlist before anything is parsed. It
            // carries nothing off the socket, which is why nothing here is sanitised.
            switch error {
            case .unsupportedDeclaredEvent: "a hook name this app does not handle"
            case .expectedJSONObject: "an event whose payload is not an object"
            }
        case let error as EventNormalizationError:
            error.safeDescription
        case let error as HookIngressError:
            if case let .unsupportedSchemaVersion(version) = error {
                "an event in protocol version \(version), which this app does not speak"
            } else {
                "an event this app could not read"
            }
        case let error as EventIngestionError:
            if case let .unsupportedSchemaVersion(version) = error {
                "an event in protocol version \(version), which this app does not speak"
            } else {
                "an event this app could not read"
            }
        default:
            "an event this app could not read"
        }
    }

    /// The prefix every line about one session carries: the agent, then the session.
    ///
    /// One place rather than a copy per call site. A log where some lines name the session
    /// and some do not is worse than either habit — the unnamed ones read as though they
    /// were about no session in particular, and with two sessions running that is the only
    /// question worth asking. The identifier is the hashed label that crossed the wire.
    private static func label(_ snapshot: SessionSnapshot) -> String {
        label(sessionID: snapshot.id)
    }

    /// The same prefix from the identifier alone, for a row that is already gone. The
    /// identifier carries its source in front of the colon — `SessionSnapshot.id(source:sessionLabel:)`.
    private static func label(sessionID id: String) -> String {
        let source = id.prefix { $0 != ":" }
        return "\(source.capitalized) · \(id)"
    }

    private static func name(of fact: TranscriptFact) -> String {
        switch fact {
        case .codexQuestionAsked: "Codex question opened"
        case .codexQuestionAnswered: "Codex question answered"
        case .codexTextSubmitted: "text submitted in Codex"
        case let .callStarted(_, kind, _): "\(kind.rawValue) call started"
        case .callReturned: "call ended"
        case .callFailed: "call failed"
        case .workEnded: "background work ended"
        case .turnInterrupted: "turn interrupted"
        }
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
            agentProcesses: sessionsByAgentProcess.values.sorted { $0.processID < $1.processID },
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
            onNotableEvent("\(Self.label(row)) · its agent ended as asked; session removed")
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
