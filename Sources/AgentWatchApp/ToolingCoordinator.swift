import AgentWatchCore
import AgentWatchLookup
import AppKit

/// Installs agent hooks, manages their sender link and helps set up the JetBrains plugin.
///
/// Gathered out of `AppDelegate`, which now only puts the menu in front of it. The reason is
/// the one `SessionSupervisor` gives: that class cannot be built in a test, and a change that
/// writes into other programs' files deserves one.
///
/// What it never does is draw anything. A change tells `onChange`, and whoever is drawing
/// reads `complaint()` again — the widget's line and the installation it describes cannot
/// then disagree.
@MainActor
final class ToolingCoordinator {
    private(set) var lastError: String?
    private let installer: ToolingInstaller
    private let heard: AgentHeardStore
    private let sender: SenderLink
    private let executableURL: URL
    private let gitHook: GitHookInstaller
    /// Having Codex trust the hooks written here (ADR-0067). Shared with the Git Protection page.
    let codexTrust: CodexTrust
    /// The folders a person listed beside each agent's default one, and how to change the list.
    private let extraFolders: () -> [AgentSource: [String]]
    private let setExtraFolders: (AgentSource, [String]) -> Void
    /// Asks the person for a folder. Injected because it is a window, and because a test has
    /// to be able to answer it.
    private let chooseFolder: (AgentSource) -> URL?
    /// What this sitting has asked of each IDE, by its settings directory name. Never read
    /// from disk and never remembered past a launch: it is the difference between "the file
    /// says the plugin was here" and "it answered me a moment ago".
    private var ideChecks: [String: IDEPluginCheck] = [:]
    /// Eight seconds, in quarter-second looks. The reply has been seen arriving in under one;
    /// the rest of the budget is for an IDE that is busy indexing when it is asked.
    private static let idePluginReplyAttempts = 32

    /// Said out loud, for the debug window.
    var onLog: (String) -> Void = { _ in }
    /// Something about the installation changed, and whatever shows it must look again.
    var onChange: () -> Void = {}

    init(
        installer: ToolingInstaller = ToolingInstaller(),
        heard: AgentHeardStore,
        sender: SenderLink = SenderLink(),
        executableURL: URL? = nil,
        extraFolders: @escaping () -> [AgentSource: [String]] = { [:] },
        setExtraFolders: @escaping (AgentSource, [String]) -> Void = { _, _ in },
        chooseFolder: @escaping (AgentSource) -> URL? = { _ in nil },
        gitHook: GitHookInstaller = GitHookInstaller(bundle: Bundle.main.bundleURL),
        codexProgram: @escaping () -> String? = { CodexTrust.program() }
    ) {
        self.installer = installer
        self.heard = heard
        self.sender = sender
        self.extraFolders = extraFolders
        self.setExtraFolders = setExtraFolders
        self.chooseFolder = chooseFolder
        self.gitHook = gitHook
        let executableURL =
            (executableURL ?? Bundle.main.executableURL ?? URL(fileURLWithPath: CommandLine.arguments[0]))
            .resolvingSymlinksInPath()
        self.executableURL = executableURL
        codexTrust = CodexTrust(hasProgram: { codexProgram() != nil }) { folder in
            guard let program = codexProgram() else { return nil }
            let folders = installer.agentFolders(extra: extraFolders())
            return CodexTrustQuestion(
                program: program,
                home: folders.home,
                folder: folder,
                isDefaultFolder: folders.isDefault(folder, for: .codex),
                senderPath: sender.current(forExecutableAt: executableURL).path,
                gitCommand: gitHook.hookCommand(for: .codex).command,
                gitScript: gitHook.script)
        }
        codexTrust.onLog = { [weak self] in self?.onLog($0) }
        codexTrust.onChange = { [weak self] in self?.onChange() }
    }

    /// Every folder each agent keeps its hooks in: the installer's defaults and the person's list.
    var agentFolders: AgentFolders {
        installer.agentFolders(extra: extraFolders())
    }

