import AgentWatchCoreBridge
import SwiftUI

/// What a rule's editor asks of the page.
enum GitRuleEdit {
    case save(patterns: String, GitRulesCore.Level)
    case move(earlier: Bool)
    case remove
}

struct GitProtectionRuleEditor: View {
    let editor: GitRulesCore.Editor
    /// The rule edited, `nil` for a new one.
    let rule: GitRulesCore.Page.Rule?
    let change: (GitRuleEdit) throws -> Void
    @Environment(\.dismiss) private var dismiss
    @State private var patterns = ""
    @State private var level = GitRulesCore.Level.click
    @State private var errorMessage: String?
    @State private var confirmsRemoval = false

    private let texts = GitRulesCore.texts

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            VStack(alignment: .leading, spacing: 4) {
                Text(editor.title).font(.headline)
                Text(editor.place).foregroundStyle(.secondary)
            }
            Grid(alignment: .leading, horizontalSpacing: 12, verticalSpacing: 8) {
                GridRow {
                    Text(texts.patternLabel)
                    TextField(texts.patternLabel, text: $patterns, prompt: Text(texts.patternPrompt)).labelsHidden()
                }
                GridRow {
                    Text(texts.actionLabel)
                    LevelPicker(levels: editor.levels, level: $level).labelsHidden()
                }
            }
            Text(texts.patternNote).font(.caption).foregroundStyle(.secondary)
            if let errorMessage { Text(errorMessage).font(.caption).foregroundStyle(.red) }
            if let rule {
                HStack {
                    Button(texts.moveEarlier) { submit(.move(earlier: true)) }.disabled(!rule.canMoveEarlier)
                    Button(texts.moveLater) { submit(.move(earlier: false)) }.disabled(!rule.canMoveLater)
                    Spacer()
                    Button(texts.removeRuleAsk, role: .destructive) { confirmsRemoval = true }
                }
            }
            HStack {
                Spacer()
                Button(texts.cancel, role: .cancel) { dismiss() }.keyboardShortcut(.cancelAction)
                Button(editor.save) { submit(.save(patterns: patterns, level)) }
                    .keyboardShortcut(.defaultAction)
                    .disabled(!GitRulesCore.hasPatterns(patterns))
            }
        }
        .padding(20)
        .frame(width: 420)
        .onAppear {
            patterns = rule?.patterns ?? ""
            level = editor.level
        }
        .alert(texts.removeRuleQuestion, isPresented: $confirmsRemoval) {
            Button(texts.cancel, role: .cancel) {}.keyboardShortcut(.defaultAction)
            Button(texts.removeRule, role: .destructive) { submit(.remove) }
        }
    }

    private func submit(_ edit: GitRuleEdit) {
        do {
            try change(edit)
            dismiss()
        } catch {
            errorMessage = texts.couldNotSaveRule + error.localizedDescription
        }
    }
}

struct GitProtectionDefaultEditor: View {
    let rule: GitRulesCore.DefaultRule
    let operation: GitRulesCore.Operation
    let currentLevel: GitRulesCore.Level
    let editor: GitRulesCore.DefaultEditor
    let save: (GitRulesCore.Level) throws -> Void
    @Environment(\.dismiss) private var dismiss
    @State private var level: GitRulesCore.Level
    @State private var confirmsChange = false
    @State private var errorMessage: String?

    private let texts = GitRulesCore.texts

    init(
        rule: GitRulesCore.DefaultRule, operation: GitRulesCore.Operation, currentLevel: GitRulesCore.Level,
        save: @escaping (GitRulesCore.Level) throws -> Void
    ) {
        self.rule = rule
        self.operation = operation
        self.currentLevel = currentLevel
        self.save = save
        editor = GitRulesCore.defaultEditor(rule, operation)
        _level = State(initialValue: currentLevel)
    }

    var body: some View {
        let question = GitRulesCore.defaultQuestion(rule, operation, from: currentLevel, to: level)
        VStack(alignment: .leading, spacing: 14) {
            VStack(alignment: .leading, spacing: 4) {
                Text(editor.title).font(.headline)
                Text(editor.place).foregroundStyle(.secondary)
            }
            LevelPicker(levels: editor.levels, level: $level)
            if let errorMessage { Text(errorMessage).font(.caption).foregroundStyle(.red) }
            HStack {
                Button(texts.originalDefault) { level = editor.original }.disabled(level == editor.original)
                Spacer()
                Button(texts.cancel, role: .cancel) { dismiss() }.keyboardShortcut(.cancelAction)
                Button(texts.saveDefault) { confirmsChange = true }
                    .keyboardShortcut(.defaultAction)
                    .disabled(level == currentLevel)
            }
        }
        .padding(20)
        .frame(width: 460)
        .alert(question.question, isPresented: $confirmsChange) {
            Button(texts.cancel, role: .cancel) {}.keyboardShortcut(.defaultAction)
            Button(texts.changeRule, role: question.weakens ? .destructive : nil) {
                do {
                    try save(level)
                    dismiss()
                } catch {
                    errorMessage = texts.couldNotSaveRule + error.localizedDescription
                }
            }
        } message: {
            Text(question.message)
        }
    }
}

private struct LevelPicker: View {
    let levels: [GitRulesCore.Choice]
    @Binding var level: GitRulesCore.Level

    var body: some View {
        Picker(GitRulesCore.texts.actionLabel, selection: $level) {
            ForEach(levels, id: \.self) { Text($0.title).tag($0.level) }
        }
    }
}
