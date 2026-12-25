import AgentWatchCore
import AgentWatchCoreBridge
import SwiftUI

struct GitProtectionProfiles: View {
    let folders: AgentFolders
    let codexTrust: CodexTrust

    var body: some View {
        Section(GitRulesCore.texts.profilesHeading) {
            ForEach(AgentSource.allCases, id: \.self) { source in
                ForEach(folders.folders(for: source), id: \.self) { profile in
                    GitProtectionProfile(
                        codexTrust: codexTrust, source: source, profile: profile,
                        displayPath: folders.isDefault(profile, for: source)
                            ? "~/" + profile.lastPathComponent : profile.path
                    )
                }
            }
        }
    }
}

private struct GitProtectionProfile: View {
    @ObservedObject var codexTrust: CodexTrust
    let source: AgentSource
    let profile: URL
    let displayPath: String
    @State private var state: GitHookInstaller.State?
    @State private var errorMessage: String?
    @State private var busy = false
    @State private var confirmsRemoval = false

    private let texts = GitRulesCore.texts

    private var row: GitRulesCore.Profile {
        let hook =
            switch state {
            case .registered: "registered"
            case .needsRepair: "needsRepair"
            case .absent: "absent"
            case nil: errorMessage == nil ? "checking" : "unavailable"
            }
        return GitRulesCore.profile(source, hook: hook)
    }

    private var color: Color {
        switch state {
        case .registered: .green
        case .needsRepair: .orange
        case .absent, nil: .secondary
        }
    }

    private var action: GitHookInstaller.Action {
        state == nil ? .status : .install
    }

    /// What the row offers about Codex's trust in the hook: only a hook that is there.
    private var trust: CodexTrust.Offer {
        source == .codex && state == .registered ? codexTrust.offer(for: profile, .gitProtection) : .unavailable
    }

    var body: some View {
        let row = row
        VStack(alignment: .leading, spacing: 6) {
            HStack(spacing: 12) {
                VStack(alignment: .leading, spacing: 2) {
                    Text(row.client)
                    Text(displayPath).font(.caption).foregroundStyle(.secondary)
                        .truncationMode(.middle).lineLimit(1).help(profile.path)
                }
                Spacer(minLength: 4)
                Label {
                    Text(row.status).fixedSize()
                } icon: {
                    Circle().fill(color).frame(width: 6, height: 6)
                }
                .foregroundStyle(.secondary)
                .font(.caption)
                .accessibilityLabel(row.status)
                if trust == .ask || trust == .asking {
                    Button(CodexTrustCore.words.title) { codexTrust.press(profile, .gitProtection) }
                        .disabled(trust == .asking)
                        .help(CodexTrustCore.words.hint)
                }
                if let button = row.button {
                    Button(button) {
                        if state == .registered { confirmsRemoval = true } else { start(action) }
                    }
                } else {
                    ProgressView().controlSize(.small).accessibilityHidden(true)
                }
            }
            .disabled(busy)
            if let errorMessage = errorMessage ?? (source == .codex ? codexTrust.problem(in: profile) : nil) {
                Text(errorMessage).font(.caption).foregroundStyle(.red)
            } else if let note = trust == .trusted ? CodexTrustCore.words.trusted : row.note {
                Text(note).font(.caption).foregroundStyle(.secondary)
            }
        }
        .task { await apply(.status) }
        .alert(texts.removeHookQuestion, isPresented: $confirmsRemoval) {
            Button(texts.cancel, role: .cancel) {}.keyboardShortcut(.defaultAction)
            Button(texts.removeHook, role: .destructive) { start(.remove) }
        } message: {
            Text(row.removeMessage)
        }
    }

    private func start(_ action: GitHookInstaller.Action) {
        busy = true
        Task { await apply(action) }
    }

    private func apply(_ action: GitHookInstaller.Action) async {
        let installer = GitHookInstaller(bundle: Bundle.main.bundleURL)
        let result = await Task.detached(priority: .utility) { [source, profile] in
            Result { try installer.apply(action, source: source, profile: profile) }
        }.value
        guard !Task.isCancelled else { return }
        busy = false
        if source == .codex, action != .status { codexTrust.hooksChanged(in: profile) }
        switch result {
        case .success(let state):
            self.state = state
            errorMessage = nil
        case .failure(let error):
            if action == .status { state = nil }
            errorMessage = error.localizedDescription
        }
    }
}
