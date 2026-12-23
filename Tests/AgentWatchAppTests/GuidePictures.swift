import AgentWatchCore
import AgentWatchCoreBridge
import AgentWatchGit
import AgentWatchTestSupport
import AppKit
import SwiftUI
import XCTest

@testable import AgentWatchApp
@testable import AgentWatchLookup

/// The pictures of windows and settings pages, for the README and `docs/guide`: real views over
/// invented projects, drawn by the same command as the rest (`task readme-images`).
extension DocumentationRenderProbe {
    func testDrawProjectsAndRecent() async throws {
        let root = try outputDirectory()
        let window = ProjectBrowserWindow(
            waitingChats: WaitingChatsModel(focus: { _ in .nothingRaised }, resetBeacon: { _ in }), settings: {},
            refresh: {})
        let model = window.model
        defer { model.stop() }
        let chats = ReadmeShowcase.desktopChats()
        let folders = Dictionary(uniqueKeysWithValues: chats.map { ($0.session.id, $0.copy) })
        let copies = Dictionary(chats.map { ($0.copy.root, $0.copy) }, uniquingKeysWith: { first, _ in first })
        let link = try XCTUnwrap(URL(string: "claude://"))
        model.locateAll = { sessions, _, _ -> [String: ProjectSessionLocation] in
            Dictionary(
                uniqueKeysWithValues: sessions.map {
                    ($0.id, ProjectSessionLocation(link: link, directory: folders[$0.id]?.root))
                })
        }
        model.readCopy = { copies[$0] }
        model.update(
            chats.map(\.session), folders: AgentFolders(home: URL(fileURLWithPath: "/Users/someone")),
            claudeUsage: nil, readsTranscripts: false)
        let content = try XCTUnwrap(window.window)
        // Light, because the sidebar's material is not drawn offscreen and its dark text stays.
        content.appearance = NSAppearance(named: .aqua)
        // Nothing chosen shows the same chats as Recent, whose highlight is not drawn offscreen either.
        model.scope = nil
        content.setContentSize(NSSize(width: 840, height: 400))
        // The window is never shown; SwiftUI and the lookup only need the loop to turn.
        try await Task.sleep(for: .seconds(2))
        XCTAssertEqual(model.entries.count, chats.count)
        try write(try XCTUnwrap(content.contentView?.superview), "projects", in: root)
    }

    /// **Usage profiles** of Projects & Recent, without the window around it.
    func testDrawUsageProfiles() throws {
        let root = try outputDirectory()
        let folders = AgentFolders(
            home: URL(fileURLWithPath: "/Users/someone"), extra: [.codex: ["/Users/someone/.codex-work"]])
        let readings = zip(folders.folders(for: .codex), ReadmeShowcase.codexProfileLines)
        let usage = try Dictionary(
            uniqueKeysWithValues: readings.map { folder, line in
                (folder, try XCTUnwrap(CodexProfileUsage.latest(inTail: Data(line.utf8), sessionLabel: "chat")))
            })
        let view = NSHostingView(
            rootView: UsageProfilesView(
                folders: folders, defaultClaudeUsage: ReadmeShowcase.claudeProfileLimits, sessions: [],
                readsTranscripts: true, readCodex: { _, _, known in (usage, known) }
            ).background(Color(nsColor: .windowBackgroundColor)))
        place(view, size: NSSize(width: 640, height: 436))
        view.window?.appearance = NSAppearance(named: .darkAqua)
        RunLoop.main.run(until: Date().addingTimeInterval(1))
        try write(view, "usage-profiles", in: root)
    }

    func testDrawGitProtectionRules() throws {
        let root = try outputDirectory()
        let scratch = FileManager.default.temporaryDirectory.appendingPathComponent("AgentWatchGit.\(UUID())")
        addTeardownBlock { try? FileManager.default.removeItem(at: scratch) }
        let folders = AgentFolders(home: scratch)
        let installer = GitHookInstaller(bundle: Bundle.main.bundleURL)
        for (source, file) in [(AgentSource.claude, "settings.json"), (.codex, "hooks.json")] {
            let folder = folders.defaultFolder(for: source)
            try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
            let entry: [String: Any] = [
                "type": "command", "command": installer.hookCommand(for: source).command, "timeout": 10,
            ]
            try JSONSerialization.data(
                withJSONObject: ["hooks": ["PreToolUse": [["matcher": "Bash", "hooks": [entry]]]]]
            ).write(to: folder.appendingPathComponent(file))
        }
        let trust = CodexTrust(hasProgram: { true }, question: { _ in nil })
        let rules = scratch.appendingPathComponent(GitProtectionRules.fileName)
        try GitProtectionRules().save(to: rules)
        try write(
            page(GitProtectionPane(profiles: folders, codexTrust: trust, rulesURL: rules), height: 556),
            "git-protection", in: root)
    }

