import AgentWatchCore
import AgentWatchCoreBridge
import Foundation

/// Puts Agent Watch into the agents on this machine, and takes it back out.
///
/// Everything about *what* to write and what a configuration means is the core's
/// (`AgentInstallCore`) and is tested without a disk. What lives here is the disk: which file,
/// where, and how to leave it in a state another program can read.
@MainActor
final class ToolingInstaller {
    private let home: URL
    private let fileManager = FileManager.default
    /// A seam for tests: what happens between reading Codex's file and writing it.
    var beforeWritingCodexHooks: () -> Void = {}
    /// Use an explicit home when installing into an isolated configuration.
    init(home: URL? = nil) {
        self.home = home ?? AgentWatchPaths.homeDirectory()
    }

    /// Every folder of each agent: the defaults under this installer's home and the ones listed.
    func agentFolders(extra: [AgentSource: [String]]) -> AgentFolders {
        AgentFolders(home: home, extra: extra)
    }

    /// The folder an agent uses when nothing in its environment names another, under this
    /// installer's home. Every hook operation works on it unless it is given a folder.
    func defaultFolder(for source: AgentSource) -> URL {
        AgentFolders.defaultFolder(for: source, home: home)
    }

    // MARK: - Claude hooks, which live in a plugin of our own

    /// The folder Claude Code loads a personal plugin from: `skills/` in whichever folder it
    /// was started with — measured on Claude Code 2.1.294, a Claude started with
    /// `CLAUDE_CONFIG_DIR` loads the plugins there and none under `~/.claude`.
    private func claudePluginDirectory(in folder: URL) -> URL { AgentInstallCore.pluginFolder(in: folder) }

    private func claudeManifestURL(in folder: URL) -> URL { AgentInstallCore.pluginManifest(in: folder) }

    private func claudeHooksURL(in folder: URL) -> URL { AgentInstallCore.pluginHooks(in: folder) }

    // MARK: - By agent, so the caller does not have to know which

    /// The three hook operations, keyed by agent and done in one of its folders — the default
    /// one when none is named.
    ///
    /// Each is a switch over two genuinely different mechanisms — a folder we own for Claude
    /// Code, a merge into somebody else's file for Codex — and the point is that the switch
    /// happens once, here, instead of at every call site.
    /// - Parameter delivery: what is known about these records ever having run. Not readable
    ///   from any configuration, so it is handed in by whoever remembers.
    func hookState(for source: AgentSource, in folder: URL? = nil, delivery: HookDelivery) -> ToolingInstallationState {
        answeredHookState(for: source, in: folder, delivery: delivery) ?? .unreadable
    }

    /// The same state, `nil` when the core gave no answer. A page may show that as a file it could
    /// not read; a change that lets go of the folder may not take it for one.
    func answeredHookState(
        for source: AgentSource, in folder: URL? = nil, delivery: HookDelivery
    ) -> ToolingInstallationState? {
        let folder = folder ?? defaultFolder(for: source)
        // A file that is not there is an answer, told to the core as no bytes; a file that cannot be
        // opened is not.
        let data: Data?
        do { data = try contents(of: hooksPath(for: source, in: folder)) } catch { return .unreadable }
        switch AgentInstallCore.senders(in: data, of: source) {
        case .found(let senders)?:
            let gone = Set(senders.values).filter { !fileManager.fileExists(atPath: $0) }
            return AgentInstallCore.state(of: source, senders: senders, gone: gone, delivery: delivery)
        case .unreadable?:
            return .unreadable
        case nil:
            return nil
        }
    }

    func installHooks(for source: AgentSource, in folder: URL? = nil, senderPath: String) throws {
        let folder = folder ?? defaultFolder(for: source)
        switch source {
        case .claude: try installClaudeHooks(in: folder, senderPath: senderPath)
        case .codex: try changeCodexHooks(in: folder, sender: senderPath)
        }
    }

    func removeHooks(for source: AgentSource, in folder: URL? = nil) throws {
        let folder = folder ?? defaultFolder(for: source)
        switch source {
        case .claude: try removeClaudeHooks(in: folder)
        case .codex: try changeCodexHooks(in: folder, sender: nil)
        }
    }

    /// Where this agent's hook file lives, for a message that has to name it. A person told
    /// only that "the configuration cannot be read" has to guess which of three files is meant.
    func hooksPath(for source: AgentSource, in folder: URL? = nil) -> URL {
        let folder = folder ?? defaultFolder(for: source)
        switch source {
        case .claude: return claudeHooksURL(in: folder)
        case .codex: return codexHooksURL(in: folder)
        }
    }

    /// What installing puts in a folder and removing takes out, where links lead: the plugin's own
    /// folder, or Codex's file. Two folders that share it share the hooks.
    func installedItem(for source: AgentSource, in folder: URL) -> URL {
        switch source {
        case .claude: return claudePluginDirectory(in: folder).resolvingSymlinksInPath()
        case .codex: return codexHooksURL(in: folder).resolvingSymlinksInPath()
        }
    }