    /// Everything the Tooling page shows, read in one go. See `ToolingFacts`.
    var facts: ToolingFacts {
        let sender = senderLink()
        let staged = IDEPluginFiles.staged()
        let hookStates = Dictionary(uniqueKeysWithValues: AgentSource.allCases.map { ($0, hookState(for: $0)) })
        let folders = agentFolders
        let folderReadings = Dictionary(
            uniqueKeysWithValues: AgentSource.allCases.map { source in
                (
                    source,
                    folders.folders(for: source).map { folder in
                        ToolingFolderReading(
                            folder: folder.path,
                            isDefault: folders.isDefault(folder, for: source),
                            exists: FileManager.default.fileExists(atPath: folder.path),
                            state: hookState(for: source, in: folder, folders: folders),
                            hooksPath: installer.hooksPath(for: source, in: folder).path
                        )
                    }
                )
            })
        return ToolingFacts(
            hookState: { hookStates[$0] ?? .unreadable },
            hooksPath: { [installer] in installer.hooksPath(for: $0).path },
            senderPath: sender.path,
            senderIsTiedToThisBuild: { if case .tiedToThisBuild = sender { true } else { false } }(),
            idePlugins: idePluginReadings(),
            stagedPlugin: staged?.plugin,
            idePluginDirectoryPath: IDEPluginFiles.pluginDirectory()?.path ?? "",
            agentPaths: AgentSource.allCases.reduce(into: [:]) { paths, source in
                paths[source] = AgentInstallationLookup.executable(for: source)
            },
            folders: folderReadings,
            codexTrust: Dictionary(
                uniqueKeysWithValues: folders.folders(for: .codex).map {
                    ($0.path, codexTrust.offer(for: $0, .reporting))
                }),
            receivedSources: receivedSources,
            lastError: lastError ?? codexTrust.problem?.text
        )
    }

    /// A failure belongs to the attempt that produced it. A new visit to the page starts
    /// without it; the rows already say what is wrong now, and another press says it again.
    func forgetLastError() {
        lastError = nil
        codexTrust.pageOpened()
    }

    /// The agents something has arrived from, from any of their folders: what moves the guide
    /// on is that the agent reports at all.
    var receivedSources: Set<AgentSource> {
        Set(AgentSource.allCases.filter(heard.hasHeard(from:)))
    }

    /// What the widget says instead of "No active sessions" when nothing can report to it,
    /// or `nil` when something can. Every folder counts: a person who only ever starts Codex
    /// from a listed folder has a working setup with nothing in the default one.
    func complaint() -> String? {
        let folders = agentFolders
        return ToolingRules.complaint(
            states: AgentSource.allCases.flatMap { source in
                folders.folders(for: source).map { hookState(for: source, in: $0, folders: folders) }
            })
    }

    /// How far Agent Watch got into one agent's default folder, including the half no
    /// configuration can state: whether anything has ever arrived from it.
    func hookState(for source: AgentSource) -> ToolingInstallationState {
        installer.hookState(for: source, delivery: heard.delivery(for: source))
    }

    /// The same for any of the agent's folders, with what has arrived from that folder alone.
    private func hookState(for source: AgentSource, in folder: URL, folders: AgentFolders) -> ToolingInstallationState {
        installer.hookState(
            for: source, in: folder,
            delivery: heard.delivery(for: source, folder: heardFolder(folder, for: source, in: folders)))
    }

    /// How the heard store keeps one of an agent's folders.
    private func heardFolder(_ folder: URL, for source: AgentSource, in folders: AgentFolders) -> HeardFolder {
        folders.isDefault(folder, for: source) ? .default : .listed(label: AgentFolders.label(of: folder))
    }

    func press(_ press: ToolingPress) {
        switch press {
        case .defaultHooks(let source): toggleHooks(for: source)
        case .installHooks(let source): toggleHooks(for: source, allowRemoval: false)
        case .idePluginsPage(let dataDirectoryName): openIDEPluginsPage(dataDirectoryName: dataDirectoryName)
        case .idePluginCheck(let dataDirectoryName): checkIDEPlugin(dataDirectoryName: dataDirectoryName)
        case let .folderHooks(source, folder):
            toggleHooks(for: source, in: URL(fileURLWithPath: folder, isDirectory: true))
        case let .addFolder(source): addFolder(for: source)
        case let .forgetFolder(source, folder):
            forgetFolder(URL(fileURLWithPath: folder, isDirectory: true), for: source)
        case let .trustCodexHooks(folder):
            lastError = nil
            codexTrust.press(URL(fileURLWithPath: folder, isDirectory: true), .reporting)
        }
    }

