import AgentWatchCore
import AgentWatchCoreBridge
import AgentWatchLookup
import AppKit
import SwiftUI

struct ProjectBrowserEntry: Identifiable, Equatable, Sendable {
    var session: SessionSnapshot
    let copy: GitWorkingCopy?
    var id: String { session.id }

    /// The entry as the core reads it.
    var core: CatalogCore.Entry {
        CatalogCore.Entry(session: session, copy: copy.map(CatalogCore.Copy.init))
    }
}

extension CatalogCore.Copy {
    init(_ copy: GitWorkingCopy) {
        self.init(
            commonDirectory: copy.commonDirectory.path, root: copy.root.path, project: copy.projectURL.path)
    }
}

/// A chat the window lists, with its words.
struct ProjectBrowserRow: Identifiable, Equatable {
    let entry: ProjectBrowserEntry
    let title: String
    let detail: String
    var id: String { entry.id }
}

enum ProjectBrowserFilter: String, CaseIterable {
    case all = "All"
    case working = "Working"
    case waiting = "Waiting for you"
    case quiet = "No recent activity"
}

enum ProjectBrowserScope: Hashable {
    case recent, project(URL), unknown, profiles

    var core: CatalogCore.Scope {
        switch self {
        case .recent: .recent
        case .project(let commonDirectory): .project(commonDirectory: commonDirectory.path)
        case .unknown: .unknown
        case .profiles: .profiles
        }
    }
}

enum WatchDestination: String, CaseIterable {
    case projects, waiting, settings

    /// The page `url` names, asked of the core (`docs/rust-core-decisions.md`, «Каталог чатов»).
    init?(url: URL, development: Bool) {
        guard let name = CatalogCore.destination(of: url.absoluteString, development: development) ?? nil,
            let destination = Self(rawValue: name)
        else { return nil }
        self = destination
    }
}

/// The chats the window lists, asked of the core (`docs/rust-core-decisions.md`, «Каталог чатов»).
/// Without an answer the window keeps the list it has.
enum ProjectBrowserCatalog {
    static func visible(
        _ entries: [ProjectBrowserEntry], scope: ProjectBrowserScope, filter: ProjectBrowserFilter,
        search: String, now: Date
    ) -> [ProjectBrowserRow]? {
        guard
            let rows = CatalogCore.visible(
                of: entries.map(\.core), scope: scope.core, filter: filter.rawValue, search: search, now: now)
        else {
            return nil
        }
        let byID = Dictionary(entries.map { ($0.id, $0) }, uniquingKeysWith: { first, _ in first })
        return rows.compactMap { row in
            byID[row.id].map { ProjectBrowserRow(entry: $0, title: row.title, detail: row.detail) }
        }
    }
}

/// The window's last list, so that a redraw with nothing new does not ask the core again: the
/// window redraws on every event, and a question carries the whole catalog. A chat that works
/// changes its entry with every event, so then each event still asks once.
struct VisibleCatalogAnswer {
    struct Question: Equatable {
        let entries: [ProjectBrowserEntry]
        let scope: ProjectBrowserScope
        let filter: ProjectBrowserFilter
        let search: String
        /// Read only by the quiet filter, and only about a chat that claims work; whole seconds,
        /// since redraws a moment apart would otherwise each ask again.
        let now: Date?

        init(
            entries: [ProjectBrowserEntry], scope: ProjectBrowserScope, filter: ProjectBrowserFilter,
            search: String, now: Date
        ) {
            self.entries = entries
            self.scope = scope
            self.filter = filter
            self.search = search
            let readsClock = filter == .quiet && entries.contains { $0.session.phase.claimsWork }
            self.now =
                readsClock
                ? Date(timeIntervalSinceReferenceDate: now.timeIntervalSinceReferenceDate.rounded(.down)) : nil
        }
    }

    private var last: (question: Question, rows: [ProjectBrowserRow])?
    /// How many times it asked; for tests.
    private(set) var asked = 0

    mutating func rows(
        for question: Question,
        listing: ([ProjectBrowserEntry], ProjectBrowserScope, ProjectBrowserFilter, String, Date) ->
            [ProjectBrowserRow]? = ProjectBrowserCatalog.visible
    ) -> [ProjectBrowserRow] {
        if let last, last.question == question { return last.rows }
        asked += 1
        // With no clock in the question, any moment gives the same answer.
        let visible =
            listing(question.entries, question.scope, question.filter, question.search, question.now ?? .distantPast)
            ?? last?.rows ?? []
        last = (question, visible)
        return visible
    }
}

@MainActor
final class ProjectBrowserModel: ObservableObject {
    @Published var scope: ProjectBrowserScope? = .recent
    @Published var filter = ProjectBrowserFilter.all
    @Published var search = ""

