import AgentWatchCore
import AgentWatchCoreBridge
import XCTest

@testable import AgentWatchApp

/// Installing an agent's records, and what the widget is entitled to say while none are
/// installed.
///
/// These two used to sit in `AppDelegate` with one calling the other, which is why the
/// complaint could be right in the app and absent from the screen. The coordinator states
/// both in one place: a change is made, and whoever is listening is told to look again.
@MainActor
final class ToolingCoordinatorTests: XCTestCase {
    func testInstallingTheRecordsForOneAgentIsAnnouncedAndReported() throws {
        let (coordinator, _) = try makeCoordinator()
        var logged: [String] = []
        var changes = 0
        coordinator.onLog = { logged.append($0) }
        coordinator.onChange = { changes += 1 }

        coordinator.press(.defaultHooks(.claude))

        XCTAssertEqual(coordinator.hookState(for: .claude), .unheard)
        XCTAssertEqual(changes, 1, "whoever draws the widget has to be told to look again")
        XCTAssertEqual(logged, ["Claude hooks installed — run /reload-plugins or start a new session"])
    }

    func testAnOldGuideInstallPressCannotRemoveAnExistingConnection() throws {
        let (coordinator, home) = try makeCoordinator()
        let installer = ToolingInstaller(home: home)
        for source in AgentSource.allCases {
            coordinator.press(.defaultHooks(source))
            let installed = try Data(contentsOf: installer.hooksPath(for: source))
            coordinator.press(.installHooks(source))
            XCTAssertEqual(try Data(contentsOf: installer.hooksPath(for: source)), installed)
            XCTAssertEqual(coordinator.hookState(for: source), .unheard)
        }
    }

    func testPressingTheSameIntegrationAgainTakesTheRecordsBackOut() throws {
        let (coordinator, _) = try makeCoordinator()
        coordinator.press(.defaultHooks(.claude))

        coordinator.press(.defaultHooks(.claude))

        XCTAssertEqual(coordinator.hookState(for: .claude), .absent)
    }

    /// The widget's own line while nothing can report to it, and the step after: records are
    /// in place but nothing has come through them yet, which is a different thing to say and
    /// a different thing to do about it.
    ///
    /// It goes quiet only once something has actually arrived — installing is a promise, and
    /// the widget stops asking when the promise is kept.
    func testTheComplaintFollowsWhatIsActuallyInstalled() throws {
        let (coordinator, _) = try makeCoordinator()
        let nothingInstalled = coordinator.complaint()
        XCTAssertNotNil(nothingInstalled, "nothing is installed, so the widget has to say so")

        coordinator.press(.defaultHooks(.claude))

        XCTAssertNotEqual(
            coordinator.complaint(), nothingInstalled,
            "the records are in place now, and that is not the same problem"
        )
        XCTAssertEqual(coordinator.complaint(), "Hooks are installed, but no event has arrived. See Tooling.")
    }

    /// A change that could not be made is still a change to what the widget should say: the
    /// fault it was meant to clear is still standing.
    func testAChangeThatFailedIsSaidOutLoudAndStillAsksForARedraw() throws {
        let (coordinator, home) = try makeCoordinator()
        // A directory where the hooks file has to go makes the write impossible.
        let hooksPath = ToolingInstaller(home: home).hooksPath(for: .claude)
        try FileManager.default.createDirectory(
            at: hooksPath, withIntermediateDirectories: true)
        var logged: [String] = []
        var changes = 0
        coordinator.onLog = { logged.append($0) }
        coordinator.onChange = { changes += 1 }

        coordinator.press(.defaultHooks(.claude))

        XCTAssertEqual(changes, 1)
        XCTAssertNotNil(coordinator.lastError)
        XCTAssertTrue(
            logged.contains { $0.hasPrefix("Tooling change failed") },
            "a change that silently did nothing is the one outcome nobody can diagnose: \(logged)"
        )
        XCTAssertEqual(coordinator.facts.lastError, coordinator.lastError, "the window is shown the failure")

        // The next visit to the window starts without it, whether or not the cause is gone.
        coordinator.forgetLastError()
        XCTAssertNil(coordinator.facts.lastError)
    }

