import AgentWatchCore
import AgentWatchCoreBridge
import AgentWatchLookup
import AppKit
import Darwin

@MainActor
final class SessionHostRegistry {
    private struct SessionHost {
        /// The process whose exit ends the session: its own, or the server that holds it.
        let watchedProcessID: Int32
        var applicationProcessID: pid_t?
        /// The terminal showing a background session, as last watched. Compared on every
        /// `associate` so the watch moves when the viewer does and is not remade on every hook.
        var viewerProcessID: Int32?
    }

    private let onAgentProcessExit: (String) -> Void
    private let onViewerProcessExit: (String) -> Void
    /// Claude Code's own folder, where it keeps a record of every process it runs — the one
    /// place a background session's job identifier can be read from. A parameter so a test
    /// can point it at a folder of its own.
    private let claudeHome: URL
    /// The Claude folders a person added beside `claudeHome`. A process keeps its record only
    /// in the folder it was started with, so every one of them is looked in.
    private let extraClaudeFolders: () -> [URL]
    /// The transcript the app found for a session, by row — the file a Codex thread is named
    /// by, and so the only place its identifier can be read from on this side of the socket.
    private let transcriptOfSession: (SessionSnapshot) -> URL?
    /// The `codex` programs in terminals that may be showing a thread of the shared server.
    private let clientsOfThread: (SessionSnapshot) -> [Int32]
    private var hosts: [String: SessionHost] = [:]
    private lazy var exitWatcher = SessionProcessExitWatcher { [weak self] key in
        if let sessionID = Self.sessionID(ofViewerWatch: key) {
            self?.onViewerProcessExit(sessionID)
        } else {
            self?.onAgentProcessExit(key)
        }
    }

    /// - Parameter onViewerProcessExit: the terminal showing a background session has closed.
    ///   The session runs on; only its window went, so this is reported apart from the
    ///   agent's own exit.
    init(
        claudeHome: URL = AgentFolders.defaultFolder(for: .claude, home: AgentWatchPaths.homeDirectory()),
        extraClaudeFolders: @escaping () -> [URL] = { [] },
        onAgentProcessExit: @escaping (String) -> Void,
        onViewerProcessExit: @escaping (String) -> Void = { _ in },
        transcriptOfSession: @escaping (SessionSnapshot) -> URL? = { _ in nil },
        clientsOfThread: @escaping (SessionSnapshot) -> [Int32] = { _ in [] }
    ) {
        self.claudeHome = claudeHome
        self.extraClaudeFolders = extraClaudeFolders
        self.transcriptOfSession = transcriptOfSession
        self.clientsOfThread = clientsOfThread
        self.onAgentProcessExit = onAgentProcessExit
        self.onViewerProcessExit = onViewerProcessExit
    }

    private var claudeFolders: [URL] {
        [claudeHome] + extraClaudeFolders()
    }

    /// The viewer's watch shares the watcher with the agent's, under a key of its own.
    private static let viewerWatchSuffix = "\u{1}viewer"

    private static func viewerWatchKey(for sessionID: String) -> String {
        sessionID + viewerWatchSuffix
    }

    private static func sessionID(ofViewerWatch key: String) -> String? {
        key.hasSuffix(viewerWatchSuffix) ? String(key.dropLast(viewerWatchSuffix.count)) : nil
    }

    /// Watches the process the core names for the row. A thread under the desktop application has
    /// none: the application is watched whole.
    func associate(_ snapshot: SessionSnapshot) {
        associate(snapshot, watching: SupervisorCore.watchedProcess(of: snapshot))
    }

    /// `watching` is the process the row is watched by, when the caller has the core's answer.
    func associate(_ snapshot: SessionSnapshot, watching watchedProcessID: Int32?) {
        guard let watchedProcessID else {
            // A thread begun in a terminal can go on in the desktop application. The terminal's
            // process is then no longer its own: closing that terminal would close a live row,
            // and a click would bring the terminal forward.
            if snapshot.source == .codex, snapshot.clientKind == .desktop {
                forgetSession(id: snapshot.id)
            }
            return
        }
        if hosts[snapshot.id]?.watchedProcessID != watchedProcessID {
            hosts[snapshot.id] = SessionHost(
                watchedProcessID: watchedProcessID,
                // Nothing is remembered of a server's: what stands above it is not this session's.
                applicationProcessID: snapshot.agentProcessID.flatMap(hostApplicationProcessID),
                viewerProcessID: hosts[snapshot.id]?.viewerProcessID
            )
            exitWatcher.watch(sessionID: snapshot.id, processID: watchedProcessID)
        }
        watchViewer(of: snapshot)
    }

