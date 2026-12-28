import AgentWatchCore
import AgentWatchCoreBridge
import AgentWatchIngress
import AgentWatchLookup
import AppKit

@MainActor
final class AppDelegate: NSObject, NSApplicationDelegate {
    private var statusItem: NSStatusItem?
    private var statusMenu: StatusMenu?
    private let dock = DockPresence()
    /// The counts drawn into the status item, or `nil` while it shows the plain app glyph.
    private var menuBarIconView: MenuBarIconView?
    /// What the icon is currently showing. Kept so that the drawing follows a change rather
    /// than every report: most of what happens to a session moves none of these four numbers.
    private var menuBarCounts = SessionAttentionCounts.empty
    /// The phases the icon was last drawn for.
    private var menuBarPhases: [SessionPhase: Int] = [:]
    private let installer = ToolingInstaller()
    /// What the widget says instead of "No active sessions", as last read from the agents'
    /// own configuration files. Read at four moments, shown on every redraw.
    private var widgetComplaint: String?
    private let singleInstanceCoordinator: SingleInstanceCoordinator
    private let settings: WidgetSettingsStore
    private let frameStore: HUDFrameStore
    private let themes: ThemeStore
    private let rowLayouts: RowLayoutStore
    private let preferences: PreferenceFile
    private let updater: AppUpdater
    private let resourceSettings: ResourceSettings
    private let heard = AgentHeardStore()
    /// Each session's peak memory and CPU time, for when it has closed.
    private let resourceHistory = ResourceHistoryStore()
    private lazy var resourceMonitor: ResourceMonitor = {
        let monitor = ResourceMonitor(isEnabled: resourceSettings.isEnabled)
        monitor.onLog = { [weak self] message in
            self?.recordDebug(message)
        }
        monitor.onCleared = { [weak self] in
            guard let self else { return }
            statusMenu?.refreshSummary()
            hudController.resourcesChanged()
            if mainWindow.settings.isShowingResources {
                mainWindow.settings.refresh()
            }
        }
        monitor.onReport = { [weak self] report in
            guard let self else { return }
            resourceHistory.add(report)
            statusMenu?.refreshSummary()
            hudController.resourcesChanged()
            if mainWindow.settings.isShowingResources {
                mainWindow.settings.refresh()
            }
        }
        return monitor
    }()
    /// Keeps the combination that hides and shows the widget agreeing with the setting.
    private lazy var shortcuts = WidgetShortcutController(
        settings: settings,
        registrar: GlobalShortcutRegistrar(),
        onToggle: { [weak self] in
            self?.toggleWidget()
        }
    )
    private let history = SessionHistoryStore()
    private lazy var orderBook = SessionOrderBook(settings: settings)
    private lazy var tooling: ToolingCoordinator = {
        let coordinator = ToolingCoordinator(
            installer: installer,
            heard: heard,
            extraFolders: { [weak self] in self?.settings.extraAgentFolders ?? [:] },
            setExtraFolders: { [weak self] source, paths in
                self?.settings.setExtraFolders(paths, for: source) ?? false
            },
            chooseFolder: { [weak self] source in self?.chooseAgentFolder(for: source) },
            programs: { [weak self] source in
                AgentInstallationLookup.choice(for: source, chosen: self?.settings.agentProgram(for: source))
            },
            codexToStart: { [weak self] in
                let chosen = self?.settings.agentProgram(for: .codex)
                return { AgentInstallationLookup.startable(.codex, chosen: chosen) }
            },
            setProgram: { [weak self] source, stored in
                self?.settings.setAgentProgram(stored, for: source) ?? false
            }
        )
        coordinator.onLog = { [weak self] message in
            self?.recordDebug(message)
        }
        // One change, everything that shows it. The widget's complaint and the page that
        // describes the same installation used to be refreshed by whoever remembered to.
        coordinator.onChange = { [weak self] in
            guard let self else { return }
            refreshToolingComplaint()
            // A page that is not on screen reads the disk when it next is.
            if mainWindow.settings.isShowingTooling {
                mainWindow.settings.tooling.reread()
            }
        }
        return coordinator
    }()