    private func installClaudeHooks(in folder: URL, senderPath: String) throws {
        // The mirror of the guard on removal, and the reason that guard needs one: writing a
        // manifest into somebody else's folder of the same name would make it look like ours,
        // and removal trusts the manifest — so the next uninstall would delete their work.
        try refuseAFolderThatIsNotOurs(in: folder)
        guard let plugin = AgentInstallCore.claudePlugin(sender: senderPath) else { throw ToolingChangeUnanswered() }
        try write(Data(plugin.manifest.utf8), to: claudeManifestURL(in: folder))
        try write(Data(plugin.hooks.utf8), to: claudeHooksURL(in: folder))
    }

    /// Takes the plugin away, folder and all.
    ///
    /// Refuses a folder it cannot recognise as its own. This deletes a directory under a
    /// person's `~/.claude`, and a person may well have a skill of their own by this name —
    /// removing that would be destroying their work, not uninstalling ours. The manifest is
    /// the proof: it is written by the installer and names the plugin. So it goes last, and a
    /// removal that stopped halfway can be pressed again.
    private func removeClaudeHooks(in folder: URL) throws {
        let pluginDirectory = claudePluginDirectory(in: folder)
        guard fileManager.fileExists(atPath: pluginDirectory.path) else {
            return
        }
        try refuseAFolderThatIsNotOurs(in: folder)
        // Of a link only the link is taken away, never what it leads to.
        if isFolder(pluginDirectory) {
            let proof = claudeManifestURL(in: folder).deletingLastPathComponent().lastPathComponent
            for name in try fileManager.contentsOfDirectory(atPath: pluginDirectory.path) where name != proof {
                try fileManager.removeItem(at: pluginDirectory.appendingPathComponent(name))
            }
        }
        try fileManager.removeItem(at: pluginDirectory)
    }

    /// Takes away what an interrupted removal left of the plugin: our manifest alone, or folders
    /// with no file in them. Anything more may be a person's own work beside our manifest.
    /// - Returns: whether there was anything to take.
    func removeClaudeRemains(in folder: URL) throws -> Bool {
        let pluginDirectory = claudePluginDirectory(in: folder)
        let manifest = claudeManifestURL(in: folder)
        guard isFolder(pluginDirectory), holdsNoFile(pluginDirectory, but: manifest) else {
            return false
        }
        do {
            try refuseAFolderThatIsNotOurs(in: folder)
        } catch is ToolingInstallerError {
            return false
        }
        try fileManager.removeItem(at: pluginDirectory)
        return true
    }

    /// Throws unless the plugin folder is absent, carries our own manifest or holds no file.
    ///
    /// The manifest is the proof, because the installer is the only thing that writes one. Empty
    /// folders are what an interrupted removal could leave, and nobody's work.
    private func refuseAFolderThatIsNotOurs(in folder: URL) throws {
        let pluginDirectory = claudePluginDirectory(in: folder)
        guard fileManager.fileExists(atPath: pluginDirectory.path) else {
            return
        }
        guard !holdsNoFile(pluginDirectory) else {
            return
        }
        guard let data = try? Data(contentsOf: claudeManifestURL(in: folder)) else {
            throw ToolingInstallerError(.notOurs, at: pluginDirectory)
        }
        guard let isOurs = AgentInstallCore.isOurManifest(data) else { throw ToolingChangeUnanswered() }
        guard isOurs else { throw ToolingInstallerError(.notOurs, at: pluginDirectory) }
    }

    /// A folder itself, not a link to one.
    private func isFolder(_ url: URL) -> Bool {
        let type = try? fileManager.attributesOfItem(atPath: url.path)[.type] as? FileAttributeType
        return type == .typeDirectory
    }

    /// Whether there is nothing in a folder but folders. One that cannot be read, or holds a link,
    /// counts as holding something.
    private func holdsNoFile(_ folder: URL, but expected: URL? = nil) -> Bool {
        guard isFolder(folder), let names = try? fileManager.contentsOfDirectory(atPath: folder.path) else {
            return false
        }
        return names.allSatisfy { name in
            let item = folder.appendingPathComponent(name)
            return item.path == expected?.path || holdsNoFile(item, but: expected)
        }
    }

    // MARK: - Codex hooks, which live in Codex's own file

    /// The file in whichever folder Codex was started with — measured on Codex 0.153.4 and
    /// 0.161.0, a Codex started with `CODEX_HOME` reads this file there and no other.
    private func codexHooksURL(in folder: URL) -> URL { AgentInstallCore.codexHooks(in: folder) }