    /// The terminal showing a background session is watched like the agent itself, so that
    /// its closing takes the window away from the row — without ending the session, which
    /// runs on in its own process. The watch follows the viewer: a new one is watched, a
    /// gone one unwatched, and an unchanged one left alone.
    private func watchViewer(of snapshot: SessionSnapshot) {
        guard var host = hosts[snapshot.id], host.viewerProcessID != snapshot.viewerProcessID else {
            return
        }
        host.viewerProcessID = snapshot.viewerProcessID
        hosts[snapshot.id] = host
        let key = Self.viewerWatchKey(for: snapshot.id)
        if let viewerProcessID = snapshot.viewerProcessID {
            exitWatcher.watch(sessionID: key, processID: viewerProcessID)
        } else {
            exitWatcher.unwatch(sessionID: key)
        }
    }

    /// Whether anything holds this session that a click could bring forward, asked now.
    ///
    /// Asked every time rather than remembered from the association. The previous rule
    /// resolved the host once — on the first hook, or while the app was still starting up —
    /// and kept that answer for the life of the row, so a resolution that failed at that one
    /// moment left the row saying there was nothing to bring forward long after its
    /// application was back.
    func reach(for snapshot: SessionSnapshot) -> SessionReach {
        application(for: snapshot) == nil ? .nowhere : .anApplication
    }

    /// What one click achieved.
    ///
    /// Two answers rather than one, because the two steps can disagree: the host is raised
    /// by us and we know whether that worked, while the tab is selected by the host itself
    /// and all we know is whether we managed to ask. `raised` keeps meaning exactly what it
    /// meant before — the host came forward — and never grows to mean "landed on the tab".
    struct FocusOutcome {
        let raised: Bool
        let tab: TabFocusAttempt
    }

    /// The way to this session's tab, found before its host is raised.
    ///
    /// Found first and followed second, because the two are one question. A route ends at a
    /// window of its own — Ghostty's `focus` raises the terminal's window, a desktop
    /// client's link its own — and that is exactly the reason not to bring every other window
    /// of the host along on the way there.
    enum TabRoute {
        /// Ghostty focuses this terminal: window and tab in the one call.
        case ghostty(terminalID: String)
        /// A desktop client shows the session itself — Claude.app or ChatGPT.app, by the link
        /// it answers with one of its sessions.
        case desktopClient(URL)
        /// Nothing here addresses a tab, and the reason belongs in the log.
        case noTab(TabFocusAttempt)

        var kind: SupervisorCore.Route {
            switch self {
            case .ghostty: .ghostty
            case .desktopClient: .desktopClient
            case .noTab(let attempt): .noTab(attempt)
            }
        }
    }

    /// Brings the session's host forward, then asks it for the tab.
    ///
    /// The caller is told rather than left to guess: with the row always answering a click,
    /// a click that could do nothing has to be distinguishable from one that did something.
    ///
    /// The application is raised first, because that is all there is to do for a host whose tab
    /// cannot be asked for. The route, though, is decided before the raise: how many windows to
    /// bring forward is a question only the route can answer.
    ///
    /// - Parameter otherSessionNames: what the other rows are called, which is how Ghostty's
    ///   tab titles are shown to carry session names at all (`GhosttyFocus.decision`).
    @discardableResult
    func focus(_ snapshot: SessionSnapshot, otherSessionNames: [String] = [], requireDesktopLink: Bool = false)
        -> FocusOutcome
    {
        // A background session has no application anywhere above it and never will — its
        // tree ends at `launchd` — so there is no host to raise. What it has is a door, and
        // the click opens that instead. Unless a terminal is showing it already: then the
        // terminal is the host, reached below like any other, and the door would only open
        // the session a second time beside it.
        let hostKind = snapshot.facts.hostKind
        if hostKind == .background {
            return attachInTerminal(snapshot)
        }
        guard let application = application(for: snapshot) else {
            return FocusOutcome(raised: false, tab: .unaddressable)
        }
        let route = tabRoute(of: snapshot, in: application, otherSessionNames: otherSessionNames)
        let desktop =
            hostKind == .desktop || application.bundleIdentifier == DesktopClient.claude
            || application.bundleIdentifier == DesktopClient.codex
        guard
            let plan = SupervisorCore.focusPlan(
                hostKind: hostKind, route: route.kind, requireDesktopLink: requireDesktopLink,
                desktopApplication: desktop)
        else {
            return FocusOutcome(raised: false, tab: .unaddressable)
        }
        return Self.carryOut(plan, along: route, raise: { application.activate(options: $0) }, follow: follow)
    }

