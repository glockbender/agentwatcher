import AgentWatchCoreBridge
import AgentWatchGit
import Darwin
import Foundation

/// A bounded, explicit inventory. A measured cache is not evidence that nobody is using it.
public struct WorktreeDiskReport: Sendable {
    public let repository: URL
    public let scannedAt: Date
    public let worktrees: [WorktreeDiskEntry]
    /// What the page says about the copies, in the same order. `nil` when the core did not answer.
    public let lines: WorkingCopyPage.Lines?

    init(repository: URL, scannedAt: Date, worktrees: [WorktreeDiskEntry]) {
        self.repository = repository
        self.scannedAt = scannedAt
        self.worktrees = worktrees
        lines = WorkingCopyPage.lines(
            for: worktrees.map { entry in
                WorkingCopyPage.Copy(
                    branch: entry.branch, folderName: entry.folder.lastPathComponent, bytes: entry.allocatedBytes,
                    owner: entry.owner, changes: entry.changes,
                    folders: entry.folders.map {
                        .init(
                            path: $0.folder.path, bytes: $0.allocatedBytes, eligible: $0.cleanup?.candidate != nil)
                    })
            })
    }
}

public struct WorktreeDiskEntry: Identifiable, Sendable {
    public var id: String { folder.path }
    public let folder: URL
    public let branch: String?
    public let owner: String?
    public let ownerEvidence: String?
    public let remoteHistory: String?
    public internal(set) var allocatedBytes: Int64?
    public internal(set) var changes: WorktreeChanges?
    public let concerns: [String]
    public let folders: [WorktreeBuildFolder]
}

public struct WorktreeBuildFolder: Identifiable, Sendable {
    public var id: String { folder.path }
    public let folder: URL
    public let allocatedBytes: Int64?
    public let evidence: String
    public let concern: String?
    public internal(set) var cleanup: WorktreeCacheAssessment?
}

public enum WorktreeDiskScanner {
    private typealias Failure = WorkingCopyRules.Failure

    /// Follows only Git's list for the selected repository. It never searches the home folder
    /// or reads session stores or remote state. Git uses local data to check working files.
    public static func scan(in folder: URL, timeLimit: TimeInterval = 45, activeFolders: Set<URL>? = nil) throws
        -> WorktreeDiskReport
    {
        let deadline = Date().addingTimeInterval(max(0, timeLimit))
        let common = try gitPath(["rev-parse", "--path-format=absolute", "--git-common-dir"], folder, deadline)
        let list = try git(["worktree", "list", "--porcelain", "-z"], folder, deadline)
        guard list.status == 0 else { throw Failure.repository }
        guard let records = WorkingCopyRules.records(in: list.output) else { throw Failure.list }
        let boundaries = measurementBoundaries(records: records, common: common)
        var openFiles: Result<Set<WorktreeCacheCleanup.OpenFileID>, Error>?
        func openFileSnapshot() throws -> Set<WorktreeCacheCleanup.OpenFileID> {
            let snapshot = openFiles ?? Result { try WorktreeCacheCleanup.openFileIDs(deadline: deadline) }
            openFiles = snapshot
            return try snapshot.get()
        }
        let entries = records.map {
            inspect(
                $0, common: common, boundaries: boundaries, activeFolders: activeFolders, deadline: deadline,
                openFiles: openFileSnapshot)
        }
        return WorktreeDiskReport(
            repository: common, scannedAt: Date(),
            worktrees: WorkingCopyRules.ordered(entries) { ($0.allocatedBytes, $0.id) })
    }

    static func measurementBoundaries(records: [WorkingCopyRules.Record], common: URL) -> Set<String> {
        var boundaries = Set(
            records.map { URL(fileURLWithPath: $0.path).resolvingSymlinksInPath().standardizedFileURL.path })
        boundaries.insert(common.path)
        return boundaries
    }