    private lazy var supervisor: SessionSupervisor = SessionSupervisor(
        settings: settings,
        extraAgentFolders: { [weak self] in self?.settings.extraAgentFolders ?? [:] },
        heard: heard,
        history: history,
        liveAgentProcesses: AgentWatchPaths.isDevelopmentBuild ? { [] } : nil,
        claudeUsage: ClaudeUsageFeed.live(
            home: AgentWatchPaths.homeDirectory(),
            chosenProgram: { [weak self] in self?.settings.agentProgram(for: .claude) }),
        onChange: { [weak self] sessions, usageLimits in
            // Re-read before the widget is told, not after: the complaint travels with the
            // sessions now, so reading it afterwards would draw this report with the previous
            // answer. Only with no rows shown, which is the only time the complaint is on screen
            // — and the one time it can be stale, because `unheard` becomes `arrived` the
            // moment an event lands and nothing else here would notice.
            if let self, Self.drawsNoRow(sessions, headlessRunsShown: self.settings.showsHeadlessRuns) {
                self.readToolingComplaint()
            }
            self?.renderWidget(sessions: sessions, usageLimits: usageLimits)
            self?.updateProjects(sessions)
            self?.resourceMonitor.sessionsChanged(sessions)
            self?.resourceHistory.sessionsChanged(sessions)
        },
        onNotableEvent: { [weak self] message in
            self?.recordDebug(message)
        }
    )
    private lazy var hudController: HUDPanelController = {
        let controller = HUDPanelController(
            reach: { [weak self] snapshot in
                self?.supervisor.reach(for: snapshot) ?? .nowhere
            },
            focus: { [weak self] snapshot in
                self?.supervisor.focus(snapshot) ?? .nothingRaised
            },
            remove: { [weak self] snapshot in
                self?.supervisor.remove(snapshot)
            },
            endAgent: { [weak self] sessionID in
                self?.supervisor.endAgent(ofSessionWithID: sessionID)
            },
            background: themes.textBackground,
            lampScheme: themes.look.lampScheme,
            backgroundOpacity: themes.look.widgetOpacity,
            style: WidgetStyle(scale: settings.scale),
            frameStore: frameStore,
            settings: settings,
            rowLayouts: rowLayouts
        )
        controller.questionHolds = { [weak self] session in
            self?.supervisor.endAgentQuestionHolds(for: session) ?? false
        }
        controller.openProjects = { [weak self] in self?.showProjects() }
        controller.openSettings = { [weak self] in self?.showWidgetSettings() }
        controller.openSetup = { [weak self] in
            self?.showSetupGuide()
        }
        controller.resources = { [weak self] in
            guard let self else { return WidgetResources() }
            return WidgetResources(
                isWatching: resourceSettings.isEnabled,
                showsInCard: resourceSettings.showsInCard,
                report: resourceMonitor.report)
        }
        controller.wantsFreshResources = { [weak self] in
            self?.resourceMonitor.sampleSoon()
        }
        // The order the menu shows too — see `SessionOrderBook`.
        controller.order = { [orderBook] sessions, now in
            orderBook.order(sessions, now: now)
        }
        return controller
    }()
    private(set) lazy var loginStart = LoginStart.live()
    private lazy var mainWindow: MainWindowController = {
        let controller = MainWindowController(
            settings: SettingsModel(
                themes: themes,
                settings: settings,
                rowLayouts: rowLayouts,
                shortcuts: shortcuts,
                host: self,
                version: updater.ownVersion,
                codexTrust: tooling.codexTrust
            ),
            waitingChats: waitingChats)
        controller.refreshProjects = { [weak self] in
            guard let self else { return }
            updateProjects(supervisor.sessions, refresh: true)
        }
        controller.cameToSettings = { [weak self] in
            self?.openSettingsFileAgain()
            // Somebody may be coming back from System Settings, which has the same switch.
            self?.loginStart.read()
        }
        return controller
    }()
    private lazy var waitingChats = WaitingChatsModel(
        focus: { [weak self] id in
            guard let self else { return .nothingRaised }
            let click = supervisor.focusSession(id: id, requireDesktopLink: true)
            if click == .raised, dock.finished(mainWindow.window) {
                mainWindow.returnToSettings()
            }
            return click
        },
        resetBeacon: { [weak self] id in self?.supervisor.resetCodexQuestionBeacon(forSessionWithID: id) })
    private lazy var fullScreenDot = FullScreenDot(
        menu: WaitingBeaconMenu(
            canReset: { [weak self] in self?.waitingChats.canResetBeacon == true },
            reset: { [weak self] in self?.waitingChats.resetEveryBeacon() },
            settings: { [weak self] in
                self?.mainWindow.settings.go(.waitingBeacon)
                self?.showWidgetSettings()
            }),
        openWaiting: { [weak self] screen in self?.navigate(to: .waiting, on: screen) })
    private var pendingDestination: WatchDestination?
    private var readyForNavigation = false
    private var appearanceObservation: NSKeyValueObservation?
    private lazy var themeChange = CoalescedWork { [weak self] in
        self?.applyTheme()
    }
    #if DEBUG
        private var themeDragProbe: ThemeDragProbe?
    #endif
    private let debugLog = EventDebugLog()
    private lazy var debugController = EventDebugWindowController(
        initialEntries: debugLog.recentEntries(), onClose: { [weak self] in self?.mainWindow.settings.refresh() })
    private lazy var ingress = HookIngressController(
        socketURL: { [singleInstanceCoordinator] in singleInstanceCoordinator.socketURL() },
        ingest: { [weak self] request in
            guard let self else { return nil }
            let event = self.supervisor.ingest(request)
            if self.mainWindow.settings.isShowingTooling {
                self.mainWindow.settings.tooling.receivedEvents(self.tooling.receivedSources)
            }
            return event
        },
        reveal: { [weak self] in self?.revealExistingInstance() },
        log: { [weak self] message in self?.recordDebug(message) }
    )

