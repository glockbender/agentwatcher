import AgentWatchCoreBridge
import AgentWatchLookup
import AppKit
import SwiftUI
import UniformTypeIdentifiers

struct WorktreeDiskView: View {
    @ObservedObject var model: WorktreeDiskModel

    @State private var choosingFolder = false
    @State private var pending: (build: WorktreeBuildFolder, question: String)?

    private let words = WorkingCopyPage.words

    var body: some View {
        Form {
            Section {
                LabeledContent(words.repository) {
                    Button(model.selectedFolder?.path ?? words.chooseFolder) { choosingFolder = true }
                }
                HStack {
                    Button(words.scan) { model.scan() }
                        .disabled(model.selectedFolder == nil)
                    if let progress = model.progress {
                        ProgressView().controlSize(.small)
                        Text(progress).foregroundStyle(.secondary)
                    }
                }
            }.disabled(model.progress != nil)
            if let errorMessage = model.errorMessage {
                Text(errorMessage).foregroundStyle(.red).textSelection(.enabled)
            }
            if let notice = model.notice { Label(notice, systemImage: "checkmark.circle") }
            if let report = model.report, let lines = report.lines {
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
                .disabled(model.progress != nil)
            }
        }
        .fileImporter(isPresented: $choosingFolder, allowedContentTypes: [.folder], onCompletion: model.choose)
        .alert(
            "Move this cache to Trash?",
            isPresented: Binding(
                get: { pending != nil },
                set: { if !$0 { pending = nil } }
            ), presenting: pending
        ) { pending in
            Button("Cancel", role: .cancel) {}.keyboardShortcut(.defaultAction)
            Button("Move to Trash", role: .destructive) { model.moveToTrash(pending.build) }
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
}
