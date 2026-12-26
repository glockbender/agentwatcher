import AgentWatchCore
import AgentWatchCoreBridge
import AgentWatchGit
import AgentWatchTestSupport
import AppKit
import SwiftUI
import XCTest

@testable import AgentWatchApp

/// Draws settings pages into PNG files, for a person to look at: the ones that show a theme,
/// the two whose switches say beside them why one is greyed, `General` and Git Protection.
///
/// Skipped unless `SETTINGS_RENDER_DIR` names a directory. Drawn in a window that is never
/// shown, so nothing appears on screen and nothing takes the focus from whoever is working.
///
///     SETTINGS_RENDER_DIR=/tmp/render swift test --filter SettingsRenderProbe
@MainActor
final class SettingsRenderProbe: XCTestCase {
    func testDrawTheThemePages() throws {
        let requested = ProcessInfo.processInfo.environment["SETTINGS_RENDER_DIR"]
        try XCTSkipIf(requested == nil, "a drawing probe, not a check: set SETTINGS_RENDER_DIR")
        let directory = try XCTUnwrap(requested)
        let folder = FileManager.default.temporaryDirectory
            .appendingPathComponent("AgentWatchThemes.\(UUID().uuidString)", isDirectory: true)
        addTeardownBlock { try? FileManager.default.removeItem(at: folder) }

        let preferences = try isolatedPreferences()
        let settings = WidgetSettingsStore(preferences: preferences)
        let host = FakeAppHost()
        let themes = ThemeStore(preferences: preferences, folder: folder) { try FileManager.default.removeItem(at: $0) }
        let model = SettingsModel(
            themes: themes, settings: settings, rowLayouts: RowLayoutStore(preferences: preferences),
            shortcuts: FakeShortcutRegistrar.controller(for: settings), host: host, version: nil)

        try draw(AnyView(AppearancePane(model: model)), height: 700, named: "settings-appearance", in: directory)
        try draw(AnyView(ThemeEditorPane(model: model)), height: 2600, named: "settings-theme", in: directory)
        // The first change: the built-in theme is copied, and everything follows the lamps.
        model.editTheme { look in
            look.setFollowsLamps(true)
            look.menuMotion = .lamp
            look.setMarkMotion(.gradient, fadeTo: NSColor(sRGB: "#FFFB00"), cycle: 2, for: .needsPerson)
        }
        try draw(AnyView(ThemeEditorPane(model: model)), height: 2600, named: "settings-theme-lamps", in: directory)
        try themes.create(named: "Mine")
        try themes.create(named: "Shared with me")
        try draw(AnyView(ThemesPane(model: model)), height: 400, named: "settings-themes", in: directory)
        try draw(AnyView(RowPane(model: model)), height: 900, named: "settings-rows", in: directory)
        try draw(AnyView(WidgetPane(model: model)), height: 400, named: "settings-widget", in: directory)
        try draw(AnyView(MenuBarPane(model: model)), height: 820, named: "settings-menu-bar", in: directory)
        try draw(AnyView(GeneralPane(model: model)), height: 900, named: "settings-general", in: directory)
        try draw(
            AnyView(GeneralPane(model: model).modifier(SettingsFileNote(text: SettingsWords.general.notSaved))),
            height: 900,
            named: "settings-general-not-saved", in: directory)
        let kept = WidgetSettingsCore.keptAsideText(
            "settings.json.unreadable-2026-12-07T02-27-29Z-00010203-0405-0607-0809-ABCDEF0D0EFF")
        try draw(
            AnyView(GeneralPane(model: model).modifier(SettingsFileNote(text: kept))), height: 900,
            named: "settings-general-kept-aside", in: directory)
        try draw(AnyView(ResourcesPane(model: model)), height: 660, named: "settings-resources-off", in: directory)
        host.watchesResources = true
        host.resourceReport = ResourceAttribution.report(
            table: ProcessTable(
                sampledAt: Date(),
                processes: [
                    SampledProcess(processID: 100, parentProcessID: 1, name: "claude", footprint: 3482 << 20),
                    SampledProcess(processID: 50, parentProcessID: 1, name: "Claude", footprint: 5178 << 20),
                ],
                applications: [DesktopApplication(processID: 50, name: "Claude.app")],
                agentWatch: ResourceUsage(footprint: 83 << 20, processCount: 1),
                machine: MachineMemory(
                    physical: 48 << 30, used: 38298 << 20, swapUsed: 5 << 30, swapTotal: 6 << 30, pressure: .normal)),
            sessions: [
                SessionSnapshot(
                    id: "claude:a", source: .claude, arrivalIndex: 0, phase: .idle, lastObservedAt: Date(),
                    agentProcessID: 100)
            ],
            previous: nil)
        model.refresh()
        try draw(AnyView(ResourcesPane(model: model)), height: 660, named: "settings-resources-on", in: directory)
        // The row's own figures, in the preview at the top of Rows, once watching is on.
        model.setLayout(
            RowLayout.standard.changing(parts: RowLayout.standard.parts + [.resources], resourceStyle: .both))
        try draw(AnyView(RowPane(model: model)), height: 900, named: "settings-rows-resources", in: directory)
        _ = host
    }