    /// - Parameter preferences: the one settings file, shared by every store that reads it.
    ///   Two of these over one file would each keep a copy the other's writes never reach.
    init(
        singleInstanceCoordinator: SingleInstanceCoordinator,
        preferences: PreferenceFile = PreferenceFile()
    ) {
        self.singleInstanceCoordinator = singleInstanceCoordinator
        self.preferences = preferences
        self.updater = AppUpdater(preferences: preferences)
        resourceSettings = ResourceSettings(preferences: preferences)
        settings = WidgetSettingsStore(preferences: preferences)
        frameStore = HUDFrameStore(preferences: preferences)
        themes = ThemeStore(
            preferences: preferences,
            folder: AgentWatchPaths.supportDirectory()?.appendingPathComponent("Themes", isDirectory: true)
        )
        rowLayouts = RowLayoutStore(preferences: preferences)
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        dock.onEmpty = { [weak self] in self?.updater.showHeldOffer() }
        dock.onLeft = { [weak self] in self?.mainWindow.joinOrdinaryWindows() }
        NSApplication.shared.mainMenu = MainMenu.make(settings: #selector(openSettings), target: self)
        // Wired here rather than at construction: the collaborators it reaches are built
        // lazily, and a write during start-up would otherwise build them out of order.
        settings.onChange = { [weak self] setting in
            self?.settingChanged(setting)
        }
        themes.onChange = { [weak self] setting in
            self?.settingChanged(setting)
        }
        appearanceObservation = NSApplication.shared.observe(\.effectiveAppearance) { [weak self] _, _ in
            MainActor.assumeIsolated {
                if self?.themes.mode == .auto {
                    self?.settingChanged(.theme)
                }
            }
        }
        // Reduce Transparency decides what the panels are made of, and so what the text on them
        // is drawn for.
        NSWorkspace.shared.notificationCenter.addObserver(
            self, selector: #selector(displayOptionsChanged),
            name: NSWorkspace.accessibilityDisplayOptionsDidChangeNotification, object: nil)
        rowLayouts.onChange = { [weak self] setting in
            self?.settingChanged(setting)
        }
        // Both once the run loop is free: the write that found the file changed is one step of
        // somebody's own work, and a menu that is open keeps its lines.
        preferences.onEditedByHand = { [weak self] in
            RunLoop.main.perform(inModes: [.default]) {
                MainActor.assumeIsolated { self?.applyEditsByHand() }
            }
        }
        preferences.onKeptAside = { [weak self] kept in
            RunLoop.main.perform(inModes: [.default]) {
                MainActor.assumeIsolated { self?.fileWasKeptAside(kept) }
            }
        }
        // Before anything reads a setting.
        seedDefaults()
        ThemeInUse.look = themes.look
        ThemeInUse.timing = themes.theme.timing.clamped
        if !preferences.isSaved {
            recordDebug("Settings · \(SettingsWords.general.notSaved)")
        }
        configureStatusItem()
        // Claimed at every launch, not only at install time. Hooks name the link, so the link
        // has to name a file that exists — and the copy that just started is the one that
        // certainly does, however the previous holder's build directory ended up.
        tooling.refreshSenderLink()
        // Before the widget is shown, so a first launch with nothing installed explains
        // itself in its first frame rather than after the first menu is opened.
        refreshToolingComplaint()
        if settings.showsWidget {
            hudController.show()
        }
        // Restoring before listening, so the sessions of the last launch keep the row order
        // and the project names they had. An event that arrives first is still the live truth
        // and a memory never overwrites it — but it would come in as a brand new session.
        supervisor.start()
        ingress.start()
        readyForNavigation = true
        if let pendingDestination {
            self.pendingDestination = nil
            navigate(to: pendingDestination)
        }
        // After the widget is on screen: the shortcut's whole job is to take it away again.
        applyShortcut()
        updater.checkAfterLaunch()
        #if DEBUG
            // The probes write settings as they draw — the mode, the order, the row — so they
            // run on a copy of the state only, never on a person's own.
            let probes = [
                "AGENT_WATCH_SETTINGS_SNAPSHOT", "AGENT_WATCH_WIDGET_SNAPSHOT", "AGENT_WATCH_THEME_DRAG_PROBE",
            ]
            let environment = ProcessInfo.processInfo.environment
            if probes.contains(where: { environment[$0] != nil }), environment["AGENT_WATCH_SUPPORT_DIR"] == nil {
                FileHandle.standardError.write(Data("a probe runs only with AGENT_WATCH_SUPPORT_DIR set\n".utf8))
                NSApplication.shared.terminate(nil)
                return
            }
            if let directory = ProcessInfo.processInfo.environment["AGENT_WATCH_SETTINGS_SNAPSHOT"] {
                mainWindow.snapshot(into: URL(fileURLWithPath: directory)) {
                    NSApplication.shared.terminate(nil)
                }
            }
            if let directory = ProcessInfo.processInfo.environment["AGENT_WATCH_WIDGET_SNAPSHOT"] {
                snapshotWidget(into: URL(fileURLWithPath: directory))
            }
            if let file = ProcessInfo.processInfo.environment["AGENT_WATCH_THEME_DRAG_PROBE"] {
                themeDragProbe = ThemeDragProbe(window: mainWindow, file: URL(fileURLWithPath: file))
                themeDragProbe?.start()
            }
        #endif
    }

    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool {
        false
    }

    /// The Dock icon stands for the windows, so Quit in its menu closes them and the watching goes
    /// on. Every other way to quit ends the app: its own menus, an update, logging out.
    func applicationShouldTerminate(_ sender: NSApplication) -> NSApplication.TerminateReply {
        guard DockPresence.isAskedByTheDock(NSAppleEventManager.shared().currentAppleEvent) else {
            return .terminateNow
        }
        dock.closeWindows()
        return .terminateCancel
    }

    func applicationWillTerminate(_ notification: Notification) {
        dock.onEmpty = nil
        ingress.stop()
        supervisor.stop()
        resourceMonitor.stop()
        resourceHistory.save()
        debugController.close()
        hudController.shutdown()
        if let statusItem {
            NSStatusBar.system.removeStatusItem(statusItem)
        }
        // Last, because it may wait: everything else is saved by now.
        loginStart.finishChange()
    }

    func revealExistingInstance() {
        openSettingsFileAgain()
        hudController.show()
        settings.setShowsWidget(true)
        NSApplication.shared.activate(ignoringOtherApps: true)
    }

    private func configureStatusItem() {
        let item = NSStatusBar.system.statusItem(withLength: NSStatusItem.squareLength)
        let menu = StatusMenu(settings: settings, host: self)
        item.menu = menu.menu
        statusMenu = menu
        statusItem = item
        applyMenuBarIcon()
        // Made now: it asks macOS at once, and the first opening of the menu has the answer.
        _ = loginStart
    }

    /// Puts the status item into whichever of its styles the setting asks for.
    private func applyMenuBarIcon() {
        guard let item = statusItem, let button = item.button else {
            return
        }
        let view = menuBarIconView ?? makeMenuBarIconView()
        guard view.show(menuBarCells, as: settings.menuBarIconStyle) else {
            // A symbol the running system does not have. Fail-open, like every other reading
            // of something this app does not own.
            showPlainStatusGlyph(on: item)
            return
        }
        menuBarIconView = view
        button.image = nil
        if view.superview !== button {
            button.addSubview(view)
        }
        if let length = view.itemLength {
            item.length = length
        }
        view.fill(button)
        updateStatusItemWording()
    }

    /// The states the icon is set to show, with their counts.
    private var menuBarCells: [MenuBarIconCell] {
        MenuBarIconCell.cells(for: menuBarCounts, showing: settings.menuBarIconAttentions)
    }

    private func updateWaitingBeacon() {
        fullScreenDot.show(
            waitingCount: waitingChats.rows.count, enabled: settings.showsFullScreenDot,
            scope: settings.waitingBeaconScope)
    }

    private func makeMenuBarIconView() -> MenuBarIconView {
        let view = MenuBarIconView()
        // The view draws itself and therefore knows its width first; the item's length is not
        // its to set.
        view.onLengthChange = { [weak self] length in
            self?.statusItem?.length = length
        }
        return view
    }

    /// What shipped before the counts existed, kept only for the grid's missing symbols: a
    /// template glyph on a `squareLength` item, 22 pt. That length matters — the same glyph on
    /// a `variableLength` item measures 32 pt, 10 pt wider for an icon that shows less.
    private func showPlainStatusGlyph(on item: NSStatusItem) {
        menuBarIconView?.removeFromSuperview()
        menuBarIconView = nil
        let image = NSImage(
            systemSymbolName: "circle.grid.2x2.fill",
            accessibilityDescription: "Agent Watch"
        )
        image?.isTemplate = true
        item.length = NSStatusItem.squareLength
        item.button?.image = image
        item.button?.toolTip = "Agent Watch"
        item.button?.setAccessibilityLabel("Agent Watch")
    }

    /// The tooltip and the accessibility label say what the icon says, in the menu's words.
    private func updateStatusItemWording() {
        let line = MenuBarSummaryText.line(for: menuBarCounts)
        statusItem?.button?.toolTip = "Agent Watch — \(line)"
        statusItem?.button?.setAccessibilityLabel("Agent Watch. \(line)")
    }

    /// Redraws the icon, and only when one of its four numbers has moved.
    ///
    /// All four, not only the states shown: the tooltip below says every one of them. The
    /// view skips a drawing whose cells have not changed, so a number the icon does not show
    /// moves nothing on the bar.
    private func updateMenuBarIcon(sessions: [SessionSnapshot]) {
        let previousWaitingCount = waitingChats.rows.count
        waitingChats.update(sessions)
        if waitingChats.rows.count != previousWaitingCount {
            updateWaitingBeacon()
        }
        let counts = SessionAttentionCounts(sessions: sessions)
        let phases = ThemeInUse.phases
        let phasesMatter = ThemeInUse.look.isRedrawn(forPhases: phases, after: menuBarPhases)
        menuBarPhases = phases
        guard counts != menuBarCounts || phasesMatter else {
            return
        }
        menuBarCounts = counts
        menuBarIconView?.show(menuBarCells, as: settings.menuBarIconStyle)
        updateStatusItemWording()
        statusMenu?.refreshSummary()
    }

    /// Keeps the widget's own complaint in step with what is actually installed.
    ///
    /// Cheap — it reads two small files — and it runs where the widget is redrawn rather than
    /// on a timer, so the message cannot outlive the problem that produced it: at launch, when
    /// the tooling menu opens, after a tooling change, and whenever the widget empties, which
    /// is when this message is the thing a person is looking at.
    ///
    /// Reading and showing are two steps because they happen at different rates: the files
    /// are read at those four moments, while the widget is drawn on every event. What is read
    /// here is `ToolingRules.complaint`; it is kept and travels with the next state.
    private func refreshToolingComplaint() {
        readToolingComplaint()
        renderWidget()
    }

    /// Whether the widget has no row to draw, and so says what keeps it empty. A hidden headless
    /// run is no row, though the app follows it.
    static func drawsNoRow(_ sessions: [SessionSnapshot], headlessRunsShown: Bool) -> Bool {
        sessions.shown(includingHeadlessRuns: headlessRunsShown).isEmpty
    }

    private func readToolingComplaint() {
        widgetComplaint = tooling.complaint()
    }

    /// Hands the widget everything it shows, in one value.
    ///
    /// Sessions come from the supervisor unless a report is being passed through — during
    /// that report the supervisor is mid-publish, and asking it again would re-derive the
    /// same list it is already handing over.
    private func renderWidget(
        sessions: [SessionSnapshot]? = nil,
        usageLimits: [AgentUsageLimits]? = nil
    ) {
        let shown = (sessions ?? supervisor.sessions).shown(includingHeadlessRuns: settings.showsHeadlessRuns)
        hudController.render(
            WidgetState(
                sessions: shown,
                usageLimits: usageLimits ?? supervisor.usageLimits,
                complaint: widgetComplaint
            )
        )
        // The same list, and the same moment. A second source of sessions for the status item
        // would be a second answer to the question this app exists to answer once. After the
        // widget, which says what phases the theme's colours are for.
        updateMenuBarIcon(sessions: shown)
    }

    private var transcriptAccessGeneration = 0
    private var worktreeLookupGeneration = 0
    private var worktreeFolderRead: Task<Set<URL>?, Never>?

    private func transcriptAccessChanged() {
        transcriptAccessGeneration += 1
        worktreeFolderRead?.cancel()
    }

    /// Said out loud, because the alternative is a person's settings apparently reset for no
    /// reason. The settings window says it too (`settingsFileNote`).
    private func fileWasKeptAside(_ kept: URL) {
        SupervisorLogCore.line(.settingsKept(name: kept.lastPathComponent)).map { recordDebug($0) }
        mainWindow.settings.refresh()
    }

    /// A fresh install gets the whole configuration written out, and a version that adds a
    /// setting fills in that key alone.
    private func seedDefaults() {
        let owners: [PreferenceDefaults] = [
            settings, frameStore, themes, rowLayouts, updater, resourceSettings,
        ]
        var everyDefault: [String: JSONValue] = [:]
        for owner in owners {
            everyDefault.merge(owner.defaultValues) { existing, _ in existing }
        }
        preferences.seed(everyDefault)
    }

    /// The person came to the settings, or is about to reset some: a reset has to know what the file
    /// says now, or an edit made by hand would come back after it.
    func openSettingsFileAgain() {
        if preferences.openAgain() { return applySettingsFile() }
        let wasSaved = preferences.isSaved
        preferences.lookAgain()
        applyEditsByHand()
        if preferences.isSaved != wasSaved { mainWindow.settings.refresh() }
    }

    /// Not while a mouse button is down: the person may be dragging the widget or its edge, and the
    /// frame would change under the pointer.
    private func applyEditsByHand() {
        guard !preferences.editedByHand.isEmpty else { return }
        guard NSEvent.pressedMouseButtons == 0 else {
            let timer = Timer(timeInterval: 0.1, repeats: false) { [weak self] _ in
                MainActor.assumeIsolated { self?.applyEditsByHand() }
            }
            return RunLoop.main.add(timer, forMode: .default)
        }
        applySettingsFile(edited: preferences.takeEditedKeys())
    }

    /// The settings came from the file and not from a control: it would not open earlier and now
    /// did, or a person edited these keys in it while the app ran.
    private func applySettingsFile(edited: Set<String>? = nil) {
        seedDefaults()
        // The themes lie beside the file, and may have been as much out of reach.
        themes.reload()
        updater.followSetting()
        // First, before anything makes the widget save the place and size it has meanwhile.
        if let edited {
            hudController.followEditedFrame(
                placeEdited: !edited.isDisjoint(with: HUDFrameStore.placeKeys),
                sizeEdited: !edited.isDisjoint(with: HUDFrameStore.sizeKeys), scale: settings.scale)
        } else {
            hudController.returnToSavedFrame(scale: settings.scale)
        }
        if settings.showsWidget != isWidgetVisible {
            hudController.toggle()
        }
        // The scale is in force already, and announced it would also show a hidden widget.
        for setting in WidgetSetting.allCases where setting != .scale {
            settingChanged(setting)
        }
        watchesResources = resourceSettings.isEnabled
        mainWindow.settings.refresh()
    }

    /// Who has to be told when a setting changes, written once rather than by every writer:
    /// a writer that forgot one would leave a setting that appears not to work and then fixes
    /// itself minutes later.
    private func settingChanged(_ setting: WidgetSetting) {
        switch setting {
        case .interactionLocks:
            hudController.refreshInteractionLocks()
        case .rowLayout:
            // Not `supervisor.publish()`: that reports the same sessions, and the widget
            // skips a report that changes nothing so the row under the pointer survives.
            hudController.refreshSettings()
        case .closedSessionRetention:
            statusMenu?.refresh()
            supervisor.runMaintenance()
        case .transcriptPollInterval:
            transcriptAccessChanged()
            supervisor.transcriptSettingsChanged()
            updateProjects(supervisor.sessions)
            statusMenu?.refresh()
        case .theme:
            // Once per turn of the run loop, however many changes arrive in it (`CoalescedWork`).
            themeChange.request()
        case .scale:
            // Read back from the store, which clamps: a control that passed its own raw value
            // would draw the widget at a size the saved setting does not hold, and the next
            // launch would show a different widget.
            hudController.setScale(settings.scale)
            widgetWasShown()
        case .toggleShortcut:
            applyShortcut()
        case .menuBarIcon:
            applyMenuBarIcon()
            updateWaitingBeacon()
        case .sessionOrder:
            // A new order is a new set of rows, and the menu's lines follow it as well. Written
            // by the settings window, so nothing else refreshes them.
            hudController.refreshSettings()
            statusMenu?.refreshSessions()
        case .menuSessions:
            statusMenu?.refreshSessions()
        case .headlessRuns:
            renderWidget()
            statusMenu?.refreshSessions()
        case .agentFolders:
            transcriptAccessChanged()
            supervisor.transcriptFoldersChanged()
            updateProjects(supervisor.sessions)
            refreshToolingComplaint()
            if mainWindow.settings.isShowingTooling {
                mainWindow.settings.tooling.reread()
            }
        }
    }

    /// Asks for a folder an agent is started with, beginning in the home folder and showing
    /// what is hidden there: every agent's folder is a dot-folder, which the panel otherwise
    /// leaves out.
    private func chooseAgentFolder(for source: AgentSource) -> URL? {
        let panel = NSOpenPanel()
        panel.canChooseDirectories = true
        panel.canChooseFiles = false
        panel.allowsMultipleSelection = false
        panel.showsHiddenFiles = true
        panel.directoryURL = AgentWatchPaths.homeDirectory()
        panel.prompt = "Add"
        panel.message =
            "Choose the folder \(AgentIcon.name(for: source)) is started with as "
            + "\(AgentFolders.variableName(for: source))."
        NSApp.activate(ignoringOtherApps: true)
        return panel.runModal() == .OK ? panel.url : nil
    }

    @objc private func displayOptionsChanged() {
        settingChanged(.theme)
    }

    /// The theme in use, drawn everywhere it shows.
    ///
    /// Read back from the theme rather than carried in the notification: the look clamps
    /// opacity to a non-zero floor, and a control that passed its own raw value would let the
    /// live widget reach full invisibility while the saved theme did not.
    private func applyTheme() {
        let look = themes.look
        ThemeInUse.look = look
        ThemeInUse.timing = themes.theme.timing.clamped
        hudController.setAppearance(
            background: themes.textBackground, lampScheme: look.lampScheme, opacity: look.widgetOpacity)
        // Not the menu's lines: it reads them, marks included, each time it opens, and
        // building them asks the process tree about every broken session.
        menuBarIconView?.show(menuBarCells, as: settings.menuBarIconStyle)
        fullScreenDot.refresh()
        mainWindow.settings.refresh()
    }

    /// Registers the combination and writes down what came of it.
    ///
    /// Said out loud because the failure is otherwise invisible: the menu deliberately prints
    /// nothing when the combination does not work, and the settings window is a place a person
    /// has to already suspect something before they open it.
    private func applyShortcut() {
        shortcuts.apply()
        recordDebug("Shortcut · \(shortcutStatusLine(shortcuts.status))")
    }

    #if DEBUG
        /// The widget over the real desktop, on glass in both modes from nearly clear to full
        /// colour, and on clear glass — the cases where glass is hardest to read.
        private func snapshotWidget(into directory: URL) {
            try? FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
            let cases: [(ThemeMode, CGFloat, WidgetMaterial)] = [
                (.dark, 0.05, .glass), (.dark, 0.5, .glass), (.dark, 1, .glass),
                (.light, 0.05, .glass), (.light, 1, .glass), (.dark, 1, .clearGlass),
            ]
            func run(_ index: Int) {
                guard index < cases.count else {
                    NSApplication.shared.terminate(nil)
                    return
                }
                let (mode, opacity, material) = cases[index]
                themes.select(mode)
                // Now rather than on the next turn, which would put the theme's own material
                // back over the one this picture is of.
                themeChange.runIfPending()
                ThemeInUse.look.widgetMaterial = material
                var look = themes.look
                look.widgetMaterial = material
                hudController.setAppearance(
                    background: look.textBackground(dark: themes.isDark),
                    lampScheme: look.lampScheme, opacity: opacity)
                DispatchQueue.main.asyncAfter(deadline: .now() + 1.5) { [self] in
                    if let window = hudController.window, let screen = NSScreen.screens.first {
                        let frame = window.frame.insetBy(dx: -24, dy: -24)
                        let rect = CGRect(
                            x: frame.minX, y: screen.frame.height - frame.maxY, width: frame.width, height: frame.height
                        )
                        guard let png = captureWindow(window.windowNumber, withDesktop: true, in: rect) else {
                            run(index + 1)
                            return
                        }
                        let name = "\(index)-\(material.rawValue)-\(mode.rawValue)-\(Int(opacity * 100)).png"
                        try? png.write(to: directory.appendingPathComponent(name))
                    }
                    run(index + 1)
                }
            }
            DispatchQueue.main.asyncAfter(deadline: .now() + 6) { run(0) }
        }
    #endif

    private func recordDebug(_ message: String) {
        guard let entry = debugLog.makeEntry(for: message) else { return }
        debugLog.append(entry)
        debugController.append(entry)
    }
}

extension AppDelegate: StatusMenuHost, SettingsHost {
    var attentionCounts: SessionAttentionCounts {
        menuBarCounts
    }

