import Foundation

/// What the core says about a repository's working copies (ADR-0032): what Git's answers mean,
/// what speaks against touching a copy, and the words of the Working Copies page. Running Git and
/// measuring the disk are the app's (`WorktreeDiskScanner`).
public enum WorkingCopyRules {
    /// What to look for on disk.
    package struct Names: Decodable, Sendable {
        /// Folders worth measuring inside a copy. They are candidates to inspect, never a list of
        /// what may be deleted.
        package let buildFolders: [String]
        /// Entries of a copy's Git folder that mean an unfinished operation or a lock.
        package let operationMarkers: [String]
        /// The files the apps that make copies leave in the Git folder.
        package let ownerMarkers: [String]
        /// The ones of apps that retire their copies themselves.
        package let agentMarkers: [String]
        package let cacheTag: String
        package let cacheTagSignature: String
    }

    package static let names: Names = RustCore.require(Asked(rule: Plain(rule: "names")), answering: Names.self)

    /// One copy as Git lists it.
    package struct Record: Codable, Equatable, Sendable {
        package let path: String
        package let branch: String?
        package let bare: Bool
        package let locked: Bool
        package let prunable: Bool
    }

    /// Why a repository or a copy could not be looked at.
    package enum Failure: String, Encodable, LocalizedError {
        case repository, changedRepository, list, metadata, size, timeout

        package var errorDescription: String? {
            RustCore.require(Asked(rule: FailureRule(failure: self)), answering: String.self)
        }
    }

    /// What was found in a copy that is still the repository's. Paths are components, root first.
    package struct Found: Encodable {
        let root: [String]
        let ownerMarkers: [String]
        let operations: [String]
        let measured: Bool
        let changes: WorktreeChanges?
        /// The folders the open sessions work in, `nil` when that is not known.
        let activeFolders: [[String]]?

        package init(
            root: URL, ownerMarkers: [String], operations: [String], measured: Bool, changes: WorktreeChanges?,
            activeFolders: [URL]?
        ) {
            self.root = Self.components(of: root)
            self.ownerMarkers = ownerMarkers
            self.operations = operations
            self.measured = measured
            self.changes = changes
            self.activeFolders = activeFolders?.map(Self.components)
        }

        /// Git and an agent may spell one "й" as one character or as two, and the core compares
        /// bytes, so both go over in one spelling.
        private static func components(of folder: URL) -> [String] {
            folder.pathComponents.map(\.precomposedStringWithCanonicalMapping)
        }
    }

    package struct Assessment: Decodable {
        package let branch: String?
        package let owner: String?
        package let ownerMarker: String?
        package let concerns: [String]
        package let foldersInspected: Bool
        package let mayOfferCleanup: Bool
    }

    /// How Git regards a build folder.
    package enum Standing: String, Codable {
        case tracked, ignored, notIgnored
    }

    /// What was found at a build folder's name.
    package enum Finding: Encodable {
        case symbolicLink
        case otherFileSystem
        /// Git lists the folder as a copy or as the repository itself.
        case listedSeparately(Standing)
        /// `tagged` says whether the folder holds a valid cache tag.
        case measured(Standing, tagged: Bool)
        case failed(Failure)

        private enum Key: String, CodingKey {
            case kind, standing, tagged, failure
        }

        package func encode(to encoder: any Encoder) throws {
            var form = encoder.container(keyedBy: Key.self)
            switch self {
            case .symbolicLink:
                try form.encode("symbolicLink", forKey: .kind)
            case .otherFileSystem:
                try form.encode("otherFileSystem", forKey: .kind)
            case .listedSeparately(let standing):
                try form.encode("listedSeparately", forKey: .kind)
                try form.encode(standing, forKey: .standing)
            case .measured(let standing, let tagged):
                try form.encode("measured", forKey: .kind)
                try form.encode(standing, forKey: .standing)
                try form.encode(tagged, forKey: .tagged)
            case .failed(let failure):
                try form.encode("failed", forKey: .kind)
                try form.encode(failure, forKey: .failure)
            }
        }
    }

    package struct BuildFolderReport: Decodable {
        package let evidence: String
        package let concern: String
        package let assessCleanup: Bool
    }

