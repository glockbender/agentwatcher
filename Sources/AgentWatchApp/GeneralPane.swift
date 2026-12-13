import AgentWatchCore
import AppKit
import SwiftUI

struct GeneralPane: View {
    @ObservedObject var model: SettingsModel

    var body: some View {
        Form {
            Section {
                Toggle(SettingsWords.general.showWidget, isOn: showsWidget)
                    .help("Showing the widget also flashes it, so it is easy to find")
                Toggle(SettingsWords.general.lockPosition, isOn: locksPosition)
                    .help(SettingsWords.general.lockPositionHelp)
                Toggle(SettingsWords.general.lockSize, isOn: locksSize)
                    .help(SettingsWords.general.lockSizeHelp)
            } header: {
                Text("Widget")
            } footer: {
                SectionButtons {
                    Button(SettingsWords.general.resetPosition) { model.resetWidgetPosition() }
                    Button(SettingsWords.general.resetSize) { model.resetWidgetSize() }
                }
            }
            Section {
                LabeledContent("Show and hide widget") {
                    HStack {
                        ShortcutField(model: model, revision: model.revision)
                            .frame(width: 168, height: 24)
                        Button(shortcutClearTitle) { model.clearShortcut() }
                            .disabled(model.settings.toggleShortcut == nil)
                    }
                }
            } header: {
                Text(shortcutSectionTitle)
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
                        Text(retention.settingsTitle).tag(retention.seconds)
                    }
                }
            }
            Section {
                Picker(SettingsWords.general.readTranscripts, selection: transcripts) {
                    ForEach(WidgetSettingsStore.offeredTranscriptPollIntervals, id: \.self) { interval in
                        Text(transcriptIntervalTitle(interval: interval)).tag(interval)
                    }
                }
            } header: {
                Text(SettingsWords.general.transcripts)
            } footer: {
                Footnote(model.transcriptSummary)
            }
            Section("Updates") {
                LabeledContent("Version") {
                    HStack {
                        Text(model.version ?? "Development build")
                        Button("Check Now") { model.checkForUpdates() }
                    }
                }
                Toggle("Check for updates automatically", isOn: checksOnLaunch)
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

/// The recorder: a button that takes the next key press, which only an AppKit control can do.
struct ShortcutField: NSViewRepresentable {
    let model: SettingsModel
    let revision: Int

    func makeNSView(context: Context) -> ShortcutRecorderButton {
        let recorder = ShortcutRecorderButton(title: shortcutEmptyButton, target: nil, action: nil)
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
            ? shortcutRecordingButton
            : (model.settings.toggleShortcut?.displayed ?? shortcutEmptyButton)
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

extension ClosedSessionRetention {
    var settingsTitle: String {
        switch self {
        case .manual:
            "Keep until dismissed"
        case let .after(seconds):
            seconds < 120
                ? "Remove after \(Int(seconds)) seconds"
                : "Remove after \(Int(seconds / 60)) minutes"
        }
    }
}
