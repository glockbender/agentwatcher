import AgentWatchCore
import AppKit
import SwiftUI

struct AppearancePane: View {
    @ObservedObject var model: SettingsModel

    var body: some View {
        let _ = model.revision
        let themes = model.themes
        let words = SettingsWords.appearance
        Form {
            Section {
                SampleRowsPreview(
                    look: themes.look, dark: themes.isDark, layout: model.layout, samples: SampleRowsPreview.phases,
                    watchesResources: model.watchesResources
                )
                .frame(height: SampleRowsPreview.phasesHeight)
                .listRowInsets(EdgeInsets())
                Picker(words.theme, selection: theme) {
                    ForEach(themes.themes, id: \.name) { theme in
                        Text(theme.name).tag(theme.name)
                    }
                }
                Picker(words.mode, selection: mode) {
                    ForEach(ThemeMode.allCases, id: \.self) { mode in
                        Text(mode.name).tag(mode)
                    }
                }
                .pickerStyle(.segmented)
                PageLink(title: SettingsWords.title(of: .theme), detail: themes.theme.name) { model.go(.theme) }
                PageLink(title: SettingsWords.title(of: .themes), detail: "\(themes.customThemes.count)") {
                    model.go(.themes)
                }
            } header: {
                Text(words.theme)
            } footer: {
                SectionButtons(note: themeNote) {
                    Button(words.import) { model.importTheme() }
                    Button(words.export) { model.export(themes.theme) }
                    Button(words.newTheme) { model.newTheme() }
                }
            }
            Section(words.widget) {
                Picker(words.size, selection: scale) {
                    ForEach(WidgetSettingsStore.offeredScales, id: \.self) { scale in
                        Text(SettingsWords.scaleTitle(scale)).tag(scale)
                    }
                }
            }
        }
    }

    private var themeNote: String {
        ThemeEditorRules.notes(
            problem: model.themeProblem, unreadable: model.themes.problems, inUseName: model.themes.theme.name
        ).themes
    }

    private var theme: Binding<String> {
        Binding(
            get: { model.themes.theme.name },
            set: { name in
                guard let theme = model.themes.themes.first(where: { $0.name == name }) else { return }
                model.update { model.themes.select(theme) }
            }
        )
    }

    private var mode: Binding<ThemeMode> {
        Binding(
            get: { model.themes.mode },
            set: { mode in model.update { model.themes.select(mode) } }
        )
    }

    private var scale: Binding<CGFloat> {
        Binding(
            get: {
                WidgetSettingsStore.offeredScales.min {
                    abs($0 - model.settings.scale) < abs($1 - model.settings.scale)
                } ?? 1
            },
            set: { value in model.update { model.settings.setScale(value) } }
        )
    }
}