    /// The copies in what `git worktree list --porcelain -z` printed.
    package static func records(in output: Data) -> [Record]? {
        read("worktreeList", output, answering: [Record]?.self) ?? nil
    }

    /// Whether the index, as `git ls-files -v --stage -z` prints it, hides no path from status.
    package static func indexShowsEveryPath(_ listing: Data) -> Bool {
        read("indexShowsEveryPath", listing, answering: Bool.self) ?? false
    }

    /// How to ask Git for the status `changes(in:)` reads, from the names of the copy's content
    /// filters.
    package static func statusArguments(filterNames: Data) -> [String]? {
        read("statusArguments", filterNames, answering: [String]?.self) ?? nil
    }

    package static func changes(in status: Data) -> WorktreeChanges? {
        read("statusChanges", status, answering: WorktreeChanges?.self) ?? nil
    }

    /// What the report says about a copy. `found` is `nil` for a bare one, which has nothing to
    /// look at. A copy the core did not answer about is one nobody may touch: the caller treats
    /// `nil` as a copy that could not be read.
    package static func assess(_ record: Record, found: Result<Found, Failure>?) -> Assessment? {
        RustCore.ask(Asked(rule: AssessRule(record: record, inspection: found)), answering: Assessment.self)
    }

    /// How Git regards a build folder, or `nil` when its answers are not ones.
    package static func standing(listingStatus: Int32, listsFiles: Bool, ignoreStatus: Int32) -> Standing? {
        RustCore.ask(
            Asked(
                rule: StandingRule(
                    listingStatus: listingStatus, listsFiles: listsFiles, ignoreStatus: ignoreStatus)),
            answering: Standing?.self) ?? nil
    }

    package static func report(on finding: Finding, mayOfferCleanup: Bool) -> BuildFolderReport? {
        RustCore.ask(
            Asked(rule: BuildFolderRule(finding: finding, mayOfferCleanup: mayOfferCleanup)),
            answering: BuildFolderReport.self)
    }

    /// What the locally recorded remote branches say about a copy's commit. `branch` is what
    /// `git for-each-ref --contains=HEAD` printed, `nil` when it could not be asked.
    package static func remoteHistory(branch: String?) -> String? {
        RustCore.ask(Asked(rule: HistoryRule(branch: branch)), answering: String.self)
    }

    /// `items` in the order the report lists them: the largest first, unknown sizes last.
    package static func ordered<Item>(_ items: [Item], by size: (Item) -> (bytes: Int64?, path: String)) -> [Item] {
        let sizes = items.map(size).map { OrderRule.Item(bytes: $0.bytes, path: $0.path) }
        let places = RustCore.ask(Asked(rule: OrderRule(items: sizes)), answering: [Int].self)
        return places?.compactMap { items.indices.contains($0) ? items[$0] : nil } ?? items
    }

    /// The folder of the project the shared Git folder `commonDirectory` belongs to.
    package static func projectFolder(of commonDirectory: URL) -> URL {
        let folder = RustCore.ask(
            Asked(rule: ProjectRule(commonDirectory: commonDirectory.pathComponents)), answering: [String].self)
        return folder.map { URL(fileURLWithPath: NSString.path(withComponents: $0), isDirectory: true) }
            ?? commonDirectory
    }

    private static func read<Answer: Decodable>(_ file: String, _ output: Data, answering: Answer.Type) -> Answer? {
        RustCore.ask(Read(reading: Read.Reading(file: file)), about: output, answering: answering)
    }

    fileprivate struct Asked<Rule: Encodable>: Encodable {
        let op = "workingCopiesRule"
        let rule: Rule
    }

    fileprivate struct Plain: Encodable {
        let rule: String
    }

    private struct Read: Encodable {
        struct Reading: Encodable {
            let file: String
        }
        let op = "readGitOutput"
        let reading: Reading
    }

    private struct FailureRule: Encodable {
        let rule = "scanFailure"
        let failure: Failure
    }

    private struct AssessRule: Encodable {
        let record: Record
        let inspection: Result<Found, Failure>?

        private enum Key: String, CodingKey {
            case rule, record, inspection
        }