    /// Points the stable link at this build's sender and answers with the path another
    /// program should be given. Called at launch as well as at install time, so the link
    /// names a file that exists: whichever copy is running is the one that just claimed it.
    @discardableResult
    func refreshSenderLink() -> String {
        let sender = sender.refresh(forExecutableAt: executableURL)
        if case let .tiedToThisBuild(path) = sender {
            // Said out loud for the same reason a refused event is: the fallback works today
            // and stops working when this build goes away, and it would be written into
            // another program's configuration with nothing anywhere to explain it later.
            onLog("Stable sender link unavailable — registering this build directly: \(path)")
        }
        return sender.path
    }

    /// Every JetBrains IDE on this machine and where the plugin stands in each.
    ///
    /// Found again on every reading rather than kept: an IDE updated between two visits to
    /// the page keeps its settings in a different directory, so a remembered answer would
    /// describe a plugin the new version never loaded.
    private func idePluginReadings() -> [IDEPluginReading] {
        let isDaemonInstalled = JetBrainsInstallation.isDaemonInstalled()
        return JetBrainsIDEs.installed().map { ide in
            IDEPluginReading(
                ide: ide,
                presence: IDEPluginInstallation.presence(
                    productScheme: ide.productScheme,
                    isDaemonInstalled: isDaemonInstalled,
                    reply: IDEPluginFiles.reply(forDataDirectoryName: ide.product.dataDirectoryName),
                    check: ideChecks[ide.product.dataDirectoryName] ?? .notAsked
                )
            )
        }
    }

    private func openIDEPluginsPage(dataDirectoryName: String) {
        guard
            let ide = installedIDE(dataDirectoryName: dataDirectoryName),
            let productScheme = ide.productScheme,
            let staged = IDEPluginFiles.staged(),
            let url = IDEPluginInstallation.pluginsPageURL(productScheme: productScheme)
        else {
            onLog("Nothing to install into \(dataDirectoryName): no plugin file, or no address for that IDE")
            return
        }
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(staged.path, forType: .string)
        _ = NSWorkspace.shared.open(url)
        onLog("\(staged.plugin.fileName) copied — opened the Plugins page in \(ide.product.name)")
    }

    /// Asks one IDE whether the plugin is loaded in it, now.
    ///
    /// The only honest answer to that question: a directory on disk proves a file was copied,
    /// not that this IDE read it. So the token goes out in an address and the plugin writes it
    /// back into a file this app owns, and nothing but that file arriving says yes.
    private func checkIDEPlugin(dataDirectoryName: String) {
        guard
            let ide = installedIDE(dataDirectoryName: dataDirectoryName),
            let productScheme = ide.productScheme
        else {
            return
        }
        let token = IDEPluginInstallation.newToken()
        guard let url = IDEPluginInstallation.pingURL(productScheme: productScheme, token: token) else {
            return
        }
        ideChecks[dataDirectoryName] = .waiting(token: token)
        // The page shows the wait as it starts; the answer, when it comes, is another change.
        onChange()
        _ = NSWorkspace.shared.open(url)
        Task { [weak self] in
            await self?.awaitIDEPluginReply(dataDirectoryName: dataDirectoryName, token: token)
        }
    }

    /// Waits for the reply, and stops waiting.
    ///
    /// Polling rather than watching the directory, because the wait is bounded and short and a
    /// file-system watch for a file that usually appears in under a second is machinery with
    /// nothing to do the rest of the time. Whoever shows the answer is told either way: an
    /// answer that never came is the result the section exists to show.
    private func awaitIDEPluginReply(dataDirectoryName: String, token: String) async {
        for _ in 0..<Self.idePluginReplyAttempts {
            try? await Task.sleep(for: .milliseconds(250))
            if IDEPluginFiles.reply(forDataDirectoryName: dataDirectoryName)?.token == token {
                break
            }
        }
        ideChecks[dataDirectoryName] = .done(token: token)
        onChange()
    }