    func testStartupAndInstallationHandTheSameLinkToTheNextBuild() throws {
        let (first, home) = try makeCoordinator()
        let support = home.appendingPathComponent("support")
        let link = support.appendingPathComponent("AgentWatchSend")
        XCTAssertFalse(FileManager.default.fileExists(atPath: link.path))
        XCTAssertEqual(first.refreshSenderLink(), link.path)
        for source in AgentSource.allCases {
            first.press(.defaultHooks(source))
        }

        let installer = ToolingInstaller(home: home)
        let hookFiles = AgentSource.allCases.map { installer.hooksPath(for: $0) }
        let originalHooks = try hookFiles.map { try Data(contentsOf: $0) }
        let executable = try makeExecutable(in: home.appendingPathComponent("next-build"))
        let second = ToolingCoordinator(
            installer: installer,
            heard: AgentHeardStore(directoryURL: home),
            sender: SenderLink(directoryURL: support),
            executableURL: executable
        )
        XCTAssertEqual(second.refreshSenderLink(), link.path)
        XCTAssertEqual(
            link.resolvingSymlinksInPath(),
            executable.deletingLastPathComponent().appendingPathComponent("AgentWatchSend").resolvingSymlinksInPath()
        )
        XCTAssertEqual(try hookFiles.map { try Data(contentsOf: $0) }, originalHooks)
        for source in AgentSource.allCases {
            let written = try Data(contentsOf: installer.hooksPath(for: source))
            guard case let .found(senders)? = AgentInstallCore.senders(in: written, of: source) else {
                XCTFail("\(source): the installed file does not read back")
                continue
            }
            XCTAssertEqual(Set(senders.values), [link.path])
        }
    }

    // MARK: - Folders a person listed

    /// Adding a folder only lists it: nothing is written into it until its own row is pressed,
    /// and then the hooks go there and the default folder is left alone.
    func testAListedFolderGetsItsHooksOnlyWhenItsOwnRowIsPressed() throws {
        let (coordinator, home, list) = try makeFolderCoordinator()
        let work = home.appendingPathComponent(".codex-work", isDirectory: true)
        try FileManager.default.createDirectory(at: work, withIntermediateDirectories: true)
        list.chosen = work

        coordinator.press(.addFolder(.codex))

        XCTAssertEqual(list.paths[.codex], [work.path])
        let installer = ToolingInstaller(home: home)
        XCTAssertFalse(FileManager.default.fileExists(atPath: installer.hooksPath(for: .codex, in: work).path))

        coordinator.press(.folderHooks(source: .codex, folder: work.path))

        let reading = try XCTUnwrap(coordinator.facts.folders[.codex]?.first { !$0.isDefault })
        XCTAssertEqual(reading.state, .unheard, "installed by this app, and nothing has arrived from that folder")
        XCTAssertEqual(coordinator.hookState(for: .codex), .absent, "the default folder is not touched")
    }

    /// A folder already listed, or the default one, is not listed twice.
    func testTheSameFolderIsNotListedTwice() throws {
        let (coordinator, home, list) = try makeFolderCoordinator()
        list.chosen = home.appendingPathComponent(".codex", isDirectory: true)

        coordinator.press(.addFolder(.codex))

        XCTAssertEqual(list.paths[.codex] ?? [], [])
    }

    /// Hooks left in a folder nobody lists would report from a folder no row describes, so
    /// forgetting the folder takes them out first.
    func testForgettingAFolderTakesItsHooksOutAndItOffTheList() throws {
        let (coordinator, home, list) = try makeFolderCoordinator()
        let work = home.appendingPathComponent(".claude-work", isDirectory: true)
        try FileManager.default.createDirectory(at: work, withIntermediateDirectories: true)
        list.paths[.claude] = [work.path]
        coordinator.press(.folderHooks(source: .claude, folder: work.path))
        let plugin = work.appendingPathComponent("skills/agent-watch")
        XCTAssertTrue(FileManager.default.fileExists(atPath: plugin.path))

        coordinator.press(.forgetFolder(source: .claude, folder: work.path))

        XCTAssertFalse(FileManager.default.fileExists(atPath: plugin.path))
        XCTAssertEqual(list.paths[.claude], [])
    }

