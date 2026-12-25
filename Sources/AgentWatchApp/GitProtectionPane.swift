import AgentWatchCore
import AgentWatchCoreBridge
import AgentWatchGit
import SwiftUI
import UniformTypeIdentifiers

struct GitProtectionPane: View {
    let profiles: AgentFolders
    var codexTrust = CodexTrust.unavailable()
    var rulesURL = AgentWatchPaths.supportDirectory()?.appendingPathComponent(GitRulesCore.fileName)

    private enum FolderUse { case rules, preview }
    private struct PreviewRequest: Equatable {
        let repository: GitProtectionRepository?
        let branch: String
    }
    private struct EditorSelection: Identifiable {
        let id = UUID()
        let operation: GitRulesCore.Operation
        let scope: GitRulesCore.Scope
        let editor: GitRulesCore.Editor
        let rule: GitRulesCore.Page.Rule?
        let index: Int?
    }
    private struct DefaultSelection: Identifiable {
        let id = UUID()
        let rule: GitRulesCore.DefaultRule
        let operation: GitRulesCore.Operation
        let level: GitRulesCore.Level
    }

    /// The rules file's bytes, `nil` until read and when they cannot be: the page then shows the
    /// original rules and changes nothing.
    @State private var document: Data?
    @State private var settingsError: String?
    @State private var confirmsDisable = false
    @State private var operation = GitRulesCore.Operation.delete
    @State private var oneRepository = false
    @State private var rulesRepository: GitProtectionRepository?
    @State private var previewRepository: GitProtectionRepository?
    @State private var folderError: String?
    @State private var choosingFolder = false
    @State private var folderUse = FolderUse.rules
    @State private var readingFolder = false
    @State private var branch = ""
    @State private var evidence: GitRulesCore.Evidence?
    @State private var previewError: String?
    @State private var readingPreview = false
    @State private var confirmsLegacyRemoval = false
    @State private var editor: EditorSelection?
    @State private var defaultEditor: DefaultSelection?

    private let texts = GitRulesCore.texts

    private var scope: GitRulesCore.Scope { oneRepository ? .repository(rulesRepository?.key) : .all }
    private var shownDocument: Data { document ?? GitRulesCore.original }
    private var previewRequest: PreviewRequest { PreviewRequest(repository: previewRepository, branch: branch) }

    var body: some View {
        // A file the core refuses never becomes `document`, so there is always a page.
        let page = try? GitRulesCore.page(in: shownDocument, operation, scope)
        ScrollViewReader { proxy in
            Form {
                if let page {
                    protectionSwitch(page)
                    GitProtectionProfiles(folders: profiles, codexTrust: codexTrust)
                    branchRules(page) { withAnimation { proxy.scrollTo("branch-preview", anchor: .top) } }
                    branchPreview(page).id("branch-preview")
                }
            }
        }
        .task {
            codexTrust.pageOpened()
            loadRules()
        }
        .task(id: previewRequest) { await readPreview(previewRequest) }
        .fileImporter(isPresented: $choosingFolder, allowedContentTypes: [.folder], onCompletion: acceptFolder)
        .sheet(item: $editor) { selection in
            GitProtectionRuleEditor(
                editor: selection.editor, rule: selection.rule, change: { try edit(selection, $0) })
        }
        .sheet(item: $defaultEditor) { selection in
            GitProtectionDefaultEditor(
                rule: selection.rule, operation: selection.operation, currentLevel: selection.level
            ) { try change(.default(selection.rule, selection.operation, $0)) }
        }
        .alert(texts.disableQuestion, isPresented: $confirmsDisable) {
            Button(texts.cancel, role: .cancel) {}.keyboardShortcut(.defaultAction)
            Button(texts.disableButton, role: .destructive) { setEnabled(false) }
        } message: {
            Text(texts.disableMessage)
        }
        .alert(texts.projectRuleQuestion, isPresented: $confirmsLegacyRemoval) {
            Button(texts.cancel, role: .cancel) {}.keyboardShortcut(.defaultAction)
            Button(texts.removeRule, role: .destructive) { removeLegacyRule() }
        } message: {
            Text(texts.projectRuleMessage)
        }
    }

