import Foundation

public enum GitBranchOperation: String, CaseIterable, Identifiable, Sendable {
    case push, forcePush, delete

    public var id: Self { self }

    public var defaultLevel: GitCheckLevel {
        switch self {
        case .push: .none
        case .forcePush: .name
        case .delete: .click
        }
    }
}

/// Shared with AgentWatchGit. Version 1 applied each type to both editable operations.
public struct GitProtectionRules: Codable, Equatable, Sendable {
    public struct Rules: Codable, Equatable, Sendable {
        private var push: [GitBranchType]?
        public var forcePush: [GitBranchType] = []
        public var delete: [GitBranchType] = []

        public init() {}

        public var isEmpty: Bool { [GitBranchOperation.push, .forcePush, .delete].allSatisfy { self[$0].isEmpty } }

        public subscript(operation: GitBranchOperation) -> [GitBranchType] {
            get {
                switch operation {
                case .push: push ?? []
                case .forcePush: forcePush
                case .delete: delete
                }
            }
            set {
                switch operation {
                case .push: push = newValue.isEmpty ? nil : newValue
                case .forcePush: forcePush = newValue
                case .delete: delete = newValue
                }
            }
        }
    }

    public static let fileName = "git-branch-types.json"
    private static let maxBytes = 1024 * 1024
    private let version: Int
    public var enabled: Bool
    public var global: Rules
    public var repositories: [String: Rules]
    private var defaults: LevelOverrides?
    private var protectedBranches: LevelOverrides?

    public init() {
        version = 2
        enabled = true
        global = Rules()
        repositories = [:]
    }

    public enum DefaultRule: CaseIterable, Identifiable, Sendable {
        case unmatched, protected

        public var id: Self { self }

        public func factoryLevel(for operation: GitBranchOperation) -> GitCheckLevel {
            self == .protected ? .name : operation.defaultLevel
        }
    }

    public func defaultLevel(_ rule: DefaultRule, for operation: GitBranchOperation) -> GitCheckLevel {
        let levels = rule == .protected ? protectedBranches : defaults
        return levels?[operation] ?? rule.factoryLevel(for: operation)
    }

    public mutating func setDefaultLevel(_ level: GitCheckLevel, for rule: DefaultRule, operation: GitBranchOperation) {
        let override = level == rule.factoryLevel(for: operation) ? nil : level
        switch rule {
        case .unmatched:
            var levels = defaults ?? LevelOverrides()
            levels[operation] = override
            defaults = levels.isEmpty ? nil : levels
        case .protected:
            var levels = protectedBranches ?? LevelOverrides()
            levels[operation] = override
            protectedBranches = levels.isEmpty ? nil : levels
        }
    }

    public static func load(from url: URL) throws -> Self {
        let file: FileHandle
        do {
            file = try FileHandle(forReadingFrom: url)
        } catch let error as CocoaError where error.code == .fileNoSuchFile || error.code == .fileReadNoSuchFile {
            return Self()
        }
        defer { try? file.close() }
        let data = try file.read(upToCount: maxBytes + 1) ?? Data()
        guard data.count <= maxBytes else { throw Failure.tooLarge }
        let decoder = JSONDecoder()
        switch try decoder.decode(Version.self, from: data).version {
        case 1:
            let old = try decoder.decode(LegacyGitBranchRules.Table.self, from: data)
            var rules = Self()
            rules.global.forcePush = old.types
            // The editor uses the rule ID to locate changes. Each operation owns its copy.
            rules.global.delete = old.types.map { GitBranchType(name: $0.name, patterns: $0.patterns, level: $0.level) }
            return rules
        case 2:
            return try decoder.decode(Self.self, from: data)
        case let version:
            throw Failure.unknownVersion(version)
        }
    }