    /// Takes the steps of a plan. The core says how many windows come forward: one a route picks,
    /// or all of them where nothing picks one (`session_reach::raises_every_window`).
    ///
    /// `activateAllWindows` although it is deprecated, and that is a measurement rather than
    /// inertia: it still works from a background process on macOS 15, and the newer spelling
    /// could not be shown to raise a buried window of the same application any better —
    /// there was only one on screen to test with.
    static func carryOut(
        _ plan: SupervisorCore.FocusPlan, along route: TabRoute,
        raise: (NSApplication.ActivationOptions) -> Bool, follow: (TabRoute) -> TabFocusAttempt
    ) -> FocusOutcome {
        switch plan {
        case .nothing(let tab):
            return FocusOutcome(raised: false, tab: tab)
        case .openLink:
            let attempt = follow(route)
            return FocusOutcome(raised: attempt == .asked, tab: attempt)
        case .raise(let everyWindow):
            let raised = raise(everyWindow ? [.activateAllWindows] : [])
            return FocusOutcome(raised: raised, tab: follow(route))
        }
    }

    /// Whether this session's tab is still gone with its terminal kept, asked again by the
    /// click that ends its agent — the first click's finding may be minutes old.
    func tabIsGoneWithTerminalKept(_ snapshot: SessionSnapshot, otherSessionNames: [String]) -> Bool {
        guard
            let application = application(for: snapshot),
            application.bundleIdentifier == GhosttyScripting.bundleIdentifier,
            case let .noTab(attempt) = ghosttyRoute(
                of: snapshot, heldBy: application.processIdentifier, otherSessionNames: otherSessionNames),
            case .gone = attempt
        else {
            return false
        }
        return true
    }

    /// Opens a background session in a new Ghostty tab with `claude attach`.
    ///
    /// The job to attach to comes from Claude Code's record of the agent process, read now
    /// rather than remembered: the record appears when the session is moved to the
    /// background, which can be twenty minutes after its first hook. Each way the trip can
    /// end early is named in the outcome, because a press that does nothing and a log that
    /// says only that is the one thing this app must not do. The core
    /// holds the rules (`background_session`); this is only the disk, the script and the raise.
    ///
    /// `raised` is true once the tab is there: the tab *is* the session coming forward, and
    /// bringing Ghostty in front of everything else is the same best effort as for any host.
    private func attachInTerminal(_ snapshot: SessionSnapshot) -> FocusOutcome {
        let record = snapshot.agentProcessID.flatMap { claudeRecordURL(ofProcess: $0) }
        let jobID: String
        switch BackgroundSessionCore.jobToAttach(
            processID: snapshot.agentProcessID, record: record.flatMap(Self.text(of:)))
        {
        case .job(let id): jobID = id
        case .missing(let reason): return FocusOutcome(raised: false, tab: .missing(reason))
        case nil: return FocusOutcome(raised: false, tab: .unaddressable)
        }
        // Asked before Ghostty is: an Apple event to an application that is not installed fails
        // the same way one refused by the Automation setting does, and the two need different
        // words from the person.
        guard NSWorkspace.shared.urlForApplication(withBundleIdentifier: GhosttyScripting.bundleIdentifier) != nil
        else {
            return FocusOutcome(raised: false, tab: .missing("Ghostty is not installed, and the attach opens there"))
        }
        let folder = record.flatMap { BackgroundSessionAttach.addedFolder(ofRecord: $0, claudeHome: claudeHome) }
        guard let typed = BackgroundSessionCore.attachLine(job: jobID, folder: folder?.path) else {
            return FocusOutcome(
                raised: false,
                tab: .missing("the job identifier or the path of its Claude folder is not one that may be typed"))
        }
        guard
            let viewerIsRunning = AgentProcessScanner.isClaudeRunning(
                withWords: typed.words, claudeFolders: claudeFolders)
        else {
            return FocusOutcome(
                raised: false, tab: .missing("Agent Watch could not tell whether a viewer is already open"))
        }
        // A viewer already on screen is brought forward rather than doubled. Ghostty answers
        // nothing when it is not running or not allowed to be asked, and an empty list then
        // leads to the tab being opened — which is also what launches Ghostty.
        let decision = BackgroundSessionAttach.decision(
            among: GhosttyScripting.terminals() ?? [],
            attach: typed.attach,
            line: typed.line,
            viewerIsRunning: viewerIsRunning
        )
        switch decision {
        case .focus(let terminalID):
            guard GhosttyScripting.focus(terminalID: terminalID) else {
                return FocusOutcome(raised: false, tab: .missing("Ghostty refused to focus the viewer's tab"))
            }
        case .openTab(let line):
            guard let terminalID = GhosttyScripting.openTab(typing: line) else {
                return FocusOutcome(raised: false, tab: .missing("Ghostty opened no tab; check Automation permission"))
            }
            _ = GhosttyScripting.focus(terminalID: terminalID)
        }
        // Without `activateAllWindows`, for the same reason as every other addressed tab: the
        // terminal above has already been focused, and Ghostty's `focus` brings its window
        // with it. Raising the rest of them now would bury the one just asked for.
        _ = NSRunningApplication.runningApplications(withBundleIdentifier: GhosttyScripting.bundleIdentifier)
            .first?.activate(options: [])
        return FocusOutcome(raised: true, tab: .asked)
    }