    private static func inspect(
        _ record: WorkingCopyRules.Record, common: URL, boundaries: Set<String>, activeFolders: Set<URL>?,
        deadline: Date, openFiles: () throws -> Set<WorktreeCacheCleanup.OpenFileID>
    ) -> WorktreeDiskEntry {
        let folder = URL(fileURLWithPath: record.path)
        let looked =
            record.bare
            ? nil
            : Result { try look(at: folder, common: common, boundaries: boundaries, deadline: deadline) }
                .mapError(failure)
        let copy = try? looked?.get()
        let active = activeFolders?.map { $0.resolvingSymlinksInPath().standardizedFileURL }
        let found = looked?.map {
            WorkingCopyRules.Found(
                root: $0.root, ownerMarkers: $0.ownerMarkers, operations: $0.operations, measured: $0.bytes != nil,
                changes: $0.changes, activeFolders: active)
        }
        let assessment = WorkingCopyRules.assess(record, found: found)
        guard let copy, let assessment, assessment.foldersInspected else {
            return WorktreeDiskEntry(
                folder: folder, branch: assessment?.branch ?? record.branch, owner: nil, ownerEvidence: nil,
                remoteHistory: nil, concerns: assessment?.concerns ?? [Failure.repository.localizedDescription],
                folders: [])
        }
        var cleanupEvidence: Result<WorktreeCacheCleanup.ScanEvidence, Error>?
        func cacheEvidence() throws -> WorktreeCacheCleanup.ScanEvidence {
            let snapshot =
                cleanupEvidence
                ?? Result {
                    guard let activeFolders else { throw Failure.metadata }
                    return try WorktreeCacheCleanup.scanEvidence(
                        repository: common, worktree: copy.root, activeFolders: activeFolders, deadline: deadline,
                        openFiles: openFiles)
                }
            cleanupEvidence = snapshot
            return try snapshot.get()
        }
        let folders = WorkingCopyRules.names.buildFolders.compactMap { name in
            inspectBuildFolder(
                copy.root.appendingPathComponent(name, isDirectory: true), in: copy.root, boundaries: boundaries,
                mayOfferCleanup: assessment.mayOfferCleanup, deadline: deadline, cacheEvidence: cacheEvidence)
        }
        return WorktreeDiskEntry(
            folder: folder, branch: assessment.branch, owner: assessment.owner,
            ownerEvidence: assessment.ownerMarker, remoteHistory: remoteHistory(in: folder, deadline: deadline),
            allocatedBytes: copy.bytes, changes: copy.changes, concerns: assessment.concerns,
            folders: WorkingCopyRules.ordered(folders) { ($0.allocatedBytes, $0.id) })
    }

    private struct Look {
        let root: URL
        let ownerMarkers: [String]
        let operations: [String]
        let bytes: Int64?
        let changes: WorktreeChanges?
    }

    private static func look(at folder: URL, common: URL, boundaries: Set<String>, deadline: Date) throws -> Look {
        // A stale registration may now name another repository. Do not inspect its data.
        let actual = try gitPath(["rev-parse", "--path-format=absolute", "--git-common-dir"], folder, deadline)
        guard actual == common else { throw Failure.changedRepository }
        let root = try gitPath(["rev-parse", "--show-toplevel"], folder, deadline)
        guard root == folder.resolvingSymlinksInPath().standardizedFileURL else { throw Failure.changedRepository }
        let admin = try gitPath(["rev-parse", "--absolute-git-dir"], folder, deadline)
        let names = WorkingCopyRules.names
        let bytes = try? measuredBytes(root, boundaries: boundaries, deadline: deadline)
        return Look(
            root: root,
            ownerMarkers: names.ownerMarkers.filter { isRegularFile(admin.appendingPathComponent($0)) },
            operations: names.operationMarkers.filter { exists(admin.appendingPathComponent($0)) },
            bytes: bytes, changes: bytes == nil ? nil : try? workingChanges(in: root, deadline: deadline))
    }

    /// What the report calls an error of a scan: Git that ran out of time, or one that could not
    /// be run or read.
    private static func failure(_ error: any Error) -> Failure {
        if let failure = error as? Failure { return failure }
        return BoundedCommand.isTimeout(error) ? .timeout : .repository
    }