    func testDrawResources() throws {
        let root = try outputDirectory()
        let preferences = try isolatedPreferences()
        let settings = WidgetSettingsStore(preferences: preferences)
        let host = FakeAppHost()
        host.watchesResources = true
        host.resourceReport = ReadmeShowcase.resourcePageReport
        let model = SettingsModel(
            themes: ThemeStore(preferences: preferences, folder: FileManager.default.temporaryDirectory) { _ in },
            settings: settings, rowLayouts: RowLayoutStore(preferences: preferences),
            shortcuts: FakeShortcutRegistrar.controller(for: settings), host: host, version: nil)
        try write(page(ResourcesPane(model: model), height: 656), "resources", in: root)
        _ = host
    }

    /// The page after a scan. The scan is a real one, of a repository made for the picture, since
    /// only a real one says that a cache may go; the folders and sizes are then invented.
    func testDrawWorkingCopies() throws {
        let root = try outputDirectory()
        let report = try ReadmeShowcase.workingCopies(under: FileManager.default.temporaryDirectory)
        try write(
            page(WorktreeDiskView(activeFolders: { nil }, report: report), height: 480), "working-copies", in: root)
    }

    func testDrawTheConnectGuide() throws {
        let root = try outputDirectory()
        let tooling = ToolingModel(
            facts: {
                ToolingFacts(
                    hookState: { _ in .absent },
                    hooksPath: { source in
                        source == .claude
                            ? "/Users/someone/.claude/skills/agent-watch/hooks/hooks.json"
                            : "/Users/someone/.codex/hooks.json"
                    },
                    senderPath: "", senderIsTiedToThisBuild: false,
                    agentPaths: [
                        .claude: "/Users/someone/.local/bin/claude", .codex: "/Users/someone/.local/bin/codex",
                    ])
            },
            act: { _ in })
        tooling.startSetup()
        // The bar with the guide's buttons, at the bottom, is a material: offscreen it draws white.
        try write(page(ToolingPane(tooling: tooling), height: 560), "connect-choose", in: root, height: 480)
    }

    /// The beacon at its own size in the corner of a full-screen terminal.
    func testDrawTheBeaconOnAScreen() throws {
        let root = try outputDirectory()
        let screen = NSView(frame: NSRect(x: 0, y: 0, width: 640, height: 200))
        screen.wantsLayer = true
        screen.layer?.backgroundColor = NSColor(sRGB: "#15171C").cgColor
        screen.layer?.cornerRadius = 10
        let lines = NSTextField(wrappingLabelWithString: ReadmeShowcase.terminalText)
        lines.font = .monospacedSystemFont(ofSize: 12, weight: .regular)
        lines.textColor = NSColor(sRGB: "#C9CED6")
        lines.frame = NSRect(x: 20, y: 14, width: 520, height: 170)
        screen.addSubview(lines)
        let beacon = WaitingBeaconButton { _ in }
        beacon.showCount(2)
        beacon.setFrameOrigin(NSPoint(x: 640 - WaitingBeaconButton.side - 10, y: 200 - WaitingBeaconButton.side - 10))
        screen.addSubview(beacon)
        place(screen, size: screen.frame.size)
        try write(screen, "waiting-beacon", in: root)
    }

    /// A settings page as the window shows it, dark, without the window around it.
    private func page(_ pane: some View, height: CGFloat) throws -> NSView {
        let size = NSSize(width: 570, height: height)
        let view = NSHostingView(rootView: pane.formStyle(.grouped))
        place(view, size: size)
        view.window?.appearance = NSAppearance(named: .darkAqua)
        // SwiftUI fills a form in over a few turns of the run loop.
        RunLoop.main.run(until: Date().addingTimeInterval(1))
        return view
    }
}
