import AgentWatchCore
import AgentWatchCoreBridge
import AppKit
import SwiftUI

/// What the app's window shows: the chats and projects, or the settings.
enum MainWindowTab: CaseIterable {
    case projects, settings

    var title: String {
        switch self {
        case .projects: CatalogCore.words.windowTitle
        case .settings: "Settings"
        }
    }

    var symbol: String {
        switch self {
        case .projects: "clock"
        case .settings: "gearshape"
        }
    }
}

@MainActor
final class MainWindowTabs: ObservableObject {
    @Published fileprivate(set) var current = MainWindowTab.projects
    fileprivate var choose: (MainWindowTab) -> Void = { _ in }

    /// Whether this tab is open, for its button: a press goes through the controller, and one on
    /// the open tab changes nothing.
    func isCurrent(_ tab: MainWindowTab) -> Binding<Bool> {
        Binding(get: { self.current == tab }, set: { _ in self.choose(tab) })
    }
}

/// The app's one ordinary window: Projects & Recent and the settings as its two tabs
/// (ADR-0073). The buttons that switch them stand in the title bar, at the same place in both.
///
/// SwiftUI, because the settings are what its forms, lists and pickers are made for: a list
/// reordered by dragging, controls that keep their place when an option does not apply, and the
/// look of System Settings without a line of layout arithmetic. The stores stay the single
/// source of truth — every control writes straight to one and the window reads it back.
///
/// The tab that is not shown neither reads the disk nor runs Git, and is told when it is left.
@MainActor
final class MainWindowController: NSWindowController, NSWindowDelegate {
    let settings: SettingsModel
    let projects = ProjectBrowserModel()
    let tabs = MainWindowTabs()
    private let waitingChats: WaitingChatsModel
    /// The beacon turned the open settings to the waiting chats.
    private var waitingTookTheSettings = false
    /// Reads the chats and their working copies again.
    var refreshProjects: () -> Void = {}
    /// The person came to the settings: perhaps from editing their file, or from giving it its
    /// permission back.
    var cameToSettings: () -> Void = {}

