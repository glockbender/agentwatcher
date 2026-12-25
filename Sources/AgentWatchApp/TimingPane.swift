import SwiftUI

/// The theme's timing: how long things take and how far they fade, in the groups the theme file
/// keeps them in. Opened from the theme editor; every change goes into the theme in use.
struct TimingPane: View {
    @ObservedObject var model: SettingsModel

    var body: some View {
        let _ = model.revision
        let words = SettingsWords.timing
        Form {
            ThemeTimingSection(
                title: words.widget, hint: words.widgetHint,
                fields: WidgetTheme.Timing.Widget.fields, group: \.widget, model: model)
            ThemeTimingSection(
                title: words.iconHeading, hint: words.iconHint,
                fields: WidgetTheme.Timing.MenuBar.fields, group: \.menuBar, model: model)
            Section {
                PageLink(
                    title: SettingsWords.title(of: .waitingBeacon), detail: SettingsWords.waitingBeacon.sizeAndPosition
                ) { model.go(.waitingBeacon) }
            }
            Section {
            } footer: {
                SectionButtons(note: model.themeProblem) {
                    Button(words.restore) { model.changeTheme { $0.timing = WidgetTheme.standard.timing } }
                }
            }
        }
    }

}

struct WaitingBeaconPane: View {
    @ObservedObject var model: SettingsModel

    var body: some View {
        Form {
            Section {
                Toggle(
                    SettingsWords.waitingBeacon.showWaitingBeacon,
                    isOn: Binding(
                        get: { model.settings.showsFullScreenDot },
                        set: { on in model.update { model.settings.setShowsFullScreenDot(on) } }))
                Picker(
                    SettingsWords.waitingBeacon.showIn,
                    selection: Binding(
                        get: { model.settings.waitingBeaconScope },
                        set: { scope in model.update { model.settings.setWaitingBeaconScope(scope) } }
                    )
                ) {
                    Text(SettingsWords.scopeTitle(.fullScreenOnly)).tag(WaitingBeaconScope.fullScreenOnly)
                    Text(SettingsWords.scopeTitle(.allModes)).tag(WaitingBeaconScope.allModes)
                }
            } footer: {
                Footnote(SettingsWords.waitingBeacon.footnote)
            }
            ThemeTimingSection(
                title: SettingsWords.waitingBeacon.sizeAndPosition, hint: SettingsWords.waitingBeacon.sizeHint,
                fields: WidgetTheme.Timing.Dot.fields, group: \.dot, model: model
            ) {
                Picker(SettingsWords.waitingBeacon.corner, selection: corner) {
                    Text(SettingsWords.cornerTitle(onTheRight: false)).tag(false)
                    Text(SettingsWords.cornerTitle(onTheRight: true)).tag(true)
                }
            }
            if let problem = model.themeProblem {
                Text(problem).foregroundStyle(.secondary)
            }
        }
    }

    private var corner: Binding<Bool> {
        Binding(
            get: { model.themes.theme.timing.clamped.dot.isOnTheRight },
            set: { right in model.changeTheme { $0.timing.dot.corner = ThemeEditorRules.corner(onTheRight: right) } }
        )
    }
}

private struct ThemeTimingSection<Group, Extra: View>: View {
    let title: String
    let hint: String
    let fields: [WidgetTheme.Timing.Field<Group>]
    let group: WritableKeyPath<WidgetTheme.Timing, Group>
    @ObservedObject var model: SettingsModel
    @ViewBuilder var extra: Extra

    var body: some View {
        // Asked once for the section: the core holds a number to its range, and every slider reads it.
        let shown = model.themes.theme.timing.clamped[keyPath: group]
        Section {
            extra
            ForEach(fields.indices, id: \.self) { index in
                let field = fields[index]
                let unit = ThemeEditorRules.unit(of: field)
                LabeledContent(field.title) {
                    CycleSlider(
                        value: binding(field, in: shown), range: field.range, unit: unit.suffix, decimals: unit.decimals
                    )
                    .help(field.title)
                }
            }
        } header: {
            Heading(title: title, hint: hint)
        }
    }

    private func binding(_ field: WidgetTheme.Timing.Field<Group>, in shown: Group) -> Binding<Double> {
        Binding(
            get: { shown[keyPath: field.path] },
            set: { value in
                model.changeTheme {
                    $0.timing[keyPath: group][keyPath: field.path] =
                        ThemeEditorRules.unit(of: field).whole ? value.rounded() : value
                }
            }
        )
    }
}

extension ThemeTimingSection where Extra == EmptyView {
    init(
        title: String, hint: String, fields: [WidgetTheme.Timing.Field<Group>],
        group: WritableKeyPath<WidgetTheme.Timing, Group>, model: SettingsModel
    ) {
        self.init(title: title, hint: hint, fields: fields, group: group, model: model) { EmptyView() }
    }
}