    var agentsResources: ResourceReport.AgentsText? {
        guard resourceSettings.isEnabled, resourceSettings.showsInMenu else {
            return nil
        }
        return resourceMonitor.report?.agents
    }

    var usageLimits: [AgentUsageLimits] {
        supervisor.usageLimits
    }

    var settingsFileNote: String? {
        guard preferences.isSaved else { return SettingsWords.general.notSaved }
        return preferences.unreadableFileKeptAt.flatMap {
            WidgetSettingsCore.keptAsideText($0.lastPathComponent)
        }
    }

    var isWidgetVisible: Bool {
        hudController.window?.isVisible == true
    }

    /// The switch in the menu. When macOS does not follow, the General page says why.
    func toggleLoginStart() {
        loginStart.set(!loginStart.isOn) { [weak self] in
            // The answer may come late, with the menu open again or a panel up: the window waits for them.
            RunLoop.main.perform(inModes: [.default]) {
                MainActor.assumeIsolated {
                    guard let self, self.loginStart.problem != nil else { return }
                    self.presentSettings(at: .general)
                }
            }
        }
    }

    var isEventDebugVisible: Bool {
        debugController.isVisible
    }

    var checksForUpdatesOnLaunch: Bool {
        get { updater.checksOnLaunch }
        set { updater.checksOnLaunch = newValue }
    }