    /// A locally recorded remote branch is evidence about the commit only. Its server may
    /// have changed, and modified or untracked working files are outside the commit.
    private static func remoteHistory(in folder: URL, deadline: Date) -> String? {
        let arguments = ["for-each-ref", "--count=1", "--contains=HEAD", "--format=%(refname)", "refs/remotes/"]
        let result = try? git(arguments, folder, deadline)
        let branch = result.flatMap { $0.status == 0 ? String(decoding: $0.output, as: UTF8.self) : nil }
        return WorkingCopyRules.remoteHistory(branch: branch)
    }

    private static func inspectBuildFolder(
        _ folder: URL, in tree: URL, boundaries: Set<String>, mayOfferCleanup: Bool, deadline: Date,
        cacheEvidence: () throws -> WorktreeCacheCleanup.ScanEvidence
    ) -> WorktreeBuildFolder? {
        let finding: WorkingCopyRules.Finding
        var bytes: Int64?
        do {
            guard
                let found = try measuredFinding(
                    folder, in: tree, boundaries: boundaries, deadline: deadline, bytes: &bytes)
            else { return nil }
            finding = found
        } catch {
            finding = .failed(failure(error))
        }
        let report = WorkingCopyRules.report(on: finding, mayOfferCleanup: mayOfferCleanup)
        var result = WorktreeBuildFolder(
            folder: folder, allocatedBytes: bytes, evidence: report?.evidence ?? "", concern: report?.concern)
        if report?.assessCleanup == true {
            result.cleanup = WorktreeCacheCleanup.assess(
                folder: folder, in: tree, deadline: deadline, evidence: cacheEvidence)
        }
        return result
    }

    /// What lies at a build folder's name, `nil` when no folder does. `bytes` is its size once it
    /// was measured.
    private static func measuredFinding(
        _ folder: URL, in tree: URL, boundaries: Set<String>, deadline: Date, bytes: inout Int64?
    ) throws -> WorkingCopyRules.Finding? {
        let attributes: [FileAttributeKey: Any]
        do {
            attributes = try FileManager.default.attributesOfItem(atPath: folder.path)
        } catch let error as NSError
            where error.domain == NSCocoaErrorDomain && error.code == NSFileReadNoSuchFileError
        {
            return nil
        } catch {
            throw Failure.metadata
        }
        if attributes[.type] as? FileAttributeType == .typeSymbolicLink { return .symbolicLink }
        guard attributes[.type] as? FileAttributeType == .typeDirectory else { return nil }
        var parentInfo = stat()
        guard lstat(tree.path, &parentInfo) == 0,
            let device = attributes[.systemNumber] as? NSNumber,
            device.int32Value == parentInfo.st_dev
        else { return .otherFileSystem }
        let tracked = try git(["ls-files", "--cached", "-z", "--", folder.lastPathComponent], tree, deadline)
        let ignored = try git(["check-ignore", "--quiet", "--", folder.lastPathComponent], tree, deadline)
        guard
            let standing = WorkingCopyRules.standing(
                listingStatus: tracked.status, listsFiles: !tracked.output.isEmpty, ignoreStatus: ignored.status)
        else { throw Failure.metadata }
        guard !boundaries.contains(folder.path) else { return .listedSeparately(standing) }
        bytes = try measuredBytes(folder, boundaries: boundaries, deadline: deadline)
        return .measured(standing, tagged: (try? WorktreeCacheCleanup.readCacheTag(in: folder)) != nil)
    }

    private static func exists(_ path: URL) -> Bool {
        (try? FileManager.default.attributesOfItem(atPath: path.path)) != nil
    }

    private static func isRegularFile(_ path: URL) -> Bool {
        let attributes = try? FileManager.default.attributesOfItem(atPath: path.path)
        return attributes?[.type] as? FileAttributeType == .typeRegular
    }

    private static func gitPath(_ arguments: [String], _ folder: URL, _ deadline: Date) throws -> URL {
        let result = try git(arguments, folder, deadline)
        guard result.status == 0, var path = String(data: result.output, encoding: .utf8), path.last == "\n" else {
            throw Failure.repository
        }
        path.removeLast()
        guard path.hasPrefix("/") else { throw Failure.repository }
        return URL(fileURLWithPath: path).resolvingSymlinksInPath().standardizedFileURL
    }