    var showsWaitingChats: Bool {
        CatalogCore.showsWaitingChats(scope: scope?.core, filter: filter.rawValue) ?? false
    }

    private var visibleAnswer = VisibleCatalogAnswer()

    /// The chats the window lists at `now`.
    func visibleRows(now: Date) -> [ProjectBrowserRow] {
        visibleAnswer.rows(
            for: VisibleCatalogAnswer.Question(
                entries: entries, scope: scope ?? .recent, filter: filter, search: search, now: now))
    }

    func showRecent(filter: ProjectBrowserFilter) {
        scope = .recent
        self.filter = filter
        search = ""
        message = nil
    }

    @Published private(set) var entries: [ProjectBrowserEntry] = [] {
        didSet {
            let copies = entries.map(\.copy)
            guard copies != oldValue.map(\.copy) else { return }
            sidebar = CatalogCore.sidebar(of: copies.map { $0.map(CatalogCore.Copy.init) }) ?? sidebar
        }
    }
    /// The projects beside the list. Asked of the core only when a chat's working copy changes.
    private(set) var sidebar = CatalogCore.Sidebar(projects: [], hasUnknown: false)

    /// The sidebar's projects, in its order.
    var projects: [GitWorkingCopy] {
        let copies = Dictionary(
            entries.compactMap(\.copy).map { ($0.commonDirectory.path, $0) }, uniquingKeysWith: { first, _ in first })
        return sidebar.projects.compactMap { copies[$0] }
    }

    @Published private(set) var reading = false
    @Published private(set) var readsTranscripts = false
    @Published var message: String?
    private var snapshots: [SessionSnapshot] = []
    @Published private(set) var folders: AgentFolders?
    @Published private(set) var profileSessions: [SessionSnapshot] = []
    @Published private(set) var claudeUsage: AgentUsageLimits?
    private var job: Task<Void, Never>?
    private var generation = 0
    /// Changes only when the window closes. A reread for a new session must not swallow a click
    /// on a chat that is still listed.
    private var openGeneration = 0
    /// Seams for tests: where a chat is now, where all of them are, and how a link is handed to
    /// macOS.
    var locate: @Sendable (SessionSnapshot, AgentFolders) -> ProjectSessionLocation? = { snapshot, folders in
        ProjectSessionLookup(folders: folders, transcriptFiles: nil).location(of: snapshot)
    }
    var locateAll: @Sendable ([SessionSnapshot], AgentFolders, Bool) -> [String: ProjectSessionLocation]? = {
        snapshots, folders, readsTranscripts in
        ProjectSessionLookup(folders: folders, transcriptFiles: readsTranscripts ? .live : nil)
            .locations(of: snapshots)
    }
    var openLink: (URL) -> Bool = { NSWorkspace.shared.open($0) }
    /// The working copy a chat's folder belongs to. Every row waits for the last folder, so one
    /// that does not answer gets less than Git's usual limit.
    var readCopy: @Sendable (URL) -> GitWorkingCopy? = { GitWorkingCopy.read(in: $0, timeout: 5) }

    /// Live phase/title changes are cheap. Only new identities, a changed host or an explicit
    /// refresh require another disk lookup; no monitor is started for a hidden window.
    func update(
        _ sessions: [SessionSnapshot], folders: AgentFolders, claudeUsage: AgentUsageLimits?,
        readsTranscripts: Bool, refresh: Bool = false
    ) {
        if self.claudeUsage != claudeUsage { self.claudeUsage = claudeUsage }
        let sourceChanged = self.readsTranscripts != readsTranscripts || self.folders != folders
        guard
            let update = CatalogCore.update(
                previous: snapshots, sessions: sessions, sourceChanged: sourceChanged, refresh: refresh)
        else { return }
        let byID = Dictionary(sessions.map { ($0.id, $0) }, uniquingKeysWith: { first, _ in first })
        profileSessions = update.profileSessions.compactMap { byID[$0] }
        let candidates = update.candidates.compactMap { byID[$0] }
        if sourceChanged {
            self.readsTranscripts = readsTranscripts
            entries = []
        }
        snapshots = candidates
        if self.folders != folders { self.folders = folders }
        let latest = Dictionary(uniqueKeysWithValues: candidates.map { ($0.id, $0) })
        entries = entries.compactMap { entry in
            latest[entry.id].map { ProjectBrowserEntry(session: $0, copy: entry.copy) }
        }
        if update.reread { readAgain() }
    }