    private func protectionSwitch(_ page: GitRulesCore.Page) -> some View {
        Section {
            Toggle(
                isOn: Binding(
                    get: { page.enabled },
                    set: { value in
                        if value { setEnabled(true) } else { confirmsDisable = true }
                    })
            ) {
                Label {
                    Heading(title: texts.switchTitle, hint: page.switchHint)
                } icon: {
                    Image(systemName: page.enabled ? "checkmark.shield" : "shield.slash")
                        .foregroundStyle(page.enabled ? Color.accentColor : Color.secondary)
                }
            }
            .toggleStyle(.switch)
            .disabled(document == nil)
            if let settingsError { errorText(settingsError) }
        } footer: {
            // The hook judges a command by its text, which can always be written another way
            // (ADR-0045): say so where the person turns it on, so the switch reads as no promise.
            Footnote(texts.switchFootnote)
        }
    }

    private func branchRules(_ page: GitRulesCore.Page, openPreview: @escaping () -> Void) -> some View {
        Section {
            Picker("Git operation", selection: $operation) {
                ForEach(GitRulesCore.Operation.allCases) { operation in
                    Text(operation.words.title).tag(operation)
                }
            }
            .pickerStyle(.segmented)
            .labelsHidden()

            Picker(texts.ruleScope, selection: $oneRepository) {
                Text(texts.allRepositories).tag(false)
                Text(texts.oneRepository).tag(true)
            }
            if oneRepository {
                LabeledContent(texts.repository) {
                    repositoryButton(rulesRepository, use: .rules)
                }
                if let folderError, folderUse == .rules { errorText(folderError) }
            }
            ForEach(page.defaults, id: \.rule) { defaultRow($0) }
            ForEach(Array(page.rules.enumerated()), id: \.offset) { index, rule in
                HStack {
                    Text(rule.patterns)
                        .font(.system(.body, design: .monospaced))
                        .lineLimit(2)
                        .help(rule.patterns)
                    Spacer()
                    Text(rule.levelTitle)
                        .foregroundStyle(.secondary)
                        .fixedSize(horizontal: true, vertical: false)
                    Button(texts.edit) { openEditor(rule, at: index) }
                        .accessibilityLabel("Edit rule for \(rule.patterns)")
                        .disabled(document == nil)
                }
            }
            Button {
                openEditor()
            } label: {
                Label(operation.words.addRule, systemImage: "plus")
            }
            .disabled(document == nil || !page.canAddRule)
        } header: {
            HStack {
                Text(texts.rulesHeading)
                Spacer()
                Button(texts.previewButton, systemImage: "arrow.down", action: openPreview)
                    .labelStyle(.titleAndIcon)
                    .buttonStyle(.borderless)
            }
        } footer: {
            Footnote(page.footnote)
        }
    }

    private func defaultRow(_ shown: GitRulesCore.Page.Default) -> some View {
        LabeledContent {
            HStack {
                Text(shown.levelTitle)
                if !oneRepository {
                    Button(texts.edit) {
                        defaultEditor = DefaultSelection(rule: shown.rule, operation: operation, level: shown.level)
                    }
                    .accessibilityLabel("Edit \(shown.title) for \(operation.words.title)")
                    .disabled(document == nil)
                }
            }
        } label: {
            Heading(title: shown.rowTitle, hint: shown.hint)
        }
    }

    private func branchPreview(_ page: GitRulesCore.Page) -> some View {
        Section(texts.previewHeading) {
            LabeledContent(texts.repository) {
                repositoryButton(previewRepository, use: .preview)
            }
            TextField(texts.branch, text: $branch, prompt: Text(texts.branchPrompt))
            if !page.enabled {
                Heading(title: texts.protectionOff, hint: texts.protectionOffHint)
            } else if let folderError, folderUse == .preview {
                errorText(folderError)
            } else if let previewError {
                errorText(previewError)
            } else if readingPreview {
                ProgressView().controlSize(.small)
            } else if let evidence,
                let result = try? GitRulesCore.preview(
                    in: shownDocument, operation, branch: branch, repository: previewRepository?.key,
                    evidence: evidence)
            {
                Heading(title: result.title, hint: result.reason)
                if operation != .push && evidence == .projectRule {
                    Button(texts.removeProjectRule, role: .destructive) { confirmsLegacyRemoval = true }
                }
            } else {
                Footnote(operation.words.previewPrompt)
            }
        }
    }