    init(settings: SettingsModel, waitingChats: WaitingChatsModel) {
        self.settings = settings
        self.waitingChats = waitingChats
        let window = NSWindow(
            contentRect: NSRect(x: 0, y: 0, width: 840, height: 560),
            styleMask: [.titled, .closable, .resizable, .miniaturizable], backing: .buffered, defer: false)
        window.title = "Agent Watch"
        window.isReleasedWhenClosed = false
        // Opened again on another desktop or over a full screen, it comes there. Without this macOS
        // takes the person to the desktop the window was last on (measured on macOS 26.6.2).
        window.collectionBehavior = [.moveToActiveSpace]
        window.contentMinSize = NSSize(width: 700, height: 460)
        window.center()
        super.init(window: window)
        window.delegate = self
        tabs.choose = { [weak self] in self?.choose($0) }
        settings.shortcuts.onStatusChange = { [weak settings] in settings?.refresh() }
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { nil }

    // MARK: - Tabs

    /// A press on a tab's button.
    func choose(_ tab: MainWindowTab) {
        guard tab != tabs.current, turn(to: tab) else { return }
        switch tab {
        case .projects: refreshProjects()
        case .settings:
            cameToSettings()
            settingsAppear()
        }
    }

    /// Whether the tab is open now. A link or the beacon does not turn the page under a question or
    /// an editor that stands on it: what was typed there would be gone.
    private func turn(to tab: MainWindowTab) -> Bool {
        guard tab == tabs.current || window?.attachedSheet == nil else { return false }
        // The chats stay listed, for the way back; `followsProjects` stops the reading of them. And
        // the window stays over a full screen it was opened on: it goes among the others once it
        // is left (`windowDidResignKey`).
        if tab == .projects { settingsDisappear() }
        tabs.current = tab
        waitingTookTheSettings = false
        return true
    }

    /// The same for a page of the settings.
    func turn(to page: SettingsPage) {
        if window?.attachedSheet == nil { settings.go(page) }
    }

    /// The waiting chats came over the open settings, and the window closed after one was chosen:
    /// the next opening finds the settings as they were left.
    func returnToSettings() {
        if waitingTookTheSettings { tabs.current = .settings }
        waitingTookTheSettings = false
    }

    private func settingsAppear() {
        settings.themes.reload()
        settings.refresh()
        settings.isShown = true
    }

    private func settingsDisappear() {
        guard settings.isShown else { return }
        settings.isShown = false
        settings.stopRecordingShortcut()
        settings.codexTrust.windowClosed()
    }

    /// Whether the chats are to be kept up to date: their tab is chosen, and the window is on
    /// screen or in the Dock.
    var followsProjects: Bool {
        tabs.current == .projects && (window?.isVisible == true || projects.folders != nil)
    }

    // MARK: - Opening

    /// Opens the settings, or brings them forward. Not a toggle: the window is closed with its own
    /// close button.
    func presentSettings(at page: SettingsPage? = nil) {
        if let page { turn(to: page) }
        if turn(to: .settings) { settingsAppear() }
        buildPages()
        if window?.isMiniaturized == true { window?.deminiaturize(nil) }
        showWindow(nil)
        NSApplication.shared.activate(ignoringOtherApps: true)
    }

    /// The screen the waiting chats open on: the beacon's, or the one with the pointer.
    static func waitingScreen(_ preferred: NSScreen?) -> NSScreen? {
        preferred ?? NSScreen.screens.first { $0.frame.contains(NSEvent.mouseLocation) }
    }

    func presentProjects(filter: ProjectBrowserFilter, on preferredScreen: NSScreen?) {
        guard let window else { return }
        let showsWaiting = filter == .waiting
        let tookTheSettings = window.isVisible && (tabs.current == .settings || waitingTookTheSettings)
        if turn(to: .projects) { waitingTookTheSettings = showsWaiting && tookTheSettings }
        projects.showRecent(filter: filter)
        buildPages()
        let wasKey = window.isKeyWindow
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
        if wasKey { refreshProjects() }
    }

    /// The pages, unless the window already holds them.
    func buildPages() {
        if !hasPages {
            window?.contentView = NSHostingView(
                rootView: MainWindowView(
                    tabs: tabs, settings: settings, projects: projects, waitingChats: waitingChats,
                    refreshProjects: { [weak self] in self?.refreshProjects() }))
        }
    }

    var hasPages: Bool {
        window?.contentView is NSHostingView<MainWindowView>
    }

    // MARK: - The window's own life

    func windowDidBecomeKey(_ notification: Notification) {
        switch tabs.current {
        case .projects: refreshProjects()
        case .settings: cameToSettings()
        }
    }

    func windowDidResignKey(_ notification: Notification) {
        settings.stopRecordingShortcut()
        // Asked a moment later: the focus may have gone to a question or an editor of the window's own.
        DispatchQueue.main.async { [weak self] in
            MainActor.assumeIsolated {
                guard let window = self?.window, window.attachedSheet == nil, !window.isKeyWindow else { return }
                self?.joinOrdinaryWindows()
            }
        }
    }

    /// Off the full screen it was opened over, now that the person has left it.
    func joinOrdinaryWindows() {
        guard let window, window.level == .floating else { return }
        window.level = .normal
        window.collectionBehavior = [.moveToActiveSpace]
    }

    /// Lets go of the pages when the window closes, and builds them again when it opens.
    ///
    /// A closed window keeps its views, and the settings are a whole SwiftUI form with live
    /// examples in it: measured on macOS 15.3.1 on a copy with 19 sessions, the theme editor held
    /// about 29 MB of heap after the window closed, and its examples kept their timers running.
    /// Where the window was is the models', so the tab, the page and the back and forward history
    /// survive.
    func windowWillClose(_ notification: Notification) {
        settingsDisappear()
        projects.stop()
        DispatchQueue.main.async { [weak self] in
            MainActor.assumeIsolated {
                guard self?.window?.isVisible == false else { return }
                self?.window?.contentView = NSView()
                // And the pages they were in: malloc keeps freed pages for the next allocation,
                // and without this the memory the window used stays counted against the app.
                malloc_zone_pressure_relief(nil, 0)
            }
        }
    }

    #if DEBUG
        /// Draws every pane into `directory` as PNG, then a pane after each scripted change, so
        /// the window can be checked without a person or screen-recording rights: a process may
        /// always draw its own views.
        func snapshot(into directory: URL, then finish: @escaping () -> Void) {
            presentSettings()
            window?.setContentSize(NSSize(width: 760, height: 1500))
            window?.setFrameOrigin(NSPoint(x: 40, y: 40))
            var steps: [(String, () -> Void)] = SettingsPage.allCases.map { page in
                (page.rawValue, { self.settings.go(page) })
            }
            steps += [
                (
                    "rows-branch-on",
                    {
                        self.settings.go(.rows)
                        self.settings.setLayout(
                            self.settings.layout.changing(parts: self.settings.layout.parts + [.branch]))
                    }
                ),
                (
                    "rows-lamp-dragged-to-top",
                    {
                        let listed = RowPartList.listed(for: self.settings.layout)
                        let moved = Reorder.moving(RowPart.lamp, onto: listed[0], in: listed)
                        self.settings.setLayout(
                            self.settings.layout.changing(
                                parts: RowPartList.parts(from: moved, in: self.settings.layout)))
                    }
                ),
                (
                    "order-blocks",
                    {
                        self.settings.go(.order)
                        self.settings.update { self.settings.settings.setSessionOrder(.blocks) }
                    }
                ),
                ("back-to-rows", { self.settings.goBack() }),
                ("forward-to-order", { self.settings.goForward() }),
                (
                    "appearance-light",
                    {
                        self.settings.go(.appearance)
                        self.settings.update { self.settings.themes.select(ThemeMode.light) }
                    }
                ),
            ]
            func run(_ index: Int) {
                guard index < steps.count else {
                    finish()
                    return
                }
                steps[index].1()
                DispatchQueue.main.asyncAfter(deadline: .now() + 1) {
                    self.write(directory.appendingPathComponent("\(index)-\(steps[index].0).png"))
                    run(index + 1)
                }
            }
            try? FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
            run(0)
        }

        private func write(_ url: URL) {
            guard let number = window?.windowNumber, let png = captureWindow(number) else {
                return
            }
            try? png.write(to: url)
        }
    #endif
}

/// The window's content: one split view for both tabs, so that switching moves neither the title
/// bar's buttons nor the sidebar's edge, and a hidden sidebar stays hidden.
struct MainWindowView: View {
    @ObservedObject var tabs: MainWindowTabs
    @ObservedObject var settings: SettingsModel
    let projects: ProjectBrowserModel
    let waitingChats: WaitingChatsModel
    let refreshProjects: () -> Void