    private static func git(_ arguments: [String], _ folder: URL, _ deadline: Date) throws -> GitCommand.Result {
        let remaining = deadline.timeIntervalSinceNow
        guard remaining > 0 else { throw Failure.timeout }
        return try GitCommand.run(arguments, in: folder, timeout: min(remaining, GitCommand.timeLimit))
    }

    // The index can hide paths from ordinary status, and inspecting a submodule may execute its own
    // Git configuration. Either case leaves the completeness of the worktree status unknown.
    static func workingChanges(in tree: URL, deadline: Date) throws -> WorktreeChanges {
        let flags = try git(["ls-files", "-v", "--stage", "-z"], tree, deadline)
        guard flags.status == 0, WorkingCopyRules.indexShowsEveryPath(flags.output) else { throw Failure.metadata }
        let filters = try git(
            ["config", "--name-only", "--null", "--get-regexp", #"^filter\..*\.(clean|process|required)$"#], tree,
            deadline)
        guard filters.status == 0 || filters.status == 1,
            let arguments = WorkingCopyRules.statusArguments(filterNames: filters.output)
        else { throw Failure.metadata }
        let status = try git(arguments, tree, deadline)
        guard status.status == 0, let changes = WorkingCopyRules.changes(in: status.output) else {
            throw Failure.metadata
        }
        return changes
    }

    private struct FileID: Hashable {
        let device: dev_t
        let inode: ino_t
    }

    // Physical FTS is the walk used by BSD du. Pruning by exact path excludes a nested linked
    // copy without excluding unrelated folders that happen to share its name.
    static func measuredBytes(
        _ folder: URL, boundaries: Set<String>, deadline: Date, inspectEntry: ((stat) throws -> Void)? = nil
    ) throws -> Int64 {
        let clock = ContinuousClock()
        let end = clock.now.advanced(by: .seconds(min(deadline.timeIntervalSinceNow, 10)))
        guard let path = strdup(folder.path) else { throw Failure.size }
        defer { free(path) }
        var paths = [Optional(path), nil]
        return try paths.withUnsafeMutableBufferPointer { buffer in
            guard let walk = fts_open(buffer.baseAddress, FTS_PHYSICAL | FTS_XDEV | FTS_NOCHDIR, nil) else {
                throw Failure.size
            }
            defer { fts_close(walk) }
            var links = Set<FileID>()
            var bytes: Int64 = 0
            var rootDevice: dev_t?
            while true {
                try Task.checkCancellation()
                guard clock.now < end else { throw Failure.timeout }
                errno = 0
                guard let node = fts_read(walk) else {
                    guard errno == 0 else { throw Failure.size }
                    return bytes
                }
                let kind = Int32(node.pointee.fts_info)
                if kind == FTS_DP { continue }
                let nameIsGit = withUnsafePointer(to: &node.pointee.fts_name) { strcmp($0, ".git") == 0 }
                if node.pointee.fts_level > 0,
                    nameIsGit || (kind == FTS_D && boundaries.contains(String(cString: node.pointee.fts_path)))
                {
                    if kind == FTS_D, fts_set(walk, node, FTS_SKIP) != 0 { throw Failure.size }
                    continue
                }
                guard kind != FTS_DNR, kind != FTS_ERR, kind != FTS_NS, kind != FTS_DC,
                    let info = node.pointee.fts_statp?.pointee
                else { throw Failure.size }
                if node.pointee.fts_level == 0 {
                    guard kind == FTS_D else { throw Failure.size }
                    rootDevice = info.st_dev
                }
                if rootDevice != info.st_dev { continue }
                try inspectEntry?(info)
                if kind != FTS_D, info.st_nlink > 1,
                    !links.insert(FileID(device: info.st_dev, inode: info.st_ino)).inserted
                {
                    continue
                }
                guard info.st_blocks >= 0, info.st_blocks <= (Int64.max - bytes) / 512 else { throw Failure.size }
                bytes += info.st_blocks * 512
            }
        }
    }
}