    /// Merges our hooks into Codex's own file, or takes them out when there is no `sender`.
    ///
    /// Codex has no plugin mechanism, so unlike Claude this is somebody else's file that we
    /// add to rather than a folder we own. Whatever else is in it keeps its place, and the
    /// file is saved before it is changed.
    private func changeCodexHooks(in folder: URL, sender: String?) throws {
        try fileManager.createDirectory(
            at: folder, withIntermediateDirectories: true, attributes: [.posixPermissions: 0o700])
        let lock = try AgentProfileLock(folder)
        defer { withExtendedLifetime(lock) {} }
        let url = codexHooksURL(in: folder)
        // Changed where a link leads. Measured on macOS 27.2: an atomic write to a link puts a
        // plain file in its place.
        let file = url.resolvingSymlinksInPath()
        guard (try? fileManager.destinationOfSymbolicLink(atPath: file.path)) == nil else {
            throw ToolingInstallerError(.unreadable, at: url)
        }
        let before = try contents(of: url)
        switch AgentInstallCore.codexChange(of: before, sender: sender) {
        case nil: throw ToolingChangeUnanswered()
        case .unreadable: throw ToolingInstallerError(.unreadable, at: url)
        case .unchanged: return
        case let .write(changed, saveFirst):
            if saveFirst { try backUp(file, beside: url) }
            beforeWritingCodexHooks()
            guard try contents(of: url) == before else {
                throw ToolingInstallerError(.changedMeanwhile, at: url)
            }
            try write(changed, to: file)
        }
    }

    // MARK: - The disk

    /// Whether the way to a file goes through a link that leads nowhere, such as to a disk that is
    /// not mounted. What lies behind it cannot be told from a file that is not there.
    nonisolated static func isBehindALostLink(_ file: URL, fileManager: FileManager = .default) -> Bool {
        var place = file
        while place.pathComponents.count > 1 {
            if (try? fileManager.destinationOfSymbolicLink(atPath: place.path)) != nil,
                !fileManager.fileExists(atPath: place.path)
            {
                return true
            }
            place.deleteLastPathComponent()
        }
        return false
    }

    /// A configuration file, or `nil` when there is none — and a thrown error when there is
    /// one this app cannot read.
    ///
    /// Those last two used to be the same answer, and they are opposites to a writer. Nothing
    /// there means start from an empty object; unreadable means somebody's configuration is
    /// in a state we do not understand, and starting from an empty object would write that
    /// emptiness over the rest of it. One trailing comma in `settings.json` cost the model,
    /// the permissions and every MCP server it named.
    private func contents(of url: URL) throws -> Data? {
        do {
            return try Data(contentsOf: url)
        } catch let error as CocoaError where error.code == .fileReadNoSuchFile {
            return nil
        } catch {
            throw ToolingInstallerError(.unreadable, at: url)
        }
    }

    /// Saves a file the app is about to change but does not own, under a name of the moment.
    ///
    /// - Parameter url: the name the copy goes beside, a link to `file` perhaps. The file itself
    ///   is copied: a copy of the link would lead to the changed text.
    private func backUp(_ file: URL, beside url: URL) throws {
        let now = Date()
        // Two changes inside one second share a timestamp, which a first version of this
        // discovered by failing: install and remove in the same test second collided. The next
        // attempt's name is tried until one is free, because overwriting a backup with another
        // backup loses exactly the thing being kept.
        for attempt in 1... {
            guard let name = AgentInstallCore.backupName(of: url.lastPathComponent, at: now, attempt: attempt) else {
                throw ToolingChangeUnanswered()
            }
            let destination = url.deletingLastPathComponent().appendingPathComponent(name)
            if !fileManager.fileExists(atPath: destination.path) {
                return try fileManager.copyItem(at: file, to: destination)
            }
        }
    }

    private func write(_ bytes: Data, to url: URL) throws {
        try fileManager.createDirectory(
            at: url.deletingLastPathComponent(),
            withIntermediateDirectories: true
        )
        try bytes.write(to: url, options: .atomic)
    }
}

/// Why a change was not made, in the core's words, naming the file or folder.
struct ToolingInstallerError: LocalizedError, Equatable {
    let failure: AgentInstallCore.Failure
    let path: String

    init(_ failure: AgentInstallCore.Failure, at url: URL) {
        self.failure = failure
        path = url.path
    }

    var errorDescription: String? { AgentInstallCore.text(of: failure, at: path) ?? path }
}

/// The settings file did not take the list of an agent's folders.
struct FolderListNotSaved: LocalizedError {
    var errorDescription: String? { "Agent Watch could not save the list of folders." }
}

struct ProgramChoiceNotSaved: LocalizedError {
    var errorDescription: String? { "Agent Watch could not save which program to start." }
}

/// The core did not say what to write, so nothing was written (ADR-0071). The one sentence it
/// cannot supply.
struct ToolingChangeUnanswered: LocalizedError {
    var errorDescription: String? { "Agent Watch could not work out the change, so it wrote nothing." }
}
