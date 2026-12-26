import AgentWatchCore
import AgentWatchCoreBridge
import AppKit
import SwiftUI

/// Everything Agent Watch has written into other programs, and the presses that change it.
///
/// Mostly text, and that is the point rather than a shortcut. This app edits files that belong
/// to other programs, and a person is entitled to see which file, what is in it, and what is
/// left for them to do — before pressing anything, and without opening a terminal.
struct ToolingPane: View {
    @ObservedObject var tooling: ToolingModel

    var body: some View {
        // One container, so the page is opened once per visit: a modifier on a `Group` would
        // reach each branch, and moving between the guide and the overview would count as a
        // new visit and drop the error the person came back to read.
        VStack(spacing: 0) {
            if let journey = tooling.journey {
                SetupGuide(tooling: tooling, journey: journey)
            } else {
                ToolingOverview(tooling: tooling)
            }
        }
        .onAppear { tooling.pageOpened() }
    }
}

/// A section per agent, a row per integration.
private struct ToolingOverview: View {
    @ObservedObject var tooling: ToolingModel

    var body: some View {
        let reading = tooling.reading
        let sections = tooling.sections
        Form {
            Section {
                LabeledContent(SetupGuideCore.words.overviewTitle) {
                    Button(SetupGuideCore.words.overviewButton) { tooling.startSetup() }
                }
            } footer: {
                Footnote(SetupGuideCore.words.overviewFootnote)
            }
            ForEach(Array(sections.enumerated()), id: \.offset) { index, section in
                Section {
                    ForEach(Array(section.rows.enumerated()), id: \.offset) { _, row in
                        ToolingRow(row: row, press: tooling.press)
                    }
                    if AgentSource.allCases.indices.contains(index) {
                        ProgramChoiceRow(tooling: tooling, source: AgentSource.allCases[index])
                    }
                } header: {
                    if AgentSource.allCases.indices.contains(index) {
                        Heading(
                            title: section.title,
                            hint: ToolingRules.agentInstallationText(
                                reading.programs[AgentSource.allCases[index]]?.used))
                    } else {
                        Text(section.title)
                    }
                }
            }
            if let sender = ToolingRules.senderNote(
                senderPath: reading.senderPath, isTiedToThisBuild: reading.senderIsTiedToThisBuild)
            {
                Section {
                    ToolingRow(row: sender, press: tooling.press)
                }
            }
            if let error = reading.lastError {
                Section {
                    Text(error).foregroundStyle(.red).textSelection(.enabled)
                }
            }
        }
    }
}

/// Which program of the agent the app starts, where there is more than one (ADR-0074).
private struct ProgramChoiceRow: View {
    @ObservedObject var tooling: ToolingModel
    let source: AgentSource

    var body: some View {
        if let choice = tooling.reading.programs[source], !choice.options.isEmpty {
            VStack(alignment: .leading, spacing: 4) {
                Picker(
                    selection: Binding(
                        get: { choice.selected ?? "" }, set: { tooling.chooseProgram($0, for: source) })
                ) {
                    ForEach(choice.options, id: \.stored) { Text($0.title).tag($0.stored) }
                } label: {
                    Heading(title: choice.title, hint: choice.hint)
                }
                if let note = choice.note {
                    Text(note).font(.caption).foregroundStyle(.secondary)
                }
            }
        }
    }
}

/// One integration: what it is, where it stands, the file, what is left to do, and its buttons.
private struct ToolingRow: View {
    let row: ToolingReportRow
    let press: (ToolingPress) -> Void

    var body: some View {
        HStack(alignment: .top, spacing: 16) {
            VStack(alignment: .leading, spacing: 3) {
                Text(row.title).fontWeight(.semibold)
                Text(row.state).foregroundStyle(.secondary)
                ForEach(row.details, id: \.self) { detail in
                    Text(detail)
                        .font(.system(size: 10, design: .monospaced))
                        .foregroundStyle(.secondary)
                }
                // The one thing on the row addressed to the person rather than describing the
                // disk, so it is the one thing that is not grey.
                if let nextStep = row.nextStep {
                    Text(nextStep)
                }
            }
            // Selectable, so a path can be copied out of here instead of retyped. It is the only
            // reason a person would reach for a terminal after reading this page.
            .textSelection(.enabled)
            .frame(maxWidth: .infinity, alignment: .leading)
            // Beside the text rather than under it: a row is one thing, and a press below its
            // own explanation reads as belonging to the row after it.
            if !row.actions.isEmpty {
                VStack(alignment: .trailing, spacing: 6) {
                    ForEach(row.actions, id: \.press) { action in
                        Button(action.title) { press(action.press) }
                            .disabled(!action.isEnabled)
                            .help(action.hint ?? "")
                    }
                }
                .fixedSize()
            }
        }
        .padding(.vertical, 2)
    }
}

/// The guided way through the same facts and presses: choose an agent, connect it, see its
/// first signal. Its buttons stay at the bottom of the page whatever the step's length.
private struct SetupGuide: View {
    @ObservedObject var tooling: ToolingModel
    let journey: SetupJourney
    private let words = SetupGuideCore.words