    var body: some View {
        NavigationSplitView {
            Group {
                switch tabs.current {
                case .projects: ProjectBrowserSidebar(model: projects)
                case .settings: SettingsSidebar(model: settings)
                }
            }
            .navigationSplitViewColumnWidth(min: 170, ideal: 205, max: 300)
        } detail: {
            switch tabs.current {
            case .projects:
                ProjectBrowserDetail(model: projects, waitingChats: waitingChats, refresh: refreshProjects)
            case .settings: SettingsDetail(model: settings)
            }
        }
        .navigationTitle("Agent Watch")
        .navigationSubtitle(tabs.current == .settings ? settings.page.title : tabs.current.title)
        .toolbar {
            // Toggles and not a segmented picker, which marks its choice in a grey hard to see here.
            ToolbarItemGroup {
                ForEach(MainWindowTab.allCases, id: \.self) { tab in
                    Toggle(isOn: tabs.isCurrent(tab)) {
                        Label(tab.title, systemImage: tab.symbol)
                    }
                    .help(tab.title)
                }
            }
            // The arrows stand at the far edge: beside the tabs they would join them in one capsule.
            // Not `ToolbarSpacer`, which adds nothing here (measured on macOS 27.2).
            ToolbarItem { Spacer() }
            if tabs.current == .settings {
                ToolbarItemGroup {
                    Button {
                        settings.goBack()
                    } label: {
                        Image(systemName: "chevron.left")
                    }
                    .disabled(!settings.canGoBack)
                    .help("Back")
                    Button {
                        settings.goForward()
                    } label: {
                        Image(systemName: "chevron.right")
                    }
                    .disabled(!settings.canGoForward)
                    .help("Forward")
                }
            }
        }
    }
}

#if DEBUG
    /// A window of this process as PNG, optionally with whatever is on screen below it, through
    /// `CGWindowListCreateImage` — looked up at run time, since it is deprecated and this is a
    /// debug aid, not a feature.
    func captureWindow(_ number: Int, withDesktop: Bool = false, in rect: CGRect = .null) -> Data? {
        typealias Capture = @convention(c) (CGRect, UInt32, UInt32, UInt32) -> Unmanaged<CGImage>?
        let options: CGWindowListOption =
            withDesktop ? [.optionOnScreenBelowWindow, .optionIncludingWindow] : .optionIncludingWindow
        guard
            let symbol = dlsym(UnsafeMutableRawPointer(bitPattern: -2), "CGWindowListCreateImage"),
            let image = unsafeBitCast(symbol, to: Capture.self)(
                rect, options.rawValue, CGWindowID(number),
                CGWindowImageOption([.boundsIgnoreFraming, .bestResolution]).rawValue
            )?.takeRetainedValue()
        else {
            return nil
        }
        return NSBitmapImageRep(cgImage: image).representation(using: .png, properties: [:])
    }
#endif