    /// Who can be asked for this session's tab, and how.
    ///
    /// Which route applies is decided by the application rather than by the session: Ghostty
    /// answers through its AppleScript dictionary, Claude.app and ChatGPT.app by the link each
    /// answers with one of its sessions. Everything else, a JetBrains IDE included (ADR-0068),
    /// has no way to address a tab, and that is the ordinary answer rather than a fault.
    private func tabRoute(
        of snapshot: SessionSnapshot,
        in application: NSRunningApplication,
        otherSessionNames: [String]
    ) -> TabRoute {
        switch application.bundleIdentifier {
        case GhosttyScripting.bundleIdentifier:
            return ghosttyRoute(
                of: snapshot, heldBy: application.processIdentifier, otherSessionNames: otherSessionNames)
        case DesktopClient.claude:
            return claudeDesktopRoute(of: snapshot)
        case DesktopClient.codex:
            return codexDesktopRoute(of: snapshot)
        default:
            return .noTab(.unaddressable)
        }
    }

    /// Claude.app's link to the session, from Claude Code's record of the session's process,
    /// read now: the record is there only while the process lives, and a link to a session
    /// that is archived or gone would take Claude.app to the start page of Code instead.
    private func claudeDesktopRoute(of snapshot: SessionSnapshot) -> TabRoute {
        desktopRoute(
            of: snapshot,
            in: .claude(
                record: snapshot.agentProcessID.flatMap { claudeRecordURL(ofProcess: $0) }.flatMap(Self.text(of:)),
                startedAt: snapshot.agentProcessID.flatMap(AgentProcessLocator.startTime(of:))))
    }

    /// ChatGPT.app's link to the thread, from the name of the transcript found for it. Before
    /// the transcript is found — the first moments of a thread — the application is raised as
    /// it always was. Finding it may walk the whole history, so it is looked for only for a
    /// thread: a Claude started under ChatGPT.app is refused by the core whatever its transcript.
    private func codexDesktopRoute(of snapshot: SessionSnapshot) -> TabRoute {
        let transcript = snapshot.source == .codex ? transcriptOfSession(snapshot) : nil
        return desktopRoute(
            of: snapshot, in: .codex(transcriptStem: transcript?.deletingPathExtension().lastPathComponent))
    }

    private func desktopRoute(of snapshot: SessionSnapshot, in client: SupervisorCore.DesktopClient) -> TabRoute {
        switch SupervisorCore.desktopRoute(of: snapshot, in: client) {
        case .link(let link): URL(string: link).map(TabRoute.desktopClient) ?? .noTab(.unaddressable)
        case .noTab(let reason): .noTab(reason)
        case nil: .noTab(.unaddressable)
        }
    }

    private func claudeRecordURL(ofProcess processID: Int32) -> URL? {
        ClaudeSessionRegistry.recordURL(
            ofProcess: processID, inFolders: claudeFolders, startTime: AgentProcessLocator.startTime(of:))
    }

    private static func text(of file: URL) -> String? {
        try? String(contentsOf: file, encoding: .utf8)
    }

