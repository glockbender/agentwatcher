import AgentWatchCore
import AgentWatchCoreBridge
import AgentWatchLookup
import AppKit

/// Installs agent hooks, manages their sender link and lists the agents' folders.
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
    /// Writes the list, and says whether it was saved.
    private let setExtraFolders: (AgentSource, [String]) -> Bool
    /// The programs of an agent and the one to start (ADR-0074).
    private let programs: (AgentSource) -> ToolingCore.ProgramChoice?
    /// Writes which one a person chose, and says whether it was saved.
    private let setProgram: (AgentSource, String) -> Bool
    /// Asks the person for a folder. Injected because it is a window, and because a test has
    /// to be able to answer it.
    private let chooseFolder: (AgentSource) -> URL?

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
        setExtraFolders: @escaping (AgentSource, [String]) -> Bool = { _, _ in true },
        chooseFolder: @escaping (AgentSource) -> URL? = { _ in nil },
        gitHook: GitHookInstaller = GitHookInstaller(bundle: Bundle.main.bundleURL),
        programs: @escaping (AgentSource) -> ToolingCore.ProgramChoice? = { _ in nil },
        codexToStart: @escaping () -> @Sendable () -> String? = { { nil } },
        setProgram: @escaping (AgentSource, String) -> Bool = { _, _ in true }
    ) {
        self.installer = installer
        self.heard = heard
        self.sender = sender
        self.extraFolders = extraFolders
        self.setExtraFolders = setExtraFolders
        self.chooseFolder = chooseFolder
        self.gitHook = gitHook
        self.programs = programs
        self.setProgram = setProgram
        let executableURL =
            (executableURL ?? Bundle.main.executableURL ?? URL(fileURLWithPath: CommandLine.arguments[0]))
            .resolvingSymlinksInPath()
        self.executableURL = executableURL
        codexTrust = CodexTrust(hasProgram: { programs(.codex)?.used != nil }) { folder in
            let folders = installer.agentFolders(extra: extraFolders())
            return CodexTrustQuestion(
                program: codexToStart(),
                home: folders.home,
                folder: folder,
                isDefaultFolder: folders.isDefault(folder, for: .codex),
                senderPath: sender.current(forExecutableAt: executableURL).path,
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
            programs: AgentSource.allCases.reduce(into: [:]) { $0[$1] = programs($1) },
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
            let exists = FileManager.default.fileExists(atPath: folder.path)
            switch AgentInstallCore.step(
                in: state, isListed: listed != nil, exists: exists, allowsRemoval: allowRemoval)
            {
            case nil: throw ToolingChangeUnanswered()
            case let .refuse(failure):
                throw ToolingInstallerError(
                    failure,
                    at: failure == .missingFolder ? folder : installer.hooksPath(for: source, in: folder))
            case .nothing: break
            case .install:
                try installer.installHooks(for: source, in: folder, senderPath: refreshSenderLink())
                // After the write, so a failed install claims nothing. From here silence from
                // this folder is a fact about records this app put there, which is the only
                // silence it is entitled to report.
                heard.recordInstall(source, folder: key)
                ToolingRules.hooksInstalledMessage(for: source, folder: listed).map(onLog)
            case .remove:
                try installer.removeHooks(for: source, in: folder)
                heard.forgetInstall(source, folder: key)
                log(.hooksRemoved(folder: listed), about: source)
            }
        }
    }

    /// Starts this program of the agent from now on. Nothing is started here.
    func chooseProgram(_ stored: String, for source: AgentSource) {
        perform {
            guard setProgram(source, stored) else { throw ProgramChoiceNotSaved() }
        }
    }

    /// Lists another folder this agent is started with. Nothing is written into it: the folder
    /// gets a row of its own, and installing there is a press of its own.
    private func addFolder(for source: AgentSource) {
        guard let chosen = chooseFolder(source) else {
            return
        }
        let known = agentFolders.folders(for: source).map(AgentFolders.canonicalPath(of:))
        guard let isListed = AgentInstallCore.isListed(AgentFolders.canonicalPath(of: chosen), known: known) else {
            return perform { throw ToolingChangeUnanswered() }
        }
        if isListed {
            log(.alreadyListed(folder: chosen.path), about: source)
        } else {
            guard setExtraFolders(source, (extraFolders()[source] ?? []) + [chosen.path]) else {
                return perform { throw FolderListNotSaved() }
            }
            log(.listed(folder: chosen.path), about: source)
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
        let known = folders.folders(for: source)
        let listed = extraFolders()[source] ?? []
        let forgetting = AgentInstallCore.forgetting(
            place(of: folder, for: source), known: known.map { place(of: $0, for: source) },
            listed: listed.map { AgentFolders.canonicalPath(of: URL(fileURLWithPath: $0, isDirectory: true)) })
        if forgetting == .nothing { return }
        if source == .codex { codexTrust.hooksChanged(in: folder) }
        perform {
            guard case let .forget(hooks, profile, kept)? = forgetting else { throw ToolingChangeUnanswered() }
            if !FileManager.default.fileExists(atPath: folder.path) {
                log(.folderIsGone(folder.path), about: source)
            }
            if hooks.takeOut { try removeHooks(for: source, fromForgotten: folder, folders: folders) }
            say(hooks, of: installer.installedItem(for: source, in: folder), among: known, about: source)
            if profile.takeOut { try removeGitHook(for: source, in: folder) }
            say(profile, of: GitHookInstaller.profileFile(for: source, in: folder), among: known, about: source)
            // A folder that became a link to the default one shares its hooks, which stay.
            let key = heardFolder(folder, for: source, in: folders)
            if key != .default { heard.forgetInstall(source, folder: key) }
            guard setExtraFolders(source, kept.filter(listed.indices.contains).map { listed[$0] }) else {
                throw FolderListNotSaved()
            }
            log(.noLongerListed(folder: folder.path), about: source)
        }
    }

    /// A folder and the files in it the app writes to, where links lead.
    private func place(of folder: URL, for source: AgentSource) -> AgentInstallCore.Place {
        AgentInstallCore.Place(
            folder: AgentFolders.canonicalPath(of: folder),
            hooks: installer.installedItem(for: source, in: folder).path,
            profile: GitHookInstaller.profileFile(for: source, in: folder).path)
    }

    /// The log's line for a file another folder uses too.
    private func say(_ leaving: AgentInstallCore.Leaving, of file: URL, among known: [URL], about source: AgentSource) {
        guard let other = leaving.sharedWith, known.indices.contains(other) else { return }
        log(.sharedWith(file: file.path, other: known[other].path), about: source)
    }

    private func removeHooks(for source: AgentSource, fromForgotten folder: URL, folders: AgentFolders) throws {
        guard
            let state = installer.answeredHookState(
                for: source, in: folder,
                delivery: heard.delivery(for: source, folder: heardFolder(folder, for: source, in: folders))),
            let leaving = AgentInstallCore.hooksLeaving(state, of: source)
        else {
            throw ToolingChangeUnanswered()
        }
        // The hooks may lie behind a link that leads nowhere now, and would come back with its disk.
        let hooks = installer.hooksPath(for: source, in: folder)
        if ToolingInstaller.isBehindALostLink(hooks) {
            throw ToolingInstallerError(.linkIsLost, at: hooks)
        }
        switch leaving {
        case .nothing: break
        case .clearRemains:
            let plugin = installer.installedItem(for: source, in: folder).path
            if try installer.removeClaudeRemains(in: folder) {
                log(.remainsRemoved(folder: folder.path), about: source)
            } else if FileManager.default.fileExists(atPath: plugin) {
                log(.leftNotOurs(file: plugin), about: source)
            }
        case .leaveUnread:
            log(.leftUnread(file: installer.hooksPath(for: source, in: folder).path), about: source)
        case .remove:
            try installer.removeHooks(for: source, in: folder)
        }
    }

    private func removeGitHook(for source: AgentSource, in folder: URL) throws {
        do {
            guard try gitHook.apply(.status, source: source, profile: folder) != .absent else {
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
        log(.gitHookRemoved(folder: folder.path), about: source)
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

    private func log(_ line: AgentInstallCore.Line, about source: AgentSource) {
        AgentInstallCore.text(of: line, about: source).map(onLog)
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
            let said = AgentInstallCore.failed(reason)
            lastError = said?.page ?? reason
            onLog(said?.log ?? reason)
        }
        // After both outcomes. A change that failed still changes what the widget should say —
        // a refused write leaves a fault standing — and refreshing only on success left the
        // empty state describing the setup as it was before the attempt.
        onChange()
    }
}