    private func installedIDE(dataDirectoryName: String) -> InstalledJetBrainsIDE? {
        JetBrainsIDEs.installed().first { $0.product.dataDirectoryName == dataDirectoryName }
    }

    /// Installs or removes an agent's hooks in one of its folders — the default one unless
    /// another is named.
    private func toggleHooks(for source: AgentSource, in folder: URL? = nil, allowRemoval: Bool = true) {
        perform {
            let folders = agentFolders
            let folder = folder ?? folders.defaultFolder(for: source)
            if source == .codex { codexTrust.hooksChanged(in: folder) }
            let key = heardFolder(folder, for: source, in: folders)
            let listed: String? = key == .default ? nil : folder.path
            let state = hookState(for: source, in: folder, folders: folders)
            guard state != .unreadable else {
                throw ToolingInstallerError.unreadable(installer.hooksPath(for: source, in: folder))
            }
            if state.wantsInstalling {
                // A listed folder that is not there is a mistyped or removed path. The default
                // folder may simply not exist yet, and installing into it is what it always did.
                if listed != nil, !FileManager.default.fileExists(atPath: folder.path) {
                    throw ToolingInstallerError.missingFolder(folder)
                }
                try installer.installHooks(
                    for: source,
                    in: folder,
                    senderPath: refreshSenderLink(),
                    hooks: ToolingHooks.hooks(for: source)
                )
                // After the write, so a failed install claims nothing. From here silence from
                // this folder is a fact about records this app put there, which is the only
                // silence it is entitled to report.
                heard.recordInstall(source, folder: key)
                onLog(ToolingRules.hooksInstalledMessage(for: source, folder: listed))
            } else if allowRemoval {
                try installer.removeHooks(for: source, in: folder)
                heard.forgetInstall(source, folder: key)
                onLog("\(AgentIcon.name(for: source)) hooks removed" + (listed.map { " from \($0)" } ?? ""))
            }
        }
    }

    /// Lists another folder this agent is started with. Nothing is written into it: the folder
    /// gets a row of its own, and installing there is a press of its own.
    private func addFolder(for source: AgentSource) {
        guard let chosen = chooseFolder(source) else {
            return
        }
        let canonical = AgentFolders.canonicalPath(of: chosen)
        if agentFolders.folders(for: source).contains(where: { AgentFolders.canonicalPath(of: $0) == canonical }) {
            onLog("\(chosen.path) is already one of \(AgentIcon.name(for: source))'s folders")
        } else {
            setExtraFolders(source, (extraFolders()[source] ?? []) + [chosen.path])
            onLog("Listed \(chosen.path) as a \(AgentIcon.name(for: source)) folder")
        }
        onChange()
    }

    /// Takes a listed folder off the list, and Agent Watch's hooks out of it first: hooks left
    /// in a folder nobody lists would keep reporting from a folder no row describes. Git
    /// protection's go too: its page shows the same folders, and a hook left behind refuses the
    /// agent every command once the app is gone. It goes last, so that a removal that fails
    /// halfway leaves the protection on. A removal that fails leaves the folder listed, so the row
    /// that says what went wrong stays.
    private func forgetFolder(_ folder: URL, for source: AgentSource) {
        let folders = agentFolders
        guard !folders.isDefault(folder, for: source) else {
            return
        }
        if source == .codex { codexTrust.hooksChanged(in: folder) }
        let canonical = AgentFolders.canonicalPath(of: folder)
        let others = folders.folders(for: source).filter { AgentFolders.canonicalPath(of: $0) != canonical }
        perform {
            if !FileManager.default.fileExists(atPath: folder.path) {
                onLog("\(folder.path) is not there — hooks in it, if any, stay")
            }
            // A link can make one file serve two folders, and the other one keeps its hooks.
            let item = installer.installedItem(for: source, in: folder)
            if others.contains(where: { installer.installedItem(for: source, in: $0).path == item.path }) {
                onLog("\(item.path) also serves another \(AgentIcon.name(for: source)) folder — left as it is")
            } else {
                try removeHooks(for: source, fromForgotten: folder, folders: folders)
            }
            let profile = GitHookInstaller.profileFile(for: source, in: folder)
            if others.contains(where: { GitHookInstaller.profileFile(for: source, in: $0).path == profile.path }) {
                if profile.path != item.path {
                    onLog("\(profile.path) also serves another \(AgentIcon.name(for: source)) folder — left as it is")
                }
            } else {
                try removeGitHook(for: source, in: folder)
            }
            heard.forgetInstall(source, folder: heardFolder(folder, for: source, in: folders))
            setExtraFolders(
                source,
                (extraFolders()[source] ?? []).filter {
                    AgentFolders.canonicalPath(of: URL(fileURLWithPath: $0, isDirectory: true)) != canonical
                })
            onLog("\(folder.path) is no longer a \(AgentIcon.name(for: source)) folder")
        }
    }