    /// Looks every chat up again, dropping the answer of a lookup still under way.
    private func readAgain() {
        generation += 1
        let expected = generation
        job?.cancel()
        let candidates = snapshots
        guard let folders, !candidates.isEmpty else {
            reading = false
            return
        }
        reading = true
        let readsTranscripts = readsTranscripts
        let locateAll = locateAll
        let readCopy = readCopy
        let worker = Task.detached(priority: .utility) { () -> [ProjectBrowserEntry]? in
            guard let locations = locateAll(candidates, folders, readsTranscripts) else { return nil }
            var copies: [URL: GitWorkingCopy?] = [:]
            var found: [ProjectBrowserEntry] = []
            for session in candidates {
                guard !Task.isCancelled else { break }
                guard let location = locations[session.id] else { continue }
                var copy: GitWorkingCopy?
                if let directory = location.directory {
                    if let cached = copies[directory] {
                        copy = cached
                    } else {
                        copy = readCopy(directory)
                        copies.updateValue(copy, forKey: directory)
                    }
                }
                found.append(ProjectBrowserEntry(session: session, copy: copy))
            }
            return found
        }
        job = Task {
            let found = await withTaskCancellationHandler {
                await worker.value
            } onCancel: {
                worker.cancel()
            }
            guard !Task.isCancelled, expected == generation else { return }
            reading = false
            // Without an answer the window keeps the chats it shows.
            guard let found else { return }
            let latest = Dictionary(uniqueKeysWithValues: snapshots.map { ($0.id, $0) })
            entries = found.compactMap { entry in
                latest[entry.id].map { ProjectBrowserEntry(session: $0, copy: entry.copy) }
            }
        }
    }

    func stop() {
        generation += 1
        openGeneration += 1
        job?.cancel()
        job = nil
        entries = []
        snapshots = []
        folders = nil
        profileSessions = []
        claudeUsage = nil
        reading = false
        readsTranscripts = false
        message = nil
    }

    func open(_ entry: ProjectBrowserEntry) {
        guard let folders, let snapshot = snapshots.first(where: { $0.id == entry.id }) else { return }
        message = nil
        let expected = openGeneration
        let clicked = generation
        let locate = locate
        Task {
            // Archive, closure or PID reuse between presentation and click invalidates the link.
            let location = await Task.detached(priority: .userInitiated) { locate(snapshot, folders) }.value
            guard openGeneration == expected else { return }
            guard let location else {
                // No facts of the chat are no answer about it, not a sign that it is gone.
                guard ![snapshot].facts.isEmpty else { return }
                let missed = CatalogCore.missed(
                    clicked: snapshot, now: snapshots.first { $0.id == entry.id },
                    readMayBeOlder: reading || generation != clicked)
                switch missed {
                case .askAgain?:
                    open(entry)
                    return
                case .gone?: entries.removeAll { $0.id == entry.id }
                case .goneAndReread?:
                    entries.removeAll { $0.id == entry.id }
                    readAgain()
                case nil: return
                }
                message = CatalogCore.words.chatGone
                return
            }
            if !openLink(location.link) { message = "macOS could not open this chat." }
        }
    }
}

@MainActor
final class ProjectBrowserWindow: NSWindowController, NSWindowDelegate {
    let model = ProjectBrowserModel()
    private let refresh: () -> Void

    init(waitingChats: WaitingChatsModel, settings: @escaping () -> Void, refresh: @escaping () -> Void) {
        self.refresh = refresh
        let window = NSWindow(
            contentRect: NSRect(x: 0, y: 0, width: 840, height: 540),
            styleMask: [.titled, .closable, .resizable, .miniaturizable], backing: .buffered, defer: false)
        window.title = CatalogCore.words.windowTitle
        window.isReleasedWhenClosed = false
        window.contentMinSize = NSSize(width: 700, height: 370)
        window.center()
        super.init(window: window)
        window.contentView = NSHostingView(
            rootView: ProjectBrowserView(model: model, waitingChats: waitingChats, refresh: refresh, settings: settings)
        )
        window.delegate = self
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { nil }

    /// The screen the waiting chats open on: the beacon's, or the one with the pointer.
    static func waitingScreen(_ preferred: NSScreen?) -> NSScreen? {
        preferred ?? NSScreen.screens.first { $0.frame.contains(NSEvent.mouseLocation) }
    }

    func presentRecent(filter: ProjectBrowserFilter, on preferredScreen: NSScreen?) {
        guard let window else { return }
        model.showRecent(filter: filter)
        let wasKey = window.isKeyWindow
        let showsWaiting = filter == .waiting
        let targetScreen = showsWaiting ? Self.waitingScreen(preferredScreen) : nil

        // Waiting can open from another app's full-screen Space, including Split View.
        window.collectionBehavior =
            showsWaiting
            ? [.moveToActiveSpace, .canJoinAllApplications, .fullScreenAuxiliary]
            : [.moveToActiveSpace]
        window.level = showsWaiting ? .floating : .normal
        if let screen = targetScreen, !window.isVisible || !window.isOnActiveSpace || window.screen != screen {
            let area = screen.visibleFrame
            window.setFrameOrigin(
                NSPoint(x: area.midX - window.frame.width / 2, y: area.midY - window.frame.height / 2))
        }
        if window.isMiniaturized { window.deminiaturize(nil) }
        showWindow(nil)
        NSApp.activate(ignoringOtherApps: true)
        if wasKey { refresh() }
    }

    func windowDidBecomeKey(_ notification: Notification) { refresh() }

    func windowDidResignKey(_ notification: Notification) {
        guard let window, window.level == .floating else { return }
        window.level = .normal
        window.collectionBehavior = [.moveToActiveSpace]
    }

    func windowWillClose(_ notification: Notification) { model.stop() }
}

private struct ProjectBrowserView: View {
    @ObservedObject var model: ProjectBrowserModel
    let waitingChats: WaitingChatsModel
    let refresh: () -> Void
    let settings: () -> Void