    /// The Tooling page with one of each interesting state on screen at once: an agent that is
    /// installed and delivering, one whose records have never fired.
    /// Drawn at the window's default width and at its narrowest.
    func testDrawTheToolingPage() throws {
        let requested = ProcessInfo.processInfo.environment["SETTINGS_RENDER_DIR"]
        try XCTSkipIf(requested == nil, "a drawing probe, not a check: set SETTINGS_RENDER_DIR")
        let directory = try XCTUnwrap(requested)

        let fixture = ToolingModel(
            facts: {
                ToolingFacts(
                    hookState: { $0 == .claude ? .installed : .unheard },
                    hooksPath: {
                        switch $0 {
                        case .claude: "/Users/someone/.claude/skills/agent-watch/hooks.json"
                        case .codex: "/Users/someone/.codex/hooks.json"
                        }
                    },
                    senderPath: "/Users/someone/Library/Application Support/AgentWatch/AgentWatchSend",
                    senderIsTiedToThisBuild: true,
                    programs: [
                        .claude: ToolingCore.programChoice(
                            for: .claude,
                            found: .init(
                                desktop: [
                                    .init(path: "/app/claude", key: "/app/claude", version: "2.1.354", modified: nil)
                                ],
                                others: [
                                    .init(path: "/opt/homebrew/bin/claude", key: "/opt/homebrew/bin/claude")
                                ]),
                            chosen: nil),
                        .codex: ToolingCore.programChoice(
                            for: .codex,
                            found: .init(
                                desktop: [.init(path: "/app/codex", key: "/app/codex", version: nil, modified: nil)],
                                others: []),
                            chosen: .init(path: "/opt/homebrew/bin/codex", key: "/opt/homebrew/bin/codex")),
                    ].compactMapValues { $0 },
                    folders: [
                        .codex: [
                            ToolingFolderReading(
                                folder: "/Users/someone/.codex", isDefault: true, exists: true, state: .unheard,
                                hooksPath: "/Users/someone/.codex/hooks.json")
                        ]
                    ],
                    codexTrust: ["/Users/someone/.codex": .ask],
                    lastError: "Could not change the integration: the file is locked"
                )
            },
            act: { _ in }
        )
        try draw(AnyView(ToolingPane(tooling: fixture)), height: 1700, named: "settings-tooling", in: directory)
        // The settings window's narrowest: 680 points less a 170-point sidebar.
        try draw(
            AnyView(ToolingPane(tooling: fixture)), height: 1900, width: 510, named: "settings-tooling-narrow",
            in: directory)

        fixture.startSetup()
        fixture.choose(.codex)
        fixture.continueToVerification()
        try draw(
            AnyView(ToolingPane(tooling: fixture)), height: 760, width: 510, named: "settings-tooling-guide",
            in: directory)
    }

    func testDrawGitProtection() throws {
        let requested = ProcessInfo.processInfo.environment["SETTINGS_RENDER_DIR"]
        try XCTSkipIf(requested == nil, "a drawing probe, not a check: set SETTINGS_RENDER_DIR")
        let directory = try XCTUnwrap(requested)
        let scratch = FileManager.default.temporaryDirectory.appendingPathComponent("AgentWatchGit.\(UUID())")
        addTeardownBlock { try? FileManager.default.removeItem(at: scratch) }
        let url = scratch.appendingPathComponent(GitRulesCore.fileName)
        let folders = AgentFolders(home: scratch)
        let rules = try GitRulesCore.changed(
            GitRulesCore.original, .save(.delete, .all, index: nil, patterns: "release/*", .name))
        try GitRulesFile.write(rules, to: url)
        let command = GitHookInstaller(bundle: Bundle.main.bundleURL).hookCommand(for: .codex)
        let entry: [String: Any] = ["type": "command", "command": command, "timeout": 10]
        let codex = folders.defaultFolder(for: .codex)
        try FileManager.default.createDirectory(at: codex, withIntermediateDirectories: true)
        try JSONSerialization.data(
            withJSONObject: ["hooks": ["PreToolUse": [["matcher": "Bash", "hooks": [entry]]]]]
        ).write(to: codex.appendingPathComponent("hooks.json"))
        let trust = CodexTrust(hasProgram: { true }, question: { _ in nil })
        try draw(
            AnyView(GitProtectionPane(profiles: folders, codexTrust: trust, rulesURL: url)), height: 720,
            width: 510, named: "settings-git-protection", in: directory)
    }

    /// 570 points: the settings window opens 760 wide, and its sidebar takes about 190 of them.
    private func draw(
        _ root: AnyView, height: CGFloat, width: CGFloat = 570, named name: String, in directory: String
    ) throws {
        let size = NSSize(width: width, height: height)
        let hosting = NSHostingView(rootView: root.formStyle(.grouped))
        hosting.frame = NSRect(origin: .zero, size: size)
        let window = NSWindow(contentRect: hosting.frame, styleMask: [.borderless], backing: .buffered, defer: false)
        window.contentView = hosting
        hosting.layoutSubtreeIfNeeded()
        // SwiftUI fills a form in over a few turns of the run loop.
        RunLoop.main.run(until: Date().addingTimeInterval(1))
        let rep = try XCTUnwrap(hosting.bitmapImageRepForCachingDisplay(in: hosting.bounds))
        hosting.cacheDisplay(in: hosting.bounds, to: rep)
        let url = URL(fileURLWithPath: directory).appendingPathComponent("\(name).png")
        try XCTUnwrap(rep.representation(using: .png, properties: [:])).write(to: url)
        print("drew \(url.path)")
    }
}