    private func removeHooks(for source: AgentSource, fromForgotten folder: URL, folders: AgentFolders) throws {
        switch hookState(for: source, in: folder, folders: folders) {
        case .absent:
            guard source == .claude else { break }
            let plugin = installer.installedItem(for: source, in: folder).path
            if try installer.removeClaudeRemains(in: folder) {
                onLog("The rest of an interrupted removal is gone from \(folder.path)")
            } else if FileManager.default.fileExists(atPath: plugin) {
                onLog("\(plugin) is not only Agent Watch's — left as it is")
            }
        // Never written over, as everywhere: the folder leaves the list and the file stays
        // as it was, which the log says.
        case .unreadable:
            onLog("\(installer.hooksPath(for: source, in: folder).path) cannot be read — left as it is")
        case .installed, .unheard, .incomplete, .stale:
            try installer.removeHooks(for: source, in: folder)
        }
    }

    private func removeGitHook(for source: AgentSource, in folder: URL) throws {
        do {
            guard try gitHook.apply(.status, source: source, profile: folder) != .absent else {
                // A link that leads nowhere, such as to a disk that is not mounted: the hook may
                // be in the file, and would come back with it.
                let profile = GitHookInstaller.profileFile(for: source, in: folder)
                if (try? FileManager.default.destinationOfSymbolicLink(atPath: profile.path)) != nil {
                    throw ToolingInstallerError.unreadable(profile)
                }
                return
            }
        } catch {
            // Without the hook in it, a file nobody can parse is no reason to keep the folder.
            guard GitHookInstaller.mayHoldTheHook(source: source, profile: folder) else {
                return
            }
            throw error
        }
        _ = try gitHook.apply(.remove, source: source, profile: folder)
        onLog("Git protection's hook removed from \(folder.path)")
    }

    /// The same question as `refreshSenderLink` without the announcement, for the page that
    /// shows the answer rather than acting on it. A line in the debug log every time a page
    /// is redrawn would bury the one that means something: a link that could not be made
    /// while installing.
    private func senderLink() -> SenderPath {
        // `current` and not `refresh`: this is the reporting path. The link is claimed at
        // launch and by `refreshSenderLink()`, and a page that describes what was written
        // must not be one of the things that writes it.
        return sender.current(forExecutableAt: executableURL)
    }

    /// Runs one tooling change, and says so either way.
    ///
    /// Failures are announced rather than thrown away: this writes into other programs'
    /// files, and a change that silently did nothing is the one outcome a person cannot
    /// diagnose.
    private func perform(_ change: () throws -> Void) {
        lastError = nil
        do {
            try change()
        } catch {
            // Foundation's own errors have a sentence too; anything else has only its name.
            let hasASentence = error is LocalizedError || error is CocoaError
            let reason = hasASentence ? error.localizedDescription : "\(error)"
            lastError = "Could not change the integration: \(reason)"
            onLog("Tooling change failed: \(reason)")
        }
        // After both outcomes. A change that failed still changes what the widget should say —
        // a refused write leaves a fault standing — and refreshing only on success left the
        // empty state describing the setup as it was before the attempt.
        onChange()
    }
}
