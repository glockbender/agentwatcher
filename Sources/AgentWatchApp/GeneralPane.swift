import AgentWatchCore
import AppKit
import SwiftUI

struct GeneralPane: View {
    @ObservedObject var model: SettingsModel

    var body: some View {
        Form {
            LoginStartSection(login: model.loginStart)
            Section {
                Toggle(SettingsWords.general.showWidget, isOn: showsWidget)
                    .help("Showing the widget also flashes it, so it is easy to find")
                Toggle(SettingsWords.general.lockPosition, isOn: locksPosition)
                    .help(SettingsWords.general.lockPositionHelp)
                Toggle(SettingsWords.general.lockSize, isOn: locksSize)
                    .help(SettingsWords.general.lockSizeHelp)
            } header: {
                Text(SettingsWords.general.widget)
            } footer: {
                SectionButtons {
                    Button(SettingsWords.general.resetPosition) { model.resetWidgetPosition() }
                    Button(SettingsWords.general.resetSize) { model.resetWidgetSize() }
                }
            }
            Section {
                LabeledContent(SettingsWords.current.shortcut.row) {
                    HStack {
                        ShortcutField(model: model, revision: model.revision)
                            .frame(width: 168, height: 24)
                        Button(SettingsWords.current.shortcut.clear) { model.clearShortcut() }
                            .disabled(model.settings.toggleShortcut == nil)
                    }
                }
            } header: {
                Text(SettingsWords.current.shortcut.title)
            } footer: {
                Footnote(
                    AgentWatchPaths.isDevelopmentBuild
                        ? "Global shortcuts are disabled in Agent Watch Dev." : model.shortcutStatus)
            }
            .disabled(AgentWatchPaths.isDevelopmentBuild)
            Section {
                Toggle(SettingsWords.general.showHeadlessRuns, isOn: showsHeadlessRuns)
            } header: {
                Text(SettingsWords.general.headlessRuns)
            } footer: {
                Footnote(SettingsWords.general.headlessRunsFootnote)
            }
            Section(SettingsWords.general.closedSessions) {
                Picker(SettingsWords.general.closedSessions, selection: retention) {
                    ForEach(WidgetSettingsStore.offeredClosedSessionRetentions, id: \.seconds) { retention in
                        Text(SettingsWords.retentionTitle(retention)).tag(retention.seconds)
                    }
                }
            }
            Section {
                Picker(SettingsWords.general.readTranscripts, selection: transcripts) {
                    ForEach(WidgetSettingsStore.offeredTranscriptPollIntervals, id: \.self) { interval in
                        Text(SettingsWords.transcriptIntervalTitle(interval)).tag(interval)
                    }
                }
            } header: {
                Text(SettingsWords.general.transcripts)
            } footer: {
                Footnote(model.transcriptSummary)
            }
            Section(SettingsWords.general.updates) {
                LabeledContent(SettingsWords.general.version) {
                    HStack {
                        Text(model.version ?? SettingsWords.general.developmentBuild)
                        Button(SettingsWords.general.checkNow) { model.checkForUpdates() }
                    }
                }
                Toggle(SettingsWords.general.checkAutomatically, isOn: checksOnLaunch)
            }
            .disabled(AgentWatchPaths.isDevelopmentBuild)
        }
    }

    private var checksOnLaunch: Binding<Bool> {
        Binding(
            get: { model.checksForUpdatesOnLaunch },
            set: { model.checksForUpdatesOnLaunch = $0 }
        )
    }

    private var showsWidget: Binding<Bool> {
        Binding(
            get: { model.isWidgetVisible },
            set: { model.isWidgetVisible = $0 }
        )
    }

    private var showsHeadlessRuns: Binding<Bool> {
        Binding(
            get: { model.settings.showsHeadlessRuns },
            set: { on in model.update { model.settings.setShowsHeadlessRuns(on) } }
        )
    }

    private var locksPosition: Binding<Bool> {
        Binding(
            get: { model.settings.locksPosition },
            set: { on in model.update { model.settings.setLocksPosition(on) } }
        )
    }

    private var locksSize: Binding<Bool> {
        Binding(
            get: { model.settings.locksSize },
            set: { on in model.update { model.settings.setLocksSize(on) } }
        )
    }

    private var retention: Binding<TimeInterval> {
        Binding(
            get: { model.settings.closedSessionRetention.seconds },
            set: { seconds in
                model.update { model.settings.setClosedSessionRetention(ClosedSessionRetention(seconds: seconds)) }
            }
        )
    }

    private var transcripts: Binding<TimeInterval?> {
        Binding(
            get: { model.settings.transcriptPollInterval },
            set: { interval in model.update { model.settings.setTranscriptPollInterval(interval) } }
        )
    }
}

/// Starting at login, which the menu offers too. Its own view, because macOS keeps the answer and
/// the settings' stores never hear of a change.
private struct LoginStartSection: View {
    @ObservedObject var login: LoginStart

    var body: some View {
        Section {
            Toggle(SettingsWords.general.startAtLogin, isOn: Binding(get: { login.isOn }, set: { login.set($0) }))
                .disabled(!login.canChange)
        } footer: {
            if let refusal = login.refusal {
                Footnote(refusal)
            } else if let problem = login.problem {
                SectionButtons(note: problem) {
                    Button("Open Login Items…") { login.openSystemSettings() }
                }
            }
        }
    }
}

/// The recorder: a button that takes the next key press, which only an AppKit control can do.
struct ShortcutField: NSViewRepresentable {
    let model: SettingsModel
    let revision: Int

    func makeNSView(context: Context) -> ShortcutRecorderButton {
        let recorder = ShortcutRecorderButton(title: SettingsWords.current.shortcut.empty, target: nil, action: nil)
        recorder.bezelStyle = .rounded
        recorder.toolTip = shortcutAcceptedKeys
        recorder.target = context.coordinator
        recorder.action = #selector(Coordinator.start)
        recorder.onRecording = { [weak model] recording in
            model?.shortcutRecorded(recording)
        }
        model.shortcutRecorder = recorder
        return recorder
    }

    func updateNSView(_ recorder: ShortcutRecorderButton, context: Context) {
        recorder.title =
            recorder.isRecording
            ? SettingsWords.current.shortcut.recording
            : (model.settings.toggleShortcut?.displayed ?? SettingsWords.current.shortcut.empty)
    }

    func makeCoordinator() -> Coordinator {
        Coordinator(model: model)
    }

    @MainActor
    final class Coordinator: NSObject {
        let model: SettingsModel

        init(model: SettingsModel) {
            self.model = model
        }

        @objc func start() {
            model.startRecordingShortcut()
        }
    }
}