    /// Git Protection lists the same folders. A hook left in a forgotten one could no longer be
    /// removed there, and refuses the agent every command once the app is gone. A folder it cannot
    /// be taken out of stays listed.
    func testForgettingAFolderTakesGitProtectionsHookOutOfIt() throws {
        for source in AgentSource.allCases {
            let (coordinator, home, list) = try makeFolderCoordinator()
            let work = home.appendingPathComponent(".agent-work", isDirectory: true)
            try FileManager.default.createDirectory(at: work, withIntermediateDirectories: true)
            list.paths[source] = [work.path]
            let command = list.gitHook.hookCommand(for: source)
            let profile = work.appendingPathComponent(source == .claude ? "settings.json" : "hooks.json")
            func write(_ entries: [[String: Any]]) throws {
                let groups: [[String: Any]] = [["matcher": "Bash", "hooks": entries]]
                try JSONSerialization.data(withJSONObject: ["hooks": ["PreToolUse": groups]]).write(to: profile)
            }
            let ours: [String: Any] = ["type": "command", "command": command, "timeout": 10]

            try write([ours, ["type": "command", "command": "theirs"]])
            let customized = try Data(contentsOf: profile)
            coordinator.press(.forgetFolder(source: source, folder: work.path))
            XCTAssertEqual(list.paths[source], [work.path], "still listed")
            XCTAssertTrue(try XCTUnwrap(coordinator.lastError).contains("customized"))
            XCTAssertEqual(try Data(contentsOf: profile), customized)

            try write([ours])
            // Codex keeps both kinds in one file, so both removals change it one after the other.
            coordinator.press(.folderHooks(source: source, folder: work.path))
            XCTAssertNil(coordinator.lastError)
            coordinator.press(.forgetFolder(source: source, folder: work.path))
            XCTAssertEqual(list.paths[source], [], "off the list")
            XCTAssertNil(coordinator.lastError)
            let left = String(decoding: try Data(contentsOf: profile), as: UTF8.self)
            XCTAssertFalse(left.contains("git-guard.sh"), left)
            XCTAssertFalse(left.contains("AgentWatchSend"), left)
        }
    }

    /// People keep one settings file for several folders by linking to it. Forgetting one of them
    /// must not turn anything off in the others.
    func testForgettingAFolderLeavesWhatItSharesWithAnotherOne() throws {
        for source in AgentSource.allCases {
            let (coordinator, home, list) = try makeFolderCoordinator()
            let main = home.appendingPathComponent(source == .claude ? ".claude" : ".codex", isDirectory: true)
            let work = home.appendingPathComponent(".agent-work", isDirectory: true)
            for folder in [main, work] {
                try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
            }
            let file = source == .claude ? "settings.json" : "hooks.json"
            let entry: [String: Any] = [
                "type": "command", "command": list.gitHook.hookCommand(for: source), "timeout": 10,
            ]
            let groups: [[String: Any]] = [["matcher": "Bash", "hooks": [entry]]]
            try JSONSerialization.data(withJSONObject: ["hooks": ["PreToolUse": groups]])
                .write(to: main.appendingPathComponent(file))
            coordinator.press(.defaultHooks(source))
            for name in source == .claude ? [file, "skills"] : [file] {
                try FileManager.default.createSymbolicLink(
                    at: work.appendingPathComponent(name), withDestinationURL: main.appendingPathComponent(name))
            }
            list.paths[source] = [work.path]

            coordinator.press(.forgetFolder(source: source, folder: work.path))

            XCTAssertEqual(list.paths[source], [], "off the list")
            XCTAssertNil(coordinator.lastError)
            XCTAssertEqual(try list.gitHook.apply(.status, source: source, profile: main), .registered)
            let installed = ToolingInstaller(home: home).hookState(for: source, delivery: .arrived)
            XCTAssertEqual(installed, .installed)
        }
    }