    func worktreeSessionFolders() async -> WorktreeSessionReading? {
        guard !AgentWatchPaths.isDevelopmentBuild, ingress.isListening else { return nil }
        let observed = supervisor.sessions
        let folders = AgentFolders(home: AgentWatchPaths.homeDirectory(), extra: settings.extraAgentFolders)
        let readMetadata = settings.transcriptPollInterval != nil
        let generation = transcriptAccessGeneration
        worktreeLookupGeneration += 1
        let lookup = worktreeLookupGeneration
        worktreeFolderRead?.cancel()
        let worker = Task.detached(priority: .utility) {
            ProjectSessionLookup(folders: folders, transcriptFiles: readMetadata ? .live : nil)
                .openWorkingFolders(of: observed)
        }
        worktreeFolderRead = worker
        let paths = await withTaskCancellationHandler {
            await worker.value
        } onCancel: {
            worker.cancel()
        }
        if worktreeLookupGeneration == lookup { worktreeFolderRead = nil }
        guard !worker.isCancelled, let paths else { return nil }
        let reading = WorktreeSessionReading(folders: paths) { [weak self] in
            guard let self else { return false }
            return self.ingress.isListening && self.supervisor.sessions == observed
                && self.transcriptAccessGeneration == generation
        }
        return reading.isCurrent() ? reading : nil
    }