    var body: some View {
        let reading = tooling.reading
        VStack(spacing: 0) {
            Form {
                Section {
                    VStack(alignment: .leading, spacing: 8) {
                        Text(words.title).font(.title2).fontWeight(.semibold)
                        Text(words.text).foregroundStyle(.secondary)
                        SetupSteps(step: journey.step)
                    }
                    .padding(.vertical, 4)
                } header: {
                    Text(words.heading)
                }
                switch journey.step {
                case .choose:
                    ForEach(AgentSource.allCases, id: \.self) { source in
                        choice(source, reading)
                    }
                case .connect:
                    if let source = journey.source {
                        connection(source, reading)
                    }
                case .verify, .ready:
                    if let source = journey.source {
                        verification(source, ready: journey.step == .ready, reading)
                    }
                }
                if let error = reading.lastError {
                    Section {
                        Text(error).foregroundStyle(.red).textSelection(.enabled)
                    }
                }
            }
            Divider()
            HStack {
                if journey.step != .choose {
                    Button(words.back) { tooling.back() }
                }
                Spacer()
                Button(words.finishTitle(journey.step)) { tooling.finishSetup() }
                if journey.step == .connect {
                    Button(words.continueTitle) { tooling.continueToVerification() }
                        .disabled(!tooling.canContinue)
                        .keyboardShortcut(.defaultAction)
                }
            }
            .padding(.horizontal, 20)
            .padding(.vertical, 12)
        }
    }

    private func choice(_ source: AgentSource, _ reading: ToolingFacts) -> some View {
        let name = AgentIcon.name(for: source)
        return Section {
            HStack(spacing: 10) {
                Image(nsImage: AgentIcon.image(for: source, size: NSSize(width: 28, height: 28)))
                Text(name).font(.title3).fontWeight(.semibold)
            }
            VStack(alignment: .leading, spacing: 3) {
                Text(ToolingRules.agentInstallationText(reading.programs[source]?.used))
                if let path = reading.programs[source]?.used {
                    Text(path).font(.caption).foregroundStyle(.secondary).textSelection(.enabled)
                }
            }
            LabeledContent(ToolingRules.setupConnectionText(reading.hookState(source))) {
                Button(words.chooseTitle(source)) { tooling.choose(source) }
            }
        }
    }

    @ViewBuilder
    private func connection(_ source: AgentSource, _ reading: ToolingFacts) -> some View {
        if let said = SetupGuideCore.connecting(
            source, state: reading.hookState(source), path: reading.hooksPath(source))
        {
            Section {
                Text(words.hooksExplained)
                LabeledContent {
                    if let button = said.button {
                        Button(button) { tooling.connect() }
                    }
                } label: {
                    VStack(alignment: .leading, spacing: 3) {
                        Text(said.connection)
                        Text(said.writes)
                            .font(.caption).foregroundStyle(.secondary).textSelection(.enabled)
                    }
                }
                if let nextStep = said.nextStep {
                    Text(nextStep)
                }
            } header: {
                Text(said.heading)
            }
        }
    }

    @ViewBuilder
    private func verification(_ source: AgentSource, ready: Bool, _ reading: ToolingFacts) -> some View {
        if let said = SetupGuideCore.trying(
            source, state: reading.hookState(source), ready: ready, trust: tooling.guideTrust?.rawValue,
            shortcut: reading.widgetShortcut)
        {
            Section {
                if let canPress = said.trustButton {
                    LabeledContent(CodexTrustCore.words.hint) {
                        Button(CodexTrustCore.words.title) { tooling.trustFromGuide() }
                            .disabled(!canPress)
                    }
                }
                Text(said.whatToDo)
                Text(said.signal).foregroundStyle(.secondary)
                if let problem = said.problem {
                    Text(problem)
                }
            } header: {
                Text(said.heading)
            }
            Section(words.readTheWidget) {
                Text(said.widget)
            }
        }
    }
}

/// Where the guide is: three steps, the current one in the accent colour.
private struct SetupSteps: View {
    let step: SetupJourney.Step

    var body: some View {
        HStack(spacing: 28) {
            ForEach(Array(SetupGuideCore.words.stepTitles.enumerated()), id: \.offset) { index, title in
                let active = index == SetupGuideCore.words.stepIndex(step)
                Text(title)
                    .fontWeight(active ? .bold : .regular)
                    .foregroundStyle(active ? Color.accentColor : Color.secondary)
            }
        }
    }
}

// MARK: - Diagnostics

struct DiagnosticsPane: View {
    @ObservedObject var model: SettingsModel
    private let words = EventLogCore.words

    var body: some View {
        let _ = model.revision
        Form {
            Section {
                LabeledContent(words.rowTitle) {
                    Button(model.isEventLogVisible ? words.hide : words.show) { model.toggleEventLog() }
                }
            } footer: {
                Footnote(words.rowFootnote)
            }
        }
    }
}