    /// A folder that became a link to the default one while its row was on the page: the list loses
    /// it, and the default folder keeps its hooks and what is known of them.
    func testForgettingALinkToTheDefaultFolderLeavesItsHooks() throws {
        for source in AgentSource.allCases {
            let (coordinator, home, list) = try makeFolderCoordinator()
            let main = home.appendingPathComponent(source == .claude ? ".claude" : ".codex", isDirectory: true)
            let work = home.appendingPathComponent(".agent-work", isDirectory: true)
            try FileManager.default.createDirectory(at: main, withIntermediateDirectories: true)
            let entry: [String: Any] = [
                "type": "command", "command": list.gitHook.hookCommand(for: source), "timeout": 10,
            ]
            let groups: [[String: Any]] = [["matcher": "Bash", "hooks": [entry]]]
            try JSONSerialization.data(withJSONObject: ["hooks": ["PreToolUse": groups]])
                .write(to: main.appendingPathComponent(source == .claude ? "settings.json" : "hooks.json"))
            coordinator.press(.defaultHooks(source))
            try FileManager.default.createSymbolicLink(at: work, withDestinationURL: main)
            list.paths[source] = [work.path]

            coordinator.press(.forgetFolder(source: source, folder: work.path))

            XCTAssertEqual(list.paths[source], [])
            XCTAssertNil(coordinator.lastError)
            XCTAssertEqual(try list.gitHook.apply(.status, source: source, profile: main), .registered)
            XCTAssertEqual(coordinator.hookState(for: source), .unheard, "installed here, nothing heard yet")

            coordinator.press(.forgetFolder(source: source, folder: main.path))
            XCTAssertEqual(
                ToolingInstaller(home: home).hookState(for: source, delivery: .arrived), .installed)
        }
    }

    /// The core answers by place, and the default folder stands before the listed ones there.
    func testForgettingOneOfSeveralFoldersKeepsTheOthersInOrder() throws {
        let (coordinator, home, list) = try makeFolderCoordinator()
        let folders = ["one", "two", "three"].map { home.appendingPathComponent($0, isDirectory: true) }
        for folder in folders {
            try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        }
        list.paths[.claude] = folders.map(\.path)
        coordinator.press(.folderHooks(source: .claude, folder: folders[1].path))
        try FileManager.default.createSymbolicLink(
            at: folders[2].appendingPathComponent("skills"),
            withDestinationURL: folders[1].appendingPathComponent("skills"))

        coordinator.press(.forgetFolder(source: .claude, folder: folders[2].path))
        XCTAssertEqual(list.paths[.claude], [folders[0].path, folders[1].path])
        XCTAssertTrue(
            list.log.contains { $0.contains("also used by \(folders[1].path)") }, list.log.joined(separator: "\n"))

        list.paths[.claude] = folders.map(\.path)
        coordinator.press(.forgetFolder(source: .claude, folder: folders[1].path))
        XCTAssertEqual(list.paths[.claude], [folders[0].path, folders[2].path])
    }