        func encode(to encoder: any Encoder) throws {
            var form = encoder.container(keyedBy: Key.self)
            try form.encode("assess", forKey: .rule)
            try form.encode(record, forKey: .record)
            switch inspection {
            case .success(let found): try form.encode(found, forKey: .inspection)
            case .failure(let failure): try form.encode(["failure": failure], forKey: .inspection)
            case nil: break
            }
        }
    }

    private struct StandingRule: Encodable {
        let rule = "buildFolderStanding"
        let listingStatus: Int32
        let listsFiles: Bool
        let ignoreStatus: Int32
    }

    private struct BuildFolderRule: Encodable {
        let rule = "buildFolder"
        let finding: Finding
        let mayOfferCleanup: Bool
    }

    private struct HistoryRule: Encodable {
        let rule = "remoteHistory"
        let branch: String?
    }

    private struct OrderRule: Encodable {
        struct Item: Encodable {
            let bytes: Int64?
            let path: String
        }
        let rule = "reportOrder"
        let items: [Item]
    }

    private struct ProjectRule: Encodable {
        let rule = "projectFolder"
        let commonDirectory: [String]
    }
}

/// What a working copy holds that its commit does not.
public struct WorktreeChanges: Codable, Equatable, Sendable {
    public let hasStagedChanges: Bool
    public let hasTrackedEdits: Bool
    public let hasUntrackedFiles: Bool

    public init(hasStagedChanges: Bool, hasTrackedEdits: Bool, hasUntrackedFiles: Bool) {
        self.hasStagedChanges = hasStagedChanges
        self.hasTrackedEdits = hasTrackedEdits
        self.hasUntrackedFiles = hasUntrackedFiles
    }

    package var isClean: Bool { !hasStagedChanges && !hasTrackedEdits && !hasUntrackedFiles }
}

/// What the Working Copies page says, by `working_copies_page` of the core.
public enum WorkingCopyPage {
    public struct Words: Decodable, Sendable {
        public let repository: String
        public let chooseFolder: String
        public let scan: String
        public let scanning: String
        public let bySize: String
        public let measured: String
        public let measuredNote: String
        public let owner: String
        public let localWork: String
        public let noFolders: String
        public let copyPath: String
    }

    public static let words: Words = RustCore.require(
        WorkingCopyRules.Asked(rule: WorkingCopyRules.Plain(rule: "pageWords")), answering: Words.self)

    public struct Copy: Encodable, Sendable {
        public struct Folder: Encodable, Sendable {
            let path: String
            let bytes: Int64?
            /// Whether the app offers to move this cache to the Trash.
            let eligible: Bool

            public init(path: String, bytes: Int64?, eligible: Bool) {
                self.path = path
                self.bytes = bytes
                self.eligible = eligible
            }
        }
        let branch: String?
        let folderName: String
        let bytes: Int64?
        let owner: String?
        let changes: WorktreeChanges?
        let folders: [Folder]

        public init(
            branch: String?, folderName: String, bytes: Int64?, owner: String?, changes: WorktreeChanges?,
            folders: [Folder]
        ) {
            self.branch = branch
            self.folderName = folderName
            self.bytes = bytes
            self.owner = owner
            self.changes = changes
            self.folders = folders
        }
    }

    /// What the page says about a report: the copies in the order asked, their folders too.
    public struct Lines: Decodable, Sendable {
        public struct Copy: Decodable, Sendable {
            public let title: String
            public let size: String
            public let owner: String
            public let ownerEvidence: String
            public let localWork: String
            /// How much the caches that may go take, `nil` when none may.
            public let eligible: String?
            public let folders: [Folder]
        }
        public struct Folder: Decodable, Sendable {
            public let size: String
            /// What to say before the cache is moved to the Trash, `nil` when it is not offered.
            public let question: String?
        }
        public let measured: String
        public let copies: [Copy]
    }

    public static func lines(for copies: [Copy]) -> Lines? {
        RustCore.ask(WorkingCopyRules.Asked(rule: LinesRule(copies: copies)), answering: Lines.self)
    }

    private struct LinesRule: Encodable {
        let rule = "pageLines"
        let copies: [Copy]
    }
}