    var watchesResources: Bool {
        get { resourceSettings.isEnabled }
        set {
            resourceSettings.setEnabled(newValue)
            resourceMonitor.setEnabled(newValue)
            statusMenu?.refreshSummary()
            hudController.resourcesChanged()
        }
    }

    var showsResourcesInMenu: Bool {
        get { resourceSettings.showsInMenu }
        set {
            resourceSettings.setShowsInMenu(newValue)
            statusMenu?.refreshSummary()
        }
    }

    var showsResourcesInCard: Bool {
        get { resourceSettings.showsInCard }
        set {
            resourceSettings.setShowsInCard(newValue)
            hudController.resourcesChanged()
        }
    }

    var resourceReport: ResourceReport? {
        resourceMonitor.report
    }

    var isReadingResources: Bool {
        resourceMonitor.isSampling
    }

    var isReadingTranscripts: Bool {
        supervisor.isReadingTranscripts
    }

    var transcriptFaultedSessionCount: Int {
        supervisor.faultedSessionCount
    }

    var sessions: [SessionSnapshot] {
        orderBook.order(supervisor.sessions.shown(includingHeadlessRuns: settings.showsHeadlessRuns), now: .now)
    }

    func reach(for snapshot: SessionSnapshot) -> SessionReach {
        supervisor.reach(for: snapshot)
    }