    /// A volume of macOS takes both spellings of "й" for one folder.
    func testAFolderSpelledTheOtherWayIsTheSameFolder() throws {
        let (coordinator, home, list) = try makeFolderCoordinator()
        let composed = home.path + "/мой".precomposedStringWithCanonicalMapping
        let decomposed = home.path + "/мой".decomposedStringWithCanonicalMapping
        XCTAssertNotEqual(Array(composed.utf8), Array(decomposed.utf8))
        try FileManager.default.createDirectory(atPath: composed, withIntermediateDirectories: true)
        list.paths[.claude] = [composed]
        list.chosen = URL(fileURLWithPath: decomposed, isDirectory: true)

        coordinator.press(.addFolder(.claude))
        XCTAssertEqual(list.paths[.claude], [composed])

        let twice = AgentFolders(home: home, extra: [.claude: [composed, decomposed]])
        XCTAssertEqual(twice.extraFolders(for: .claude).count, 1)

        func place(_ folder: String, sharing hooks: String) -> AgentInstallCore.Place {
            AgentInstallCore.Place(folder: folder, hooks: hooks, profile: folder + "/settings.json")
        }
        guard
            case .forget(let hooks, _, _) = AgentInstallCore.forgetting(
                place("/b", sharing: decomposed),
                known: [
                    place("/default", sharing: "/default/x"), place("/a", sharing: composed),
                    place("/b", sharing: decomposed),
                ],
                listed: ["/a", "/b"])
        else { return XCTFail("nothing to forget") }
        XCTAssertEqual(hooks, AgentInstallCore.Leaving(takeOut: false, sharedWith: 1))
    }

    /// The log must not say a folder is on the list, or off it, when the list was not saved.
    func testAListThatWasNotSavedIsSaidToBeNotSaved() throws {
        let (coordinator, home, list) = try makeFolderCoordinator()
        let work = home.appendingPathComponent("work", isDirectory: true)
        try FileManager.default.createDirectory(at: work, withIntermediateDirectories: true)
        list.canBeSaved = false
        list.chosen = work

        coordinator.press(.addFolder(.claude))
        XCTAssertNotNil(coordinator.lastError)
        XCTAssertFalse(list.log.contains { $0.hasPrefix("Listed") }, list.log.joined(separator: "\n"))

        list.paths[.claude] = [work.path]
        coordinator.press(.forgetFolder(source: .claude, folder: work.path))
        XCTAssertNotNil(coordinator.lastError)
        XCTAssertFalse(list.log.contains { $0.contains("no longer a") }, list.log.joined(separator: "\n"))
    }