    private func ghosttyRoute(
        of snapshot: SessionSnapshot,
        heldBy ghosttyProcessID: pid_t,
        otherSessionNames: [String]
    ) -> TabRoute {
        guard let terminals = GhosttyScripting.terminals() else {
            // Ghostty answered nothing, and by far the likeliest reason is that this app has
            // not been allowed to control it. Named rather than swallowed, because the fix
            // is one switch in System Settings and nothing else would ever hint at it.
            return .noTab(.missing("Ghostty did not answer; check Automation permission"))
        }
        let decision = GhosttyFocus.decision(
            among: terminals,
            sessionName: snapshot.title,
            heldTerminalCount: AgentProcessLocator.terminalCount(heldBy: ghosttyProcessID),
            otherSessionNames: otherSessionNames
        )
        switch decision {
        case .ask(let terminalID): return .ghostty(terminalID: terminalID)
        case .decline(let refusal): return .noTab(refusal.attempt)
        }
    }

    /// Walking the route the host has just been raised for.
    private func follow(_ route: TabRoute) -> TabFocusAttempt {
        switch route {
        case .ghostty(let terminalID):
            guard GhosttyScripting.focus(terminalID: terminalID) else {
                return .missing("Ghostty refused to focus the tab")
            }
            return .asked
        case .desktopClient(let url):
            // Nothing comes back: what the application made of the link is in its own log —
            // `setFocusedSession` in Claude's, `thread_stream_view_activity_changed` in ChatGPT's.
            guard NSWorkspace.shared.open(url) else {
                return .missing("macOS found no application for \(url.scheme ?? "the link")")
            }
            return .asked
        case .noTab(let attempt):
            return attempt
        }
    }

    /// Sessions this registry has a live process-exit watch on. Reported rather than
    /// inferred, so the engine never assumes a watcher that `associate` declined to create.
    var watchedSessionIDs: Set<String> {
        Set(hosts.keys)
    }

    func forget(_ snapshot: SessionSnapshot) {
        forgetSession(id: snapshot.id)
    }

    func forgetSession(id: String) {
        hosts.removeValue(forKey: id)
        exitWatcher.unwatch(sessionID: id)
        exitWatcher.unwatch(sessionID: Self.viewerWatchKey(for: id))
    }

    /// The same question, asked of the running system.
    func isHostAlive(_ snapshot: SessionSnapshot) -> Bool {
        Self.isHostAlive(
            snapshot,
            processStartedAt: AgentProcessLocator.startTime(of:),
            isApplicationRunning: { bundleIdentifier in
                !NSRunningApplication.runningApplications(withBundleIdentifier: bundleIdentifier).isEmpty
            }
        )
    }

    /// Whether a session remembered from a previous launch still has an agent behind it
    /// (`SupervisorRules.isHostAlive`). Probes are passed in so the rule can be exercised
    /// without real processes.
    static func isHostAlive(
        _ snapshot: SessionSnapshot,
        processStartedAt: (Int32) -> Date?,
        isApplicationRunning: (String) -> Bool
    ) -> Bool {
        SupervisorRules.isHostAlive(
            snapshot, processStartedAt: processStartedAt, isApplicationRunning: isApplicationRunning)
    }

    /// Whether the process now holding this number can still be the session's agent.
    ///
    /// A PID is not an identity: macOS reuses them, and a process that started after this
    /// session's last event cannot be the one that sent it.
    ///
    /// Asked before walking the process tree from whatever now holds the number, which is a
    /// stranger's tree once the number has been handed out again. No answer is no, as for a
    /// number no process holds.
    private static func isStillTheAgent(_ processID: Int32, of snapshot: SessionSnapshot) -> Bool {
        SupervisorCore.isStillTheAgent(
            startedAt: AgentProcessLocator.startTime(of: processID), lastObservedAt: snapshot.lastObservedAt) ?? false
    }

