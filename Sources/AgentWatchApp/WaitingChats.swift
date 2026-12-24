import AgentWatchCore
import AgentWatchCoreBridge
import SwiftUI

@MainActor
final class WaitingChatsModel: ObservableObject {
    struct Row: Equatable, Identifiable {
        let id: String
        let title: String
        let detail: String
        let canResetBeacon: Bool

        init(_ session: SessionSnapshot) {
            id = session.id
            title = session.title ?? session.projectName ?? "Chat \(session.id.suffix(8))"
            let agent = session.source == .codex ? "Codex" : "Claude"
            detail = [agent, session.projectName == title ? nil : session.projectName, session.gitBranch]
                .compactMap { $0 }.joined(separator: " · ")
            canResetBeacon = session.source == .codex && session.pendingCodexQuestions?.isEmpty == false
        }

        init(_ row: WaitingChatsCore.Row) {
            id = row.id
            title = row.title
            detail = row.detail
            canResetBeacon = row.canResetBeacon
        }
    }

    @Published private(set) var rows: [Row] = []
    /// The sessions behind the rows: a search asks the core about these again, and only these,
    /// since a chat that is not waiting is never in what a search leaves.
    private var sessions: [SessionSnapshot] = []
    @Published private(set) var unavailableID: String?
    private let focus: (String) -> SessionClick
    private let resetBeacon: (String) -> Void

    init(focus: @escaping (String) -> SessionClick, resetBeacon: @escaping (String) -> Void) {
        self.focus = focus
        self.resetBeacon = resetBeacon
    }

    func update(_ sessions: [SessionSnapshot]) {
        let waiting = WaitingChatsRules.rows(of: sessions)
        let ids = Set(waiting.map(\.id))
        self.sessions = sessions.filter { ids.contains($0.id) }
        guard waiting != rows else { return }
        rows = waiting
        if let unavailableID, !waiting.contains(where: { $0.id == unavailableID }) { self.unavailableID = nil }
    }

    func visibleRows(search: String, projectEntries: [ProjectBrowserEntry]) -> [Row] {
        WaitingChatsRules.visibleRows(rows, of: sessions, search: search, projectEntries: projectEntries)
    }

    func open(_ id: String) {
        guard rows.contains(where: { $0.id == id }) else { return }
        unavailableID = focus(id) == .raised ? nil : id
    }

    func resetBeacon(for id: String) {
        guard rows.contains(where: { $0.id == id && $0.canResetBeacon }) else { return }
        resetBeacon(id)
    }

    /// Whether the ring's own menu has anything to reset.
    var canResetBeacon: Bool { rows.contains(where: \.canResetBeacon) }

    /// Forgets the open questions of every Codex chat. Waits for a permission and Claude's stay.
    func resetEveryBeacon() {
        for row in rows where row.canResetBeacon {
            resetBeacon(row.id)
        }
    }
}

struct WaitingChatsView: View {
    @ObservedObject var model: WaitingChatsModel
    let search: String
    let projectEntries: [ProjectBrowserEntry]

    var body: some View {
        let rows = model.visibleRows(search: search, projectEntries: projectEntries)
        if rows.isEmpty {
            Text(model.rows.isEmpty ? "All caught up. No chats are waiting for a reply." : "No matching chats")
                .foregroundStyle(.secondary).padding()
                .frame(maxWidth: .infinity, maxHeight: .infinity)
        } else {
            List(rows) { row in
                Button {
                    model.open(row.id)
                } label: {
                    HStack {
                        VStack(alignment: .leading, spacing: 3) {
                            Text(row.title).font(.headline).lineLimit(2)
                            Text(row.detail).foregroundStyle(.secondary)
                            if model.unavailableID == row.id {
                                Text("Couldn’t open this chat. Open it in its app or try again.").foregroundStyle(
                                    .secondary)
                            }
                        }
                        Spacer()
                        Image(systemName: "arrow.up.forward").accessibilityHidden(true)
                    }
                    .padding(.vertical, 4).contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .contextMenu {
                    if row.canResetBeacon {
                        Button("Reset Beacon") { model.resetBeacon(for: row.id) }
                    }
                }
            }
        }
    }
}
