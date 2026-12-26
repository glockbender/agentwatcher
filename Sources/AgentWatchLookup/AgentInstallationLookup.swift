import AgentWatchCore
import AgentWatchCoreBridge
import Foundation

/// Best-effort discovery without launching a shell or executing an agent.
/// Missing means "not found in these locations", never "cannot be installed".
///
/// The places are written out because an app started from Finder gets launchd's `PATH`, which
/// holds none of them: the ones a person's shell adds are the ones where agents live.
///
/// Which of the programs found is started is the core's rule (`agent_program`, ADR-0074).
public enum AgentInstallationLookup {
    /// The agent's programs on this Mac and the one that would be started. `chosen` is what the
    /// settings hold. `nil` only when the core did not answer.
    ///
    /// Quick enough for the main thread: a signature nobody has checked yet is taken for a good one.
    /// `startable` checks it.
    public static func choice(
        for source: AgentSource, chosen: String?, home: URL = AgentWatchPaths.homeDirectory()
    ) -> ToolingCore.ProgramChoice? {
        choice(
            for: source, chosen: chosen, found: programs(for: source, home: home),
            isSound: ProgramSignature.mayBeSound)
    }

    /// The program to start now, its signature checked (`ProgramSignature`), which can take
    /// seconds: a caller on the main thread hands it off.
    public static func startable(
        _ source: AgentSource, chosen: String?, home: URL = AgentWatchPaths.homeDirectory()
    ) -> String? {
        choice(
            for: source, chosen: chosen, found: programs(for: source, home: home), isSound: ProgramSignature.isSound)?
            .used
    }

    /// The choice without the programs that are not sound. Only one about to be started is asked
    /// about: the check reads all of it, and an older version beside it is never started. What is
    /// refused goes with every link to it, or a link would stand in the list as a second program.
    static func choice(
        for source: AgentSource, chosen: String?, found: ToolingCore.FoundPrograms, isSound: (String) -> Bool
    ) -> ToolingCore.ProgramChoice? {
        let chosen = chosen.map { ToolingCore.ProgramPath(path: $0, key: key(of: $0)) }
        var refused: Set<String> = []
        while true {
            let left = ToolingCore.FoundPrograms(
                desktop: found.desktop.filter { !refused.contains($0.key) },
                others: found.others.filter { !refused.contains($0.key) })
            let choice = ToolingCore.programChoice(for: source, found: left, chosen: chosen)
            guard let used = choice?.used, !isSound(used),
                let key = left.desktop.first(where: { $0.path == used })?.key
                    ?? left.others.first(where: { $0.path == used })?.key
            else { return choice }
            refused.insert(key)
        }
    }

    /// Every program of the agent, whatever its signature.
    public static func programs(
        for source: AgentSource,
        home: URL = AgentWatchPaths.homeDirectory(),
        searchPath: String = ProcessInfo.processInfo.environment["PATH"] ?? "",
        applications: [URL] = [URL(fileURLWithPath: "/Applications")]
    ) -> ToolingCore.FoundPrograms {
        let directories =
            searchPath.split(separator: ":").map(String.init)
            + homeDirectories(for: source, home: home)
            + ["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin"]
        let others = directories.filter { $0.hasPrefix("/") }
            .map { URL(fileURLWithPath: $0).appendingPathComponent(source.rawValue).path }
        let applications = applications + [home.appendingPathComponent("Applications")]
        let desktop =
            switch source {
            case .claude: claudeDesktop(home: home, applications: applications)
            case .codex: codexDesktop(applications: applications)
            }
        return ToolingCore.FoundPrograms(
            desktop: desktop.filter { isProgram($0.path) },
            others: others.filter(isProgram).map {
                ToolingCore.ProgramPath(path: $0, key: key(of: $0))
            })
    }

    /// What two paths to one program share.
    private static func key(of path: String) -> String {
        URL(fileURLWithPath: path).resolvingSymlinksInPath().path
    }

    private static func isProgram(_ path: String) -> Bool {
        var isDirectory: ObjCBool = false
        return FileManager.default.fileExists(atPath: path, isDirectory: &isDirectory)
            && !isDirectory.boolValue && FileManager.default.isExecutableFile(atPath: path)
    }

    /// Claude Desktop downloads the Claude Code it runs into a folder of its own, a version beside
    /// the one before it. Measured on Claude Code 2.1.354.
    ///
    /// The folder outlives an app moved to the Trash, and nothing updates it from then on.
    private static func claudeDesktop(home: URL, applications: [URL]) -> [ToolingCore.DesktopProgram] {
        let isInstalled = applications.contains {
            FileManager.default.fileExists(atPath: $0.appendingPathComponent("Claude.app").path)
        }
        guard isInstalled else { return [] }
        let folder = home.appendingPathComponent("Library/Application Support/Claude/claude-code")
        return names(in: folder).flatMap { version in
            names(in: folder.appendingPathComponent(version)).map { build in
                desktop(
                    folder.appendingPathComponent("\(version)/\(build)/claude.app/Contents/MacOS/claude"),
                    version: version)
            }
        }
    }

    /// The ChatGPT app, and the Codex app before it, bring Codex in a package that names its
    /// version. Measured on Codex 0.180.0-alpha.5.1.
    private static func codexDesktop(applications: [URL]) -> [ToolingCore.DesktopProgram] {
        let bundles = applications.flatMap { folder in
            ["ChatGPT.app", "Codex.app"].map { folder.appendingPathComponent($0) }
        }
        return bundles.flatMap { bundle in
            let resources = bundle.appendingPathComponent("Contents/Resources")
            let package = resources.appendingPathComponent("codex-cli")
            let about = try? Data(contentsOf: package.appendingPathComponent("codex-package.json"))
            let version = about.flatMap { try? JSONDecoder().decode(CodexPackage.self, from: $0).version }
            return [
                desktop(package.appendingPathComponent("bin/codex"), version: version),
                desktop(resources.appendingPathComponent("codex"), version: nil),
            ]
        }
    }

    private struct CodexPackage: Decodable { let version: String }

    private static func desktop(_ program: URL, version: String?) -> ToolingCore.DesktopProgram {
        let about = try? FileManager.default.attributesOfItem(atPath: program.path)
        return ToolingCore.DesktopProgram(
            path: program.path, key: key(of: program.path), version: version,
            modified: (about?[.modificationDate] as? Date)?.timeIntervalSince1970)
    }

    private static func names(in folder: URL) -> [String] {
        ((try? FileManager.default.contentsOfDirectory(atPath: folder.path)) ?? []).filter { !$0.hasPrefix(".") }
    }

    /// Where installers and Node version managers put an agent under the home directory: the
    /// native installer, a global npm prefix, Claude's older local install, Volta, Bun, and
    /// every Node that nvm holds, newest-named first.
    private static func homeDirectories(for source: AgentSource, home: URL) -> [String] {
        var directories = [".local/bin", ".npm-global/bin"]
        if source == .claude {
            directories.append(".claude/local")
        }
        directories += [".volta/bin", ".bun/bin"]
        let versions = names(in: home.appendingPathComponent(".nvm/versions/node"))
        directories += versions.sorted(by: >).map { ".nvm/versions/node/\($0)/bin" }
        return directories.map { home.appendingPathComponent($0).path }
    }
}