    private func repositoryButton(_ repository: GitProtectionRepository?, use: FolderUse) -> some View {
        Button(repository?.folder.lastPathComponent ?? texts.chooseFolder) {
            folderUse = use
            choosingFolder = true
        }
        .help(repository?.folder.path ?? "Choose a folder in a Git repository")
        .disabled(readingFolder)
    }

    private func errorText(_ error: String) -> some View {
        Text(error).font(.caption).foregroundStyle(.red)
    }

    private func acceptFolder(_ selection: Result<URL, Error>) {
        switch selection {
        case .success(let folder):
            folderError = nil
            readingFolder = true
            let purpose = folderUse
            Task {
                let result = await Task.detached(priority: .userInitiated) {
                    Result { try GitProtectionRepository(folder: folder) }
                }.value
                readingFolder = false
                switch result {
                case .success(let repository):
                    if purpose == .rules { rulesRepository = repository }
                    previewRepository = repository
                case .failure(let error): folderError = error.localizedDescription
                }
            }
        case .failure(let error):
            if (error as NSError).code != NSUserCancelledError { folderError = error.localizedDescription }
        }
    }

    private func readPreview(_ request: PreviewRequest) async {
        evidence = nil
        previewError = nil
        readingPreview = false
        guard let repository = request.repository, !request.branch.isEmpty else { return }
        readingPreview = true
        do {
            try await Task.sleep(for: .seconds(GitRulesCore.previewPause))
        } catch { return }
        let worker = Task.detached(priority: .userInitiated) {
            try GitDeletionPreview.read(in: repository.folder, branch: request.branch)
        }
        let result = await withTaskCancellationHandler {
            await worker.result
        } onCancel: {
            worker.cancel()
        }
        guard !Task.isCancelled else { return }
        readingPreview = false
        switch result {
        case .success(let value): evidence = value
        case .failure(let error): previewError = error.localizedDescription
        }
    }

    private func removeLegacyRule() {
        guard let repository = previewRepository else { return }
        let request = previewRequest
        Task {
            let result = await Task.detached(priority: .userInitiated) {
                Result {
                    try GitDeletionPreview.setProjectRule(
                        in: repository.folder, branch: request.branch, protected: false)
                }
            }.value
            guard previewRequest == request else { return }
            switch result {
            case .success(let value): evidence = value
            case .failure(let error): previewError = error.localizedDescription
            }
        }
    }

    private func loadRules() {
        do {
            let read = try GitRulesFile.read(settingsPath())
            _ = try GitRulesCore.page(in: read, operation, scope)
            document = read
            settingsError = nil
        } catch {
            settingsError = texts.couldNotRead + error.localizedDescription
        }
    }

    private func settingsPath() throws -> URL {
        guard let rulesURL else { throw SettingsError.missingDirectory }
        return rulesURL
    }

    private func change(_ change: GitRulesCore.Change) throws {
        guard let document else { throw SettingsError.missingDirectory }
        let changed = try GitRulesCore.changed(document, change)
        try GitRulesFile.write(changed, to: settingsPath())
        self.document = changed
        settingsError = nil
    }

    private func setEnabled(_ value: Bool) {
        guard document != nil else { return }
        do { try change(.enabled(value)) } catch {
            settingsError = texts.couldNotChange + error.localizedDescription
        }
    }

    private func openEditor(_ rule: GitRulesCore.Page.Rule? = nil, at index: Int? = nil) {
        let name = oneRepository ? rulesRepository?.folder.lastPathComponent : nil
        editor = GitRulesCore.editor(operation, scope, repository: name, level: rule?.level).map {
            EditorSelection(operation: operation, scope: scope, editor: $0, rule: rule, index: index)
        }
    }

    private func edit(_ selection: EditorSelection, _ edit: GitRuleEdit) throws {
        let (operation, scope) = (selection.operation, selection.scope)
        switch (edit, selection.index) {
        case (.save(let patterns, let level), let index):
            try change(.save(operation, scope, index: index, patterns: patterns, level))
        case (.move(let earlier), let index?):
            try change(.move(operation, scope, index: index, earlier: earlier))
        case (.remove, let index?):
            try change(.remove(operation, scope, index: index))
        case (.move, nil), (.remove, nil):
            break
        }
    }

    private enum SettingsError: LocalizedError {
        case missingDirectory
        var errorDescription: String? { "Agent Watch could not locate its Application Support folder." }
    }
}