    /// The application to raise for this session, decided in the order the answers can be
    /// trusted.
    ///
    /// The live process tree first: it is the only source that is true *now*, and walking it
    /// again is a handful of `sysctl` calls. The remembered answer second, because a session
    /// whose agent has exited has no tree left to walk and its row may still be worth
    /// raising. The agent's own desktop application last, for a client that runs no process
    /// of its own to walk up from.
    private func application(for snapshot: SessionSnapshot) -> NSRunningApplication? {
        // A background session with no terminal showing it has no application, by definition
        // of what background means: its tree ends at `launchd`. None is named — not from a
        // walk, and not from memory either. The memory is the trap: a hover while a terminal
        // still showed the session remembered that terminal's application, and once the
        // terminal was gone the card promised to bring it forward while the click attached.
        // A headless run has none either: above it is the program that started it, and that
        // program shows no conversation to bring forward.
        let facts = snapshot.facts
        guard facts.hostKind != .background, facts.hostKind != .headless else {
            return nil
        }
        if facts.runsInASharedServer {
            return Self.onlyApplication(
                of: clientsOfThread(snapshot).map { hostApplicationProcessID(for: $0) }
            ).flatMap(NSRunningApplication.init(processIdentifier:))
        }
        // From the process the session is read in: its own, or the terminal showing a
        // background one — the copy's own tree ends at `launchd` and would answer nothing.
        if let agentProcessID = facts.hostProcessID,
            // Before walking it: the tree under a reused number belongs to a stranger, and
            // the answer would be an application this session was never in.
            Self.isStillTheAgent(agentProcessID, of: snapshot),
            let applicationProcessID = hostApplicationProcessID(for: agentProcessID),
            let application = NSRunningApplication(processIdentifier: applicationProcessID)
        {
            // Kept for when the agent is gone and the tree can no longer be walked — but
            // only as an update to a record `associate` already made. Creating one here
            // would put the session into `watchedSessionIDs`, which the engine reads as
            // "somebody will report this session's death", without arming the watch that
            // would report it: the session would stop being demoted and have nobody left to
            // retire it. Only the application is updated: the record's process numbers are
            // what the watches are keyed on, and the process walked from here may be the
            // viewer's, not the agent's — written over the agent's it would have `associate`
            // tear down and re-arm both watches on the next hook after every hover.
            hosts[snapshot.id]?.applicationProcessID = applicationProcessID
            return application
        }

        if let applicationProcessID = hosts[snapshot.id]?.applicationProcessID,
            let application = NSRunningApplication(processIdentifier: applicationProcessID)
        {
            return application
        }

        // Only for a client that *is* the desktop application. A CLI session runs in
        // somebody's terminal, and answering it with the agent's desktop app would raise a
        // window its session was never in — the same rule `isHostAlive` already applies.
        guard snapshot.clientKind == .desktop, let bundleIdentifier = snapshot.source.desktopBundleIdentifier else {
            return nil
        }
        return NSWorkspace.shared.runningApplications.first { application in
            application.bundleIdentifier == bundleIdentifier
        }
    }

    /// The one application every client that may be showing the thread is in, or `nil` when they
    /// are in several, or one of them is in none this app can raise: the thread may be that
    /// one's, and a click that opens a window where the thread is not is worse than none.
    static func onlyApplication(of applications: [pid_t?]) -> pid_t? {
        guard let first = applications.first, applications.allSatisfy({ $0 == first }) else {
            return nil
        }
        return first
    }

    private func hostApplicationProcessID(for agentProcessID: Int32) -> pid_t? {
        var processID = pid_t(agentProcessID)

        for _ in 0..<16 {
            guard
                let parentProcessID = AgentProcessLocator.parentProcessID(of: processID),
                parentProcessID > 1
            else {
                return nil
            }
            if NSRunningApplication(processIdentifier: parentProcessID) != nil {
                return parentProcessID
            }
            processID = parentProcessID
        }

        return nil
    }
}

extension AgentSource {
    /// The desktop application whose being open vouches for this agent's sessions, when there
    /// is one. Only Codex's: ChatGPT.app holds all its threads in one process and leaves helper
    /// processes behind when it quits, so its own termination is the one fact to trust.
    ///
    /// Not Claude.app, although it runs Claude sessions too. It runs each as a process of its
    /// own and stops that process while staying open — when a session is archived, or left
    /// unused (`docs/agent-processes.md`, «Десктопные приложения») — so a Claude session is
    /// vouched for by its process, and the process-exit watcher reports its end, wherever it
    /// runs.
    var desktopBundleIdentifier: String? {
        switch self {
        case .claude: nil
        case .codex: "com.openai.codex"
        }
    }

    init?(desktopBundleIdentifier: String?) {
        guard
            let desktopBundleIdentifier,
            let match = AgentSource.allCases.first(where: {
                $0.desktopBundleIdentifier == desktopBundleIdentifier
            })
        else {
            return nil
        }
        self = match
    }
}

/// The desktop clients that answer a link to one of their own sessions.
private enum DesktopClient {
    static let claude = "com.anthropic.claudefordesktop"
    static let codex = "com.openai.codex"
}