    func endAgentQuestionHolds(for session: SessionSnapshot) -> Bool {
        supervisor.endAgentQuestionHolds(for: session)
    }

    /// Looked up at the click, not taken from when the menu opened: the session may have moved
    /// on, or gone, while the menu stood open.
    func focusSession(id: String) -> SessionClick {
        supervisor.focusSession(id: id)
    }

    func endAgent(ofSessionWithID id: String) {
        supervisor.endAgent(ofSessionWithID: id)
    }

    func menuWillOpen() {
        // A listener that could not start is asked again here: until it runs, no hook arrives.
        ingress.start()
        // Opening the menu is a person asking what is going on, which is the moment an agent
        // the app has never heard from is most worth finding. It costs about a millisecond
        // and saves a timer: see `SessionSupervisor.discoverAgentProcesses`.
        supervisor.discoverAgentProcesses()
        // The figure beside the summary should be no older than the opening.
        resourceMonitor.sampleSoon()
        // The files belong to other programs and other people, so what the widget complains
        // about is read again rather than remembered from the last time this app looked.
        refreshToolingComplaint()
    }

    func showShortcut(on item: NSMenuItem) {
        shortcuts.showShortcut(on: item)
    }

    /// Showing the widget also flashes it, so it is found wherever it sits. The menu and the
    /// shortcut both come here, and the settings window's switch follows either.
    func toggleWidget() {
        let shows = !isWidgetVisible
        openSettingsFileAgain()
        if isWidgetVisible != shows { hudController.toggle() }
        if isWidgetVisible {
            hudController.highlight()
        }
        widgetWasShown()
    }

