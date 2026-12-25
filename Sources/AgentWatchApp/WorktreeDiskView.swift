import AgentWatchCoreBridge
import AgentWatchLookup
import AppKit
import SwiftUI
import UniformTypeIdentifiers

struct WorktreeDiskView: View {
    let activeFolders: @MainActor () async -> WorktreeSessionReading?

    @State private var selectedFolder: URL?
    @State private var choosingFolder = false
    @State private var progress: String?
    @State private var report: WorktreeDiskReport?
    @State private var errorMessage: String?
    @State private var notice: String?
    @State private var pending: (build: WorktreeBuildFolder, question: String)?

    private let words = WorkingCopyPage.words

    /// `report` is a scan already made, for a picture of the page.
    init(activeFolders: @escaping @MainActor () async -> WorktreeSessionReading?, report: WorktreeDiskReport? = nil) {
        self.activeFolders = activeFolders
        _report = State(initialValue: report)
        _selectedFolder = State(initialValue: report?.repository)
    }

    var body: some View {
        Form {
            Section {
                LabeledContent(words.repository) {
                    Button(selectedFolder?.path ?? words.chooseFolder) { choosingFolder = true }
                }
                HStack {
                    Button(words.scan) {
                        notice = nil
                        scan()
                    }
                    .disabled(selectedFolder == nil)
                    if let progress {
                        ProgressView().controlSize(.small)
                        Text(progress).foregroundStyle(.secondary)
                    }
                }
            }.disabled(progress != nil)
            if let errorMessage { Text(errorMessage).foregroundStyle(.red).textSelection(.enabled) }
            if let notice { Label(notice, systemImage: "checkmark.circle") }
            if let report, let lines = report.lines {
                Section(words.bySize) {
                    LabeledContent(words.measured, value: lines.measured)
                    Text(words.measuredNote)
                        .font(.callout).foregroundStyle(.secondary)
                    ForEach(Array(zip(report.worktrees, lines.copies)), id: \.0.id) { entry, line in
                        DisclosureGroup {
                            worktree(entry, line)
                        } label: {
                            HStack {
                                VStack(alignment: .leading) {
                                    Text(line.title).font(.headline)
                                    Text(entry.folder.path).font(.caption).foregroundStyle(.secondary)
                                    if let eligible = line.eligible {
                                        Label(eligible, systemImage: "trash")
                                            .font(.caption)
                                    } else if let reason = entry.concerns.first {
                                        Label(reason, systemImage: "exclamationmark.triangle")
                                            .font(.caption).foregroundStyle(.secondary)
                                    }
                                }
                                Spacer()
                                Text(line.size).monospacedDigit()
                            }
                        }
                    }
                }
                .disabled(progress != nil)
            }
        }
        .fileImporter(isPresented: $choosingFolder, allowedContentTypes: [.folder]) { result in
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
        .alert(
            "Move this cache to Trash?",
            isPresented: Binding(
                get: { pending != nil },
                set: { if !$0 { pending = nil } }
            ), presenting: pending
        ) { pending in
            Button("Cancel", role: .cancel) {}.keyboardShortcut(.defaultAction)
            Button("Move to Trash", role: .destructive) { moveToTrash(pending.build) }
        } message: { pending in
            Text(pending.question)
        }
    }

    @ViewBuilder
    private func worktree(_ entry: WorktreeDiskEntry, _ line: WorkingCopyPage.Lines.Copy) -> some View {
        LabeledContent(words.owner, value: line.owner)
            .help(line.ownerEvidence)
        LabeledContent(words.localWork, value: line.localWork)
        if let history = entry.remoteHistory { Text(history).font(.callout) }
        ForEach(entry.concerns, id: \.self) { concern in
            Label(concern, systemImage: "exclamationmark.triangle")
                .foregroundStyle(.secondary)
        }
        folderActions(entry.folder)
        if entry.folders.isEmpty {
            Text(words.noFolders).foregroundStyle(.secondary)
        }
        ForEach(Array(zip(entry.folders, line.folders)), id: \.0.id) { build, line in
            VStack(alignment: .leading, spacing: 5) {
                LabeledContent(build.folder.lastPathComponent, value: line.size)
                    .font(.headline)
                Text(build.evidence)
                if let reason = build.cleanup?.reason ?? build.concern {
                    Text(reason).font(.callout).foregroundStyle(.secondary)
                }
                HStack {
                    if let question = line.question {
                        Button("Move Cache to Trash…") { pending = (build, question) }
                    }
                    folderActions(build.folder)
                }
            }.padding(.vertical, 4)
        }
    }

    private func folderActions(_ folder: URL) -> some View {
        HStack {
            Button("Show in Finder") { NSWorkspace.shared.activateFileViewerSelecting([folder]) }
            Button(words.copyPath) {
                NSPasteboard.general.clearContents()
                NSPasteboard.general.setString(folder.path, forType: .string)
            }
        }
    }

    private func scan() {
        guard let selectedFolder, progress == nil else { return }
        progress = words.scanning
        errorMessage = nil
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

    private func moveToTrash(_ build: WorktreeBuildFolder) {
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
