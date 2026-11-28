import AgentWatchCore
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
            detail = [agent, session.projectName == title ? nil : session.projectName].compactMap { $0 }.joined(
                separator: " · ")
            canResetBeacon = session.source == .codex && session.pendingCodexQuestions?.isEmpty == false
        }
    }

    @Published private(set) var rows: [Row] = []
    @Published private(set) var unavailableID: String?
    private let focus: (String) -> SessionClick
    private let resetBeacon: (String) -> Void

    init(focus: @escaping (String) -> SessionClick, resetBeacon: @escaping (String) -> Void) {
        self.focus = focus
        self.resetBeacon = resetBeacon
    }

    func update(_ sessions: [SessionSnapshot]) {
        let waiting = sessions.filter { $0.needsUserReply && !$0.isHeadlessRun }
            .sorted { lhs, rhs in
                lhs.lastObservedAt == rhs.lastObservedAt ? lhs.id < rhs.id : lhs.lastObservedAt > rhs.lastObservedAt
            }.map(Row.init)
        guard waiting != rows else { return }
        rows = waiting
        if let unavailableID, !waiting.contains(where: { $0.id == unavailableID }) { self.unavailableID = nil }
    }

    func open(_ id: String) {
        guard rows.contains(where: { $0.id == id }) else { return }
        unavailableID = focus(id) == .raised ? nil : id
    }

    func resetBeacon(for id: String) {
        guard rows.contains(where: { $0.id == id && $0.canResetBeacon }) else { return }
        resetBeacon(id)
    }
}

struct WaitingChatsView: View {
    @ObservedObject var model: WaitingChatsModel

    var body: some View {
        if model.rows.isEmpty {
            Text("All caught up. No chats are waiting for a reply.")
                .foregroundStyle(.secondary).padding()
                .frame(maxWidth: .infinity, maxHeight: .infinity)
        } else {
            List(model.rows) { row in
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