    func application(_ application: NSApplication, open urls: [URL]) {
        let destinations = urls.compactMap {
            WatchDestination(url: $0, development: AgentWatchPaths.isDevelopmentBuild)
        }
        guard let destination = destinations.last else { return }
        if readyForNavigation { navigate(to: destination) } else { pendingDestination = destination }
    }

    func applicationShouldHandleReopen(_ sender: NSApplication, hasVisibleWindows flag: Bool) -> Bool {
        guard readyForNavigation, !dock.bringBack() else { return false }
        switch mainWindow.tabs.current {
        case .projects: showProjects()
        case .settings: showWidgetSettings()
        }
        return false
    }

    private func navigate(to destination: WatchDestination, on screen: NSScreen? = nil) {
        switch destination {
        case .projects: showProjects()
        case .waiting: presentProjects(filter: .waiting, on: screen)
        case .settings: showWidgetSettings()
        }
    }

    func showProjects() { presentProjects(filter: .all) }

    private func presentProjects(filter: ProjectBrowserFilter, on screen: NSScreen? = nil) {
        willShow(mainWindow.window, on: filter == .waiting ? MainWindowController.waitingScreen(screen) : nil)
        mainWindow.presentProjects(filter: filter, on: screen)
    }

    private func updateProjects(_ sessions: [SessionSnapshot], refresh: Bool = false) {
        guard mainWindow.followsProjects else { return }
        let folders = AgentFolders(home: AgentWatchPaths.homeDirectory(), extra: settings.extraAgentFolders)
        mainWindow.projects.update(
            sessions, folders: folders,
            claudeUsage: supervisor.usageLimits.first { $0.source == .claude },
            readsTranscripts: settings.transcriptPollInterval != nil, refresh: refresh)
    }

    func showWidgetSettings() {
        presentSettings()
    }

    @objc private func openSettings() { showWidgetSettings() }

    private func presentSettings(at page: SettingsPage? = nil) {
        openSettingsFileAgain()
        loginStart.read()
        willShow(mainWindow.window)
        mainWindow.presentSettings(at: page)
    }

    private func willShow(_ window: NSWindow?, on screen: NSScreen? = nil) {
        guard let window else { return }
        let target = screen ?? window.screen ?? NSScreen.main
        dock.willShow(window, overFullScreen: target.map(FullScreenDot.isFullScreen) ?? false)
    }

    /// `Connect Agent →` in the empty widget: the settings window, on the Tooling page, at the
    /// guide's first step.
    func showSetupGuide() {
        mainWindow.settings.tooling.startSetup()
        mainWindow.settings.go(.tooling)
        presentSettings()
    }

    func toolingFacts() -> ToolingFacts {
        var facts = tooling.facts
        if case let .active(shortcut) = shortcuts.status {
            facts.widgetShortcut = shortcut.displayed
        }
        return facts
    }

    func pressTooling(_ press: ToolingPress) {
        tooling.press(press)
    }

    func forgetToolingError() {
        tooling.forgetLastError()
    }

    func chooseProgram(_ stored: String, for source: AgentSource) {
        tooling.chooseProgram(stored, for: source)
    }

    func toggleEventDebug() {
        debugController.toggle()
    }

    func checkForUpdates() {
        updater.checkNow()
    }

    func resetWidgetPosition() {
        openSettingsFileAgain()
        hudController.resetPosition()
        widgetWasShown()
    }

    func resetWidgetSize() {
        openSettingsFileAgain()
        hudController.resetSize()
        widgetWasShown()
    }

    /// The mark that says where the widget is also shows a hidden one, and the switch and the
    /// next launch have to know.
    private func widgetWasShown() {
        settings.setShowsWidget(isWidgetVisible)
        mainWindow.settings.refresh()
    }

    func quit() {
        NSApplication.shared.terminate(nil)
    }
}