    /// A file that does not parse keeps the folder listed only when it may hold Git protection's
    /// hook, which would work again once the file is mended.
    func testAProfileThatDoesNotParseKeepsTheFolderOnlyWithTheGitHookInIt() throws {
        for source in AgentSource.allCases {
            let (coordinator, home, list) = try makeFolderCoordinator()
            let work = home.appendingPathComponent(".agent-work", isDirectory: true)
            try FileManager.default.createDirectory(at: work, withIntermediateDirectories: true)
            let profile = work.appendingPathComponent(source == .claude ? "settings.json" : "hooks.json")

            for (text, stays) in [(#"{"a": "/x/git-guard.sh""#, true), (#"{"a": 1"#, false)] {
                list.paths[source] = [work.path]
                try Data(text.utf8).write(to: profile)
                coordinator.press(.forgetFolder(source: source, folder: work.path))
                XCTAssertEqual(list.paths[source], stays ? [work.path] : [], text)
                XCTAssertEqual(coordinator.lastError != nil, stays, text)
                XCTAssertEqual(try Data(contentsOf: profile), Data(text.utf8))
            }
        }
    }

    /// A manifest alone that is damaged or names another plugin is not ours to delete, and no
    /// reason to keep the folder either.
    func testAPluginManifestThatIsNotOursStaysAndDoesNotKeepTheFolder() throws {
        let (coordinator, home, list) = try makeFolderCoordinator()
        let work = home.appendingPathComponent(".claude-work", isDirectory: true)
        let manifest = work.appendingPathComponent("skills/agent-watch/.claude-plugin/plugin.json")
        try FileManager.default.createDirectory(
            at: manifest.deletingLastPathComponent(), withIntermediateDirectories: true)
        for text in ["", #"{"name": "theirs"}"#] {
            try Data(text.utf8).write(to: manifest)
            list.paths[.claude] = [work.path]
            coordinator.press(.forgetFolder(source: .claude, folder: work.path))
            XCTAssertEqual(list.paths[.claude], [], text)
            XCTAssertNil(coordinator.lastError)
            XCTAssertEqual(try Data(contentsOf: manifest), Data(text.utf8))
        }
    }

    /// Whether Git protection's hook is there cannot be told while the disk its file is on is away.
    func testAProfileLinkThatLeadsNowhereKeepsTheFolder() throws {
        for source in AgentSource.allCases {
            let (coordinator, home, list) = try makeFolderCoordinator()
            let work = home.appendingPathComponent(".agent-work", isDirectory: true)
            try FileManager.default.createDirectory(at: work, withIntermediateDirectories: true)
            let link = work.appendingPathComponent(source == .claude ? "settings.json" : "hooks.json")
            try FileManager.default.createSymbolicLink(
                at: link, withDestinationURL: home.appendingPathComponent("not-mounted/profile.json"))
            list.paths[source] = [work.path]

            coordinator.press(.forgetFolder(source: source, folder: work.path))
            XCTAssertEqual(list.paths[source], [work.path])
            XCTAssertNotNil(coordinator.lastError)
        }
    }

    /// The same for the app's own hooks: a `skills` folder on a disk that is away may hold them.
    func testASkillsLinkThatLeadsNowhereKeepsTheFolder() throws {
        let (coordinator, home, list) = try makeFolderCoordinator()
        let work = home.appendingPathComponent("work", isDirectory: true)
        let disk = home.appendingPathComponent("disk", isDirectory: true)
        try FileManager.default.createDirectory(at: work, withIntermediateDirectories: true)
        try FileManager.default.createSymbolicLink(
            at: work.appendingPathComponent("skills"), withDestinationURL: disk)
        list.paths[.claude] = [work.path]

        coordinator.press(.forgetFolder(source: .claude, folder: work.path))
        XCTAssertEqual(list.paths[.claude], [work.path])
        XCTAssertNotNil(coordinator.lastError)

        try FileManager.default.createDirectory(at: disk, withIntermediateDirectories: true)
        coordinator.press(.forgetFolder(source: .claude, folder: work.path))
        XCTAssertEqual(list.paths[.claude], [])
        XCTAssertNil(coordinator.lastError)
    }

    /// Git protection goes last: when the other hooks cannot be removed, it is still on.
    func testARemovalThatFailsLeavesGitProtectionOn() throws {
        try XCTSkipIf(geteuid() == 0, "root removes the file whatever the folder's permissions say")
        let (coordinator, home, list) = try makeFolderCoordinator()
        let work = home.appendingPathComponent(".claude-work", isDirectory: true)
        try FileManager.default.createDirectory(at: work, withIntermediateDirectories: true)
        list.paths[.claude] = [work.path]
        let entry: [String: Any] = [
            "type": "command", "command": list.gitHook.hookCommand(for: .claude), "timeout": 10,
        ]
        let groups: [[String: Any]] = [["matcher": "Bash", "hooks": [entry]]]
        try JSONSerialization.data(withJSONObject: ["hooks": ["PreToolUse": groups]])
            .write(to: work.appendingPathComponent("settings.json"))
        coordinator.press(.folderHooks(source: .claude, folder: work.path))
        let hooks = work.appendingPathComponent("skills/agent-watch/hooks").path
        try FileManager.default.setAttributes([.posixPermissions: 0o500], ofItemAtPath: hooks)

        coordinator.press(.forgetFolder(source: .claude, folder: work.path))
        try FileManager.default.setAttributes([.posixPermissions: 0o700], ofItemAtPath: hooks)

        XCTAssertEqual(list.paths[.claude], [work.path])
        XCTAssertNotNil(coordinator.lastError)
        XCTAssertEqual(try list.gitHook.apply(.status, source: .claude, profile: work), .registered)
    }

    /// What an interrupted removal left of the plugin goes with the folder. A person's own skill
    /// by that name stays, and so does a plugin they made their own beside our manifest.
    func testForgettingAFolderFinishesAnInterruptedRemoval() throws {
        let (coordinator, home, list) = try makeFolderCoordinator()
        let work = home.appendingPathComponent(".claude-work", isDirectory: true)
        let plugin = work.appendingPathComponent("skills/agent-watch", isDirectory: true)
        try FileManager.default.createDirectory(at: work, withIntermediateDirectories: true)
        list.paths[.claude] = [work.path]
        coordinator.press(.folderHooks(source: .claude, folder: work.path))
        try FileManager.default.removeItem(at: plugin.appendingPathComponent("hooks"))
        coordinator.press(.forgetFolder(source: .claude, folder: work.path))
        XCTAssertFalse(FileManager.default.fileExists(atPath: plugin.path))

        list.paths[.claude] = [work.path]
        try FileManager.default.createDirectory(at: plugin, withIntermediateDirectories: true)
        let skill = plugin.appendingPathComponent("SKILL.md")
        try Data("their own skill".utf8).write(to: skill)
        coordinator.press(.forgetFolder(source: .claude, folder: work.path))
        XCTAssertTrue(FileManager.default.fileExists(atPath: skill.path))
        XCTAssertEqual(list.paths[.claude], [])

        try FileManager.default.removeItem(at: plugin)
        list.paths[.claude] = [work.path]
        coordinator.press(.folderHooks(source: .claude, folder: work.path))
        XCTAssertNil(coordinator.lastError)
        try Data("their own skill".utf8).write(to: skill)
        try FileManager.default.removeItem(at: plugin.appendingPathComponent("hooks"))
        coordinator.press(.forgetFolder(source: .claude, folder: work.path))
        XCTAssertTrue(FileManager.default.fileExists(atPath: skill.path))
        XCTAssertEqual(list.paths[.claude], [])
    }

    /// A mistyped or removed path: installing would create a folder no agent reads.
    func testNothingIsInstalledIntoAListedFolderThatIsNotThere() throws {
        let (coordinator, home, list) = try makeFolderCoordinator()
        let gone = home.appendingPathComponent(".codex-gone", isDirectory: true)
        list.paths[.codex] = [gone.path]

        coordinator.press(.folderHooks(source: .codex, folder: gone.path))

        XCTAssertFalse(FileManager.default.fileExists(atPath: gone.path))
        XCTAssertNotNil(coordinator.lastError)
    }

    /// A person who only ever starts Codex from a listed folder has a working setup with
    /// nothing in the default one, and the widget must not say otherwise.
    func testHooksInAListedFolderAreEnoughToSilenceTheWidget() throws {
        let (coordinator, home, list) = try makeFolderCoordinator()
        let work = home.appendingPathComponent(".codex-work", isDirectory: true)
        try FileManager.default.createDirectory(at: work, withIntermediateDirectories: true)
        list.paths[.codex] = [work.path]
        coordinator.press(.folderHooks(source: .codex, folder: work.path))
        XCTAssertNotNil(coordinator.complaint(), "installed, and nothing has arrived yet")

        list.heard.record(.codex, folder: .listed(label: AgentFolders.label(of: work)), at: Date())

        XCTAssertNil(coordinator.complaint())
    }

    /// The person's list and the window that adds to it, standing in for the settings file and
    /// the open panel.
    private final class FolderList {
        var paths: [AgentSource: [String]] = [:]
        var canBeSaved = true
        var log: [String] = []
        var chosen: URL?
        var heard: AgentHeardStore!
        var gitHook: GitHookInstaller!
    }

    /// The choice goes to the settings and comes back with the next reading; one that could not be
    /// saved is said on the page.
    func testAChosenProgramIsStoredAndStarted() throws {
        let settings = WidgetSettingsStore(preferences: try isolatedPreferences())
        var canBeSaved = true
        let home = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        let found = ToolingCore.FoundPrograms(
            desktop: [.init(path: "/app/codex", key: "/app/codex", version: "0.180.0", modified: nil)],
            others: [.init(path: "/opt/homebrew/bin/codex", key: "/opt/homebrew/bin/codex")])
        let coordinator = ToolingCoordinator(
            installer: ToolingInstaller(home: home), heard: AgentHeardStore(directoryURL: home),
            sender: SenderLink(directoryURL: home), executableURL: home.appendingPathComponent("AgentWatch"),
            programs: { source in
                ToolingCore.programChoice(
                    for: source, found: found,
                    chosen: settings.agentProgram(for: source).map { .init(path: $0, key: $0) })
            },
            setProgram: { canBeSaved && settings.setAgentProgram($1, for: $0) })
        var changes = 0
        coordinator.onChange = { changes += 1 }
        XCTAssertEqual(coordinator.facts.programs[.codex]?.used, "/app/codex")
        XCTAssertEqual(coordinator.facts.programs[.codex]?.selected, "desktop")

        coordinator.chooseProgram("/opt/homebrew/bin/codex", for: .codex)
        XCTAssertEqual(settings.agentProgram(for: .codex), "/opt/homebrew/bin/codex")
        XCTAssertNil(settings.agentProgram(for: .claude))
        XCTAssertEqual(coordinator.facts.programs[.codex]?.used, "/opt/homebrew/bin/codex")
        XCTAssertEqual(coordinator.facts.programs[.claude]?.used, "/app/codex", "each agent has its own")
        XCTAssertEqual(changes, 1)

        canBeSaved = false
        coordinator.chooseProgram("desktop", for: .codex)
        XCTAssertEqual(coordinator.facts.programs[.codex]?.used, "/opt/homebrew/bin/codex")
        XCTAssertEqual(
            coordinator.facts.lastError,
            "Could not change the integration: Agent Watch could not save which program to start.")
    }

    private func makeFolderCoordinator() throws -> (ToolingCoordinator, URL, FolderList) {
        let home = URL(fileURLWithPath: NSTemporaryDirectory())
            .appendingPathComponent(UUID().uuidString, isDirectory: true)
        try FileManager.default.createDirectory(at: home, withIntermediateDirectories: true)
        addTeardownBlock { try? FileManager.default.removeItem(at: home) }
        let support = home.appendingPathComponent("support")
        try FileManager.default.createDirectory(at: support, withIntermediateDirectories: true)
        let executable = try makeExecutable(in: home.appendingPathComponent("first-build"))
        let list = FolderList()
        list.heard = AgentHeardStore(directoryURL: home)
        list.gitHook = GitHookInstaller(bundle: home.appendingPathComponent("AgentWatch.app"))
        let coordinator = ToolingCoordinator(
            installer: ToolingInstaller(home: home),
            heard: list.heard,
            sender: SenderLink(directoryURL: support),
            executableURL: executable,
            extraFolders: { list.paths },
            setExtraFolders: {
                if list.canBeSaved { list.paths[$0] = $1 }
                return list.canBeSaved
            },
            chooseFolder: { _ in list.chosen },
            gitHook: list.gitHook
        )
        coordinator.onLog = { list.log.append($0) }
        return (coordinator, home, list)
    }

    private func makeCoordinator() throws -> (ToolingCoordinator, URL) {
        let home = URL(fileURLWithPath: NSTemporaryDirectory())
            .appendingPathComponent(UUID().uuidString, isDirectory: true)
        try FileManager.default.createDirectory(at: home, withIntermediateDirectories: true)
        addTeardownBlock { try? FileManager.default.removeItem(at: home) }
        let support = home.appendingPathComponent("support")
        try FileManager.default.createDirectory(at: support, withIntermediateDirectories: true)
        let executable = try makeExecutable(in: home.appendingPathComponent("first-build"))
        return (
            ToolingCoordinator(
                installer: ToolingInstaller(home: home),
                heard: AgentHeardStore(directoryURL: home),
                sender: SenderLink(directoryURL: support),
                executableURL: executable
            ),
            home
        )
    }

    private func makeExecutable(in directory: URL) throws -> URL {
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        let sender = directory.appendingPathComponent("AgentWatchSend")
        try Data("#!/bin/sh\nexit 0\n".utf8).write(to: sender)
        try FileManager.default.setAttributes([.posixPermissions: 0o755], ofItemAtPath: sender.path)
        return directory.appendingPathComponent("AgentWatch")
    }
}