    private let words = CatalogCore.words

    var body: some View {
        NavigationSplitView {
            List(selection: $model.scope) {
                Label(words.recent, systemImage: "clock").tag(ProjectBrowserScope.recent)
                Label(words.usageProfiles, systemImage: "chart.bar").tag(ProjectBrowserScope.profiles)
                Section(words.projects) {
                    ForEach(model.projects, id: \.commonDirectory) { copy in
                        VStack(alignment: .leading) {
                            Text(copy.projectURL.lastPathComponent)
                            Text(copy.projectURL.path).lineLimit(1).truncationMode(.middle).font(.caption)
                                .foregroundStyle(.secondary)
                        }
                        .help(copy.projectURL.path).tag(ProjectBrowserScope.project(copy.commonDirectory))
                    }
                    if model.sidebar.hasUnknown {
                        Label(words.unknownProject, systemImage: "questionmark.folder").tag(ProjectBrowserScope.unknown)
                    }
                }
            }
            .navigationSplitViewColumnWidth(min: 150, ideal: 205)
        } detail: {
            if model.scope == .profiles, let folders = model.folders {
                UsageProfilesView(
                    folders: folders, defaultClaudeUsage: model.claudeUsage, sessions: model.profileSessions,
                    readsTranscripts: model.readsTranscripts)
            } else {
                chats
            }
        }
        .toolbar {
            Button(action: settings) { Label("Settings", systemImage: "gearshape") }
        }
    }

    private var chats: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack {
                TextField(words.searchPrompt, text: $model.search)
                Button(action: refresh) { Label(words.refresh, systemImage: "arrow.clockwise") }
                    .keyboardShortcut("r", modifiers: .command)
            }
            Picker("Filter", selection: $model.filter) {
                ForEach(ProjectBrowserFilter.allCases, id: \.self) { Text($0.rawValue).tag($0) }
            }.pickerStyle(.segmented)
            if model.showsWaitingChats {
                WaitingChatsView(model: waitingChats, search: model.search, projectEntries: model.entries)
            } else {
                desktopChats
            }
        }.padding()
    }

    @ViewBuilder
    private var desktopChats: some View {
        if model.entries.contains(where: { $0.session.phase.claimsWork }) {
            TimelineView(.periodic(from: .now, by: 15)) { context in
                chatList(now: context.date)
            }
        } else {
            chatList(now: .now)
        }
        if let message = model.message { Text(message).foregroundStyle(.secondary) }
        Text(words.note).font(.caption).foregroundStyle(.secondary)
    }

    @ViewBuilder
    private func chatList(now: Date) -> some View {
        let rows = model.visibleRows(now: now)
        if rows.isEmpty {
            ContentUnavailableView(
                model.reading ? words.reading : words.noMatch, systemImage: "bubble.left.and.bubble.right")
        } else {
            List(rows) { row in
                let entry = row.entry
                Button {
                    model.open(entry)
                } label: {
                    VStack(alignment: .leading, spacing: 3) {
                        HStack {
                            Text(row.title).font(.headline)
                            Spacer()
                            Text(entry.session.lastObservedAt, style: .relative).font(.caption)
                                .help(entry.session.lastObservedAt.formatted())
                        }
                        Text(row.detail).lineLimit(2).font(.caption).foregroundStyle(.secondary)
                    }
                    .frame(maxWidth: .infinity, alignment: .leading).contentShape(Rectangle())
                }.buttonStyle(.plain)
            }
        }
    }
}
