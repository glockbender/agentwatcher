import AgentWatchCore
import AgentWatchCoreBridge
import AgentWatchLookup
import SwiftUI

/// A profile here is the named local agent folder that produced the sample. It does not identify
/// the signed-in account: two folders can use one account, and one folder can switch accounts.
struct UsageProfilesView: View {
    let folders: AgentFolders
    let defaultClaudeUsage: AgentUsageLimits?
    let sessions: [SessionSnapshot]
    let readsTranscripts: Bool
    var readCodex: ReadCodex = Self.readCodexFolders
    @State private var codex: [URL: CodexProfileUsage] = [:]
    @State private var indexes: [URL: CodexTranscriptIndex] = [:]
    @State private var loading = false
    @State private var reload = 0

    typealias Indexes = [URL: CodexTranscriptIndex]

    /// The newest limits of each folder, and the indexes to go on from next time.
    typealias ReadCodex =
        @Sendable (_ folders: [URL], _ labels: [String], _ known: Indexes) -> ([URL: CodexProfileUsage], Indexes)

    static let readCodexFolders: ReadCodex = { folders, labels, known in
        var values: [URL: CodexProfileUsage] = [:]
        var updated = known
        for folder in folders {
            guard !Task.isCancelled else { break }
            var index = updated[folder] ?? CodexTranscriptIndex()
            index.locate(Set(labels), in: folder)
            updated[folder] = index
            values[folder] = CodexProfileUsage.latest(in: index, sessionLabels: labels, transcriptFiles: .live)
        }
        return (values, updated)
    }

    enum CodexStatus: Equatable {
        case transcriptsOff, reading, found(CodexProfileUsage), none
    }

    /// A reading already shown stays while a newer one is read; with none yet, the page says it
    /// is still reading rather than that there is nothing to find.
    static func codexStatus(readsTranscripts: Bool, usage: CodexProfileUsage?, loading: Bool) -> CodexStatus {
        let status =
            PageWordsCore.codexStatus(readsTranscripts: readsTranscripts, hasUsage: usage != nil, loading: loading)
            ?? unansweredCodexStatus(readsTranscripts: readsTranscripts, hasUsage: usage != nil, loading: loading)
        switch (status, usage) {
        case ("transcriptsOff", _): return .transcriptsOff
        case ("found", let usage?): return .found(usage)
        case ("reading", _): return .reading
        case ("none", _): return .none
        default:
            assertionFailure("the core gave a status this page does not know: \(status)")
            return .none
        }
    }

    /// The note a Codex folder shows for `status` in place of a reading.
    private func codexNote(_ status: String) -> String {
        PageWordsRules.usage.codexNotes[status] ?? PageWordsRules.unansweredUsage.codexNotes[status] ?? ""
    }

    static func unansweredCodexStatus(readsTranscripts: Bool, hasUsage: Bool, loading: Bool) -> String {
        guard readsTranscripts else { return "transcriptsOff" }
        if hasUsage { return "found" }
        return loading ? "reading" : "none"
    }

    /// The note a Claude folder shows in place of a reading, or `nil` when it shows one.
    static func claudeNote(isDefaultFolder: Bool, hasReading: Bool) -> String? {
        PageWordsCore.claudeNote(isDefaultFolder: isDefaultFolder, hasReading: hasReading)
            ?? PageWordsRules.unansweredClaudeNote(isDefaultFolder: isDefaultFolder, hasReading: hasReading)
    }

    private struct Request: Equatable {
        let folders: [URL]
        let labels: [String]
        let reload: Int
        let readsTranscripts: Bool
    }

    var body: some View {
        let request = Request(
            folders: folders.folders(for: .codex),
            labels: Array(Set(sessions.filter { $0.source == .codex }.map(\.transcriptLabel))).sorted(),
            reload: reload, readsTranscripts: readsTranscripts)
        VStack(alignment: .leading) {
            HStack {
                Text(PageWordsRules.usage.title).font(.title2.bold())
                Spacer()
                Button(PageWordsRules.usage.refresh) {
                    indexes = [:]
                    reload += 1
                }.keyboardShortcut("r", modifiers: .command)
            }
            Text(PageWordsRules.usage.profileNote)
                .font(.caption).foregroundStyle(.secondary)
            List {
                ForEach(AgentSource.allCases, id: \.self) { source in
                    Section(source == .claude ? "Claude" : "Codex") {
                        ForEach(folders.folders(for: source), id: \.self) { folder in
                            VStack(alignment: .leading, spacing: 4) {
                                Text(folder.path).font(.headline).textSelection(.enabled)
                                if source == .claude {
                                    if let note = Self.claudeNote(
                                        isDefaultFolder: folder == folders.defaultFolder(for: .claude),
                                        hasReading: defaultClaudeUsage != nil)
                                    {
                                        Text(note).font(.caption).foregroundStyle(.secondary)
                                    } else if let defaultClaudeUsage {
                                        reading(defaultClaudeUsage)
                                    }
                                } else {
                                    let status = Self.codexStatus(
                                        readsTranscripts: readsTranscripts, usage: codex[folder], loading: loading)
                                    if status == .transcriptsOff {
                                        Text(codexNote("transcriptsOff"))
                                            .font(.caption).foregroundStyle(.secondary)
                                    } else if status == .reading {
                                        Text(codexNote("reading"))
                                            .font(.caption).foregroundStyle(.secondary)
                                    } else if case .found(let usage) = status {
                                        reading(usage.limits)
                                        if let count = usage.chatTokens,
                                            let session = sessions.first(where: {
                                                $0.source == .codex && $0.transcriptLabel == usage.sessionLabel
                                            })
                                        {
                                            Text(
                                                "Tokens in \(session.title ?? "the observed chat") at this reading: \(count.formatted())"
                                            )
                                            .font(.caption)
                                        }
                                    } else {
                                        Text(codexNote("none"))
                                            .font(.caption).foregroundStyle(.secondary)
                                    }
                                }
                            }.padding(.vertical, 4)
                        }
                    }
                }
            }
        }.padding()
            .task(id: request) {
                guard request.readsTranscripts, !Task.isCancelled else {
                    codex = [:]
                    loading = false
                    return
                }
                loading = true
                let known = indexes
                let worker = Task.detached(priority: .utility) { [readCodex] in
                    readCodex(request.folders, request.labels, known)
                }
                let (values, updated) = await withTaskCancellationHandler {
                    await worker.value
                } onCancel: {
                    worker.cancel()
                }
                guard !Task.isCancelled else { return }
                codex = values
                indexes = updated
                loading = false
            }
    }

    @ViewBuilder
    private func reading(_ limits: AgentUsageLimits) -> some View {
        Text("Observed \(limits.observedAt.formatted(date: .abbreviated, time: .shortened))")
            .font(.caption).foregroundStyle(.secondary)
        window(PageWordsRules.usage.fiveHours, limits.fiveHour)
        window(PageWordsRules.usage.sevenDays, limits.sevenDay)
    }

    @ViewBuilder
    private func window(_ name: String, _ window: UsageWindow?) -> some View {
        if let window {
            HStack {
                Text(name)
                Text(
                    "\((100 - window.usedPercentage).formatted(.number.precision(.fractionLength(0...1))))% remaining at reading"
                )
                if let date = window.resetsAt {
                    Text("Renewal \(date.formatted(date: .abbreviated, time: .shortened))")
                } else {
                    Text(PageWordsRules.usage.renewalUnknown)
                }
            }.font(.caption)
        }
    }
}