    public func save(to url: URL) throws {
        let encoder = JSONEncoder()
        encoder.outputFormatting = [.prettyPrinted, .sortedKeys, .withoutEscapingSlashes]
        let data = try encoder.encode(self)
        guard data.count <= Self.maxBytes else { throw Failure.tooLarge }
        try FileManager.default.createDirectory(at: url.deletingLastPathComponent(), withIntermediateDirectories: true)
        try data.write(to: url, options: .atomic)
    }

    /// The level for `branch`, read both as written and with letter case ignored, whichever is
    /// stronger — as the hook reads it (`BranchRules::selected` in `native/git-protection`). A
    /// disk that ignores case stores `Main` in the file of `main`, so a rule for `main` holds for
    /// `Main` too, and neither reading may weaken the other.
    public func level(
        for operation: GitBranchOperation, branch: String, repository: String?, protected: Bool = false
    ) -> (level: GitCheckLevel, source: String?) {
        let exact = level(for: operation, branch: branch, repository: repository, protected: protected, folded: false)
        let folded = level(for: operation, branch: branch, repository: repository, protected: protected, folded: true)
        return folded.level > exact.level ? folded : exact
    }

    private func level(
        for operation: GitBranchOperation, branch: String, repository: String?, protected: Bool, folded: Bool
    ) -> (level: GitCheckLevel, source: String?) {
        func match(_ rules: [GitBranchType]) -> GitBranchType? {
            rules.first {
                $0.patterns.contains {
                    folded
                        ? GitBranchTypes.matches(pattern: $0.lowercased(), name: branch.lowercased())
                        : GitBranchTypes.matches(pattern: $0, name: branch)
                }
            }
        }
        let globalRule = match(global[operation])
        let fallback = defaultLevel(protected ? .protected : .unmatched, for: operation)
        let level = globalRule?.level ?? fallback
        if let repository, let rules = repositories[repository], let local = match(rules[operation]),
            local.level > (protected ? max(level, fallback) : level)
        {
            return (local.level, local.name)
        }
        if protected && level < fallback { return (fallback, nil) }
        return (level, globalRule?.name)
    }

    private struct LevelOverrides: Codable, Equatable, Sendable {
        var push: GitCheckLevel?
        var forcePush: GitCheckLevel?
        var delete: GitCheckLevel?

        var isEmpty: Bool { push == nil && forcePush == nil && delete == nil }

        subscript(operation: GitBranchOperation) -> GitCheckLevel? {
            get {
                switch operation {
                case .push: push
                case .forcePush: forcePush
                case .delete: delete
                }
            }
            set {
                switch operation {
                case .push: push = newValue
                case .forcePush: forcePush = newValue
                case .delete: delete = newValue
                }
            }
        }
    }

    private struct Version: Decodable { let version: Int }

    private enum Failure: LocalizedError {
        case tooLarge
        case unknownVersion(Int)

        var errorDescription: String? {
            switch self {
            case .tooLarge: "The Git protection rules file is too large (maximum 1 MB)."
            case let .unknownVersion(version):
                "The branch rules file has version \(version), which this Agent Watch cannot read."
            }
        }
    }
}

public struct GitProtectionRepository: Equatable, Sendable {
    public let folder: URL
    public let key: String

    public init(folder: URL) throws {
        let result = try GitCommand.run(["rev-parse", "--git-common-dir"], in: folder)
        guard result.status == 0, var path = String(data: result.output, encoding: .utf8)
        else { throw Failure.invalidRepository }
        if path.hasSuffix("\n") { path.removeLast() }
        guard !path.isEmpty else { throw Failure.invalidRepository }
        let directory =
            path.hasPrefix("/")
            ? URL(fileURLWithPath: path, isDirectory: true)
            : folder.appendingPathComponent(path, isDirectory: true)
        self.folder = folder
        key = directory.resolvingSymlinksInPath().standardizedFileURL.path
    }

    private enum Failure: LocalizedError {
        case invalidRepository

        var errorDescription: String? { "Choose a folder in a Git repository." }
    }
}
