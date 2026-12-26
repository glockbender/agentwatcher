import AgentWatchCoreBridge
import AgentWatchLookup
import Foundation

/// The scan of a repository's working copies and what came of moving a cache to the Trash.
///
/// Apart from the page: a scan takes a while, and the person looks at another page or tab
/// meanwhile. The page is gone then, and its own state with it.
@MainActor
final class WorktreeDiskModel: ObservableObject {
    @Published private(set) var selectedFolder: URL?
    @Published private(set) var progress: String?
    @Published private(set) var report: WorktreeDiskReport?
    @Published private(set) var errorMessage: String?
    @Published private(set) var notice: String?

    private let activeFolders: @MainActor () async -> WorktreeSessionReading?

    /// `report` is a scan already made, for a picture of the page.
    init(report: WorktreeDiskReport? = nil, activeFolders: @escaping @MainActor () async -> WorktreeSessionReading?) {
        self.activeFolders = activeFolders
        self.report = report
        selectedFolder = report?.repository
    }

    func choose(_ result: Result<URL, any Error>) {
        switch result {
        case .success(let folder):
            selectedFolder = folder
            report = nil
            errorMessage = nil
            notice = nil
        case .failure(let error):
            if (error as NSError).code != NSUserCancelledError { errorMessage = error.localizedDescription }
        }
    }

    func scan() {
        guard let selectedFolder, progress == nil else { return }
        progress = WorkingCopyPage.words.scanning
        errorMessage = nil
        notice = nil
        Task {
            await readReport(in: selectedFolder)
            progress = nil
        }
    }

    private func readReport(in folder: URL) async {
        let active = await activeFolders()?.folders
        do {
            report = try await Task.detached(priority: .utility) {
                try WorktreeDiskScanner.scan(in: folder, activeFolders: active)
            }.value
        } catch {
            report = nil
            errorMessage = error.localizedDescription
        }
    }

    func moveToTrash(_ build: WorktreeBuildFolder) {
        guard let candidate = build.cleanup?.candidate, let selectedFolder, progress == nil else { return }
        progress = "Checking the cache…"
        errorMessage = nil
        notice = nil
        Task {
            if let active = await activeFolders() {
                do {
                    let folders = active.folders
                    let verified = try await Task.detached(priority: .userInitiated) {
                        try WorktreeCacheCleanup.verifiedTrashURL(candidate, activeFolders: folders)
                    }.value
                    if active.isCurrent() {
                        try FileManager.default.trashItem(at: verified, resultingItemURL: nil)
                        notice = "Moved \(build.folder.path) to Trash."
                    } else {
                        errorMessage = "Session activity changed during the check. The cache was kept."
                    }
                } catch {
                    errorMessage = error.localizedDescription
                }
            } else {
                errorMessage = "Could not locate all open sessions. The cache was kept."
            }
            progress = "Refreshing…"
            await readReport(in: selectedFolder)
            progress = nil
        }
    }
}
