import AgentWatchCore
import AgentWatchCoreBridge
import AppKit
import SwiftUI

// MARK: - The editor

/// Every setting a theme holds, with the real views it draws beside them.
///
/// It edits the theme in use, so the widget, the menu bar and the menu show each change as it
/// is made. The built-in theme is copied on the first change (`ThemeStore.editable`).
struct ThemeEditorPane: View {
    @ObservedObject var model: SettingsModel

    var body: some View {
        let _ = model.revision
        let look = model.editedLook
        Form {
            ThemeNameSection(model: model)
            Section {
                SampleRowsPreview(
                    look: look, dark: model.editedLookIsDark, layout: model.layout, samples: SampleRowsPreview.phases,
                    watchesResources: model.watchesResources
                )
                .frame(height: SampleRowsPreview.phasesHeight)
                .listRowInsets(EdgeInsets())
                ColorPicker(
                    SettingsWords.theme.background,
                    selection: colour(look.widgetBackground.color) { $0.setBackground($1) })
                Picker(SettingsWords.theme.material, selection: material) {
                    ForEach(WidgetMaterial.allCases, id: \.self) { material in
                        Text(
                            material.needsLiquidGlass && !WidgetMaterial.systemHasLiquidGlass
                                ? "\(material.name) (macOS 26)" : material.name
                        )
                        .tag(material)
                    }
                }
                Slider(value: opacity, in: WidgetTheme.ranges.opacity) {
                    Text(SettingsWords.theme.opacity)
                } minimumValueLabel: {
                    Image(systemName: "circle.dotted")
                } maximumValueLabel: {
                    Image(systemName: "circle.fill")
                }
                .help(ThemeEditorRules.opacityText(Double(look.widgetOpacity)))
                .disabled(!ThemeEditorRules.material(look.widgetMaterial).opacityApplies)
            } header: {
                Text(SettingsWords.theme.widget)
            } footer: {
                Footnote(ThemeEditorRules.material(look.widgetMaterial).note)
            }
            LampsSection(model: model, look: look)
            StatesSection(model: model, look: look)
            SphereSection(model: model, look: look)
            MenuSection(model: model, look: look)
            Section(SettingsWords.theme.otherColours) {
                ForEach(WidgetTheme.Role.allCases, id: \.self) { role in
                    ColorPicker(role.name, selection: colour(look.color(role)) { $0.setColor($1, for: role) })
                }
            }
            Section {
                PageLink(title: SettingsWords.title(of: .timing), detail: SettingsWords.theme.timingDetail) {
                    model.go(.timing)
                }
            } footer: {
                Footnote(SettingsWords.theme.timingNote)
            }
        }
    }

    private func colour(_ current: NSColor, _ write: @escaping (inout WidgetTheme.Look, NSColor) -> Void)
        -> Binding<Color>
    {
        Binding(
            get: { Color(nsColor: current) },
            set: { chosen in model.editTheme { write(&$0, NSColor(chosen)) } }
        )
    }

    private var material: Binding<WidgetMaterial> {
        Binding(
            get: { model.editedLook.widgetMaterial },
            set: { material in model.editTheme { $0.widgetMaterial = material } }
        )
    }

    private var opacity: Binding<Double> {
        Binding(
            get: { Double(model.editedLook.widgetOpacity) },
            set: { value in model.editTheme { $0.widgetOpacity = CGFloat(value) } }
        )
    }

}

/// The theme's name, which look an edit goes into, and what went wrong with the last one.
private struct ThemeNameSection: View {
    @ObservedObject var model: SettingsModel
    @State private var name = ThemeNameField()
    @FocusState private var isTyping: Bool

    var body: some View {
        Section {
            TextField(SettingsWords.theme.name, text: $name.text)
                .focused($isTyping)
                .onSubmit { rename() }
                .onChange(of: isTyping) { if !isTyping { rename() } }
            Picker(SettingsWords.theme.changesGoInto, selection: $model.themeScope) {
                ForEach(SettingsModel.ThemeScope.allCases, id: \.self) { scope in
                    Text(scope.name).tag(scope)
                }
            }
            .pickerStyle(.segmented)
        } footer: {
            Footnote(note)
        }
        .onAppear { name.follow(model.themes.theme.name, isTyping: false) }
        .onChange(of: model.revision) { name.follow(model.themes.theme.name, isTyping: isTyping) }
    }

    private var note: String {
        ThemeEditorRules.notes(
            problem: model.themeProblem, unreadable: model.themes.problems, inUseName: model.themes.theme.name
        ).name
    }

    private func rename() {
        let chosen = name.text
        guard chosen != model.themes.theme.name else { return }
        model.changeTheme { $0.name = chosen }
        name.follow(model.themes.theme.name, isTyping: false)
    }
}

/// What stands in the field with the theme's name, beside the name it last took from the theme.
struct ThemeNameField {
    var text = ""
    private var taken = ""

    /// Takes the theme's present name, unless the person has typed another one: a half-typed name
    /// stays, and a field they only clicked into goes on naming the theme in use. The first edit of
    /// a built-in theme puts a copy with a name of its own in use, and the old name left here would
    /// be read as a wish to rename the copy.
    mutating func follow(_ name: String, isTyping: Bool) {
        if !isTyping || text == taken { text = name }
        taken = name
    }
}

/// A lamp's four settings for each phase: colour, motion, second colour and cycle.
private struct LampsSection: View {
    @ObservedObject var model: SettingsModel
    let look: WidgetTheme.Look

    var body: some View {
        Section {
            Grid(alignment: .leading, horizontalSpacing: 8, verticalSpacing: 6) {
                GridRow {
                    // The last column, the lamp drawn, has no heading.
                    ForEach(SettingsWords.theme.lampColumns + [""], id: \.self) { title in
                        Text(title).font(.caption).foregroundStyle(.secondary)
                    }
                }
                ForEach(SessionPhase.allCases, id: \.self) { phase in
                    LampRow(model: model, phase: phase, look: look)
                }
            }
        } header: {
            Heading(title: SettingsWords.theme.lamps, hint: SettingsWords.theme.lampsHint)
        } footer: {
            SectionButtons(note: SettingsWords.theme.lampsNote) {
                Button(SettingsWords.theme.restoreLamps) {
                    model.editTheme { $0.restoreDefaultLamps() }
                }
            }
        }
    }
}

private struct LampRow: View {
    @ObservedObject var model: SettingsModel
    let phase: SessionPhase
    let look: WidgetTheme.Look

    var body: some View {
        let style = look.lampScheme.style(for: phase)
        GridRow {
            Text(phase.settingsName)
                .lineLimit(2)
                .frame(width: 110, alignment: .leading)
                .help(phase.explanation)
            ColorPicker(name(1), selection: change(Color(nsColor: style.color)) { $0.color = NSColor($1) })
                .labelsHidden()
            Picker(name(2), selection: change(style.motion) { $0.motion = $1 }) {
                ForEach(SessionLampAppearance.Motion.allCases, id: \.self) { motion in
                    Text(motion.title).tag(motion)
                }
            }
            .labelsHidden()
            .fixedSize()
            ColorPicker(
                name(3), selection: change(Color(nsColor: style.gradientColor)) { $0.gradientColor = NSColor($1) }
            )
            .labelsHidden()
            .disabled(!ThemeEditorRules.motion(style.motion).fadeToApplies)
            .help(SettingsWords.theme.fadeToHelp)
            CycleSlider(
                value: change(style.animationCycle) { $0.animationCycle = $1 }, range: WidgetTheme.ranges.cycle,
                name: name(4)
            )
            .disabled(!ThemeEditorRules.motion(style.motion).cycleApplies)
            LampSwatch(phase: phase, look: look)
                .frame(width: LampSwatch.size.width, height: LampSwatch.size.height)
        }
    }

    private func name(_ column: Int) -> String {
        controlName(row: phase.settingsName, columns: SettingsWords.theme.lampColumns, column)
    }

    private func change<Value>(_ current: Value, _ write: @escaping (inout LampStyle, Value) -> Void)
        -> Binding<Value>
    {
        Binding(
            get: { current },
            set: { value in
                model.editTheme { $0.changeLampStyle(for: phase) { write(&$0, value) } }
            }
        )
    }
}

/// What VoiceOver calls a control in a table: its row and its column. On screen both are drawn
/// once, at the edge of the table.
private func controlName(row: String, columns: [String], _ column: Int) -> String {
    columns.indices.contains(column) ? "\(row), \(columns[column])" : row
}

/// Seconds for one full animation, out and back, with the number beside it.
struct CycleSlider: View {
    @Binding var value: Double
    let range: ClosedRange<Double>
    var unit = "s"
    var decimals = 1
    var name = ""

    var body: some View {
        HStack(spacing: 4) {
            Slider(value: $value, in: range) { Text(name) }.labelsHidden().frame(width: 64)
            Text(ThemeEditorCore.sliderText(value, decimals: decimals, unit: unit) ?? "")
                .font(.caption.monospacedDigit())
                .frame(width: 38, alignment: .leading)
        }
        .help(SettingsWords.theme.cycleHelp)
    }
}

/// The four states the menu bar and the menu count, each coloured and moved.
private struct StatesSection: View {
    @ObservedObject var model: SettingsModel
    let look: WidgetTheme.Look

    var body: some View {
        Section {
            Toggle(SettingsWords.theme.followsLamps, isOn: followsLamps)
            // Two tables rather than one six columns wide, which would not fit the window.
            Grid(alignment: .leading, horizontalSpacing: 8, verticalSpacing: 6) {
                GridRow {
                    ForEach(SettingsWords.theme.stateColumns, id: \.self) {
                        Text($0).font(.caption).foregroundStyle(.secondary)
                    }
                }
                ForEach(SessionAttention.counted, id: \.self) { attention in
                    StateColourRow(model: model, attention: attention, look: look)
                }
            }
            Grid(alignment: .leading, horizontalSpacing: 8, verticalSpacing: 6) {
                GridRow {
                    ForEach(SettingsWords.theme.motionColumns, id: \.self) {
                        Text($0).font(.caption).foregroundStyle(.secondary)
                    }
                }
                ForEach(SessionAttention.counted, id: \.self) { attention in
                    StateMotionRow(model: model, attention: attention, look: look)
                }
            }
            MenuBarIconPreview(look: look)
                .frame(height: MenuBarIconPreview.height)
        } header: {
            Heading(title: SettingsWords.timing.iconHeading, hint: SettingsWords.theme.statesHint)
        } footer: {
            Footnote(SettingsWords.theme.statesNote)
        }
    }

    private var followsLamps: Binding<Bool> {
        Binding(
            get: { model.editedLook.followsLamps },
            set: { on in model.editTheme { $0.setFollowsLamps(on) } }
        )
    }
}

private struct StateColourRow: View {
    @ObservedObject var model: SettingsModel
    let attention: SessionAttention
    let look: WidgetTheme.Look

    var body: some View {
        let lamp = look.lamp(for: attention, phases: ThemeInUse.phases)
        GridRow {
            Text(attention.name).frame(width: StateColourRow.nameWidth, alignment: .leading)
            Picker(name(1), selection: source) {
                Text(SettingsWords.theme.ownColour).tag(WidgetTheme.ColourSource.own)
                Text(SettingsWords.theme.mostSessions).tag(WidgetTheme.ColourSource.mostSessions)
                Section(SettingsWords.theme.oneLamp) {
                    ForEach(attention.phases, id: \.self) { phase in
                        Text(phase.settingsName).tag(WidgetTheme.ColourSource.lamp(phase))
                    }
                }
            }
            .labelsHidden()
            .fixedSize()
            .help(SettingsWords.theme.sourceHelp)
            ColorPicker(
                name(2),
                selection: Binding(
                    get: { Color(nsColor: look.accent(for: attention, phases: ThemeInUse.phases)) },
                    set: { chosen in model.editTheme { $0.setOwnAccent(NSColor(chosen), for: attention) } }
                )
            )
            .labelsHidden()
            .disabled(lamp != nil)
            .help(ThemeEditorRules.stateColourHelp(lamp: lamp))
        }
    }

    static let nameWidth: CGFloat = 80

    private func name(_ column: Int) -> String {
        controlName(row: attention.name, columns: SettingsWords.theme.stateColumns, column)
    }

    private var source: Binding<WidgetTheme.ColourSource> {
        Binding(
            get: { model.editedLook.colourSource(for: attention) },
            set: { source in model.editTheme { $0.setColourSource(source, for: attention) } }
        )
    }
}

private struct StateMotionRow: View {
    @ObservedObject var model: SettingsModel
    let attention: SessionAttention
    let look: WidgetTheme.Look

    var body: some View {
        let style = look.markStyle(for: attention, phases: ThemeInUse.phases)
        GridRow {
            Text(attention.name).frame(width: StateColourRow.nameWidth, alignment: .leading)
            Picker(name(1), selection: binding(style, \.motion)) {
                ForEach(SessionLampAppearance.Motion.allCases, id: \.self) { motion in
                    Text(motion.title).tag(motion)
                }
            }
            .labelsHidden()
            .fixedSize()
            ColorPicker(
                name(2),
                selection: Binding(
                    get: { Color(nsColor: style.gradientColor) },
                    set: { chosen in write { $0.gradientColor = NSColor(chosen) } }
                )
            )
            .labelsHidden()
            .disabled(!ThemeEditorRules.motion(style.motion).fadeToApplies)
            CycleSlider(
                value: binding(style, \.animationCycle), range: WidgetTheme.ranges.cycle, name: name(3)
            )
            .disabled(!ThemeEditorRules.motion(style.motion).cycleApplies)
        }
    }

    private func name(_ column: Int) -> String {
        controlName(row: attention.name, columns: SettingsWords.theme.motionColumns, column)
    }

    private func binding<Value>(_ style: LampStyle, _ path: WritableKeyPath<LampStyle, Value>) -> Binding<Value> {
        Binding(get: { style[keyPath: path] }, set: { value in write { $0[keyPath: path] = value } })
    }

    private func write(_ change: (inout LampStyle) -> Void) {
        model.editTheme { $0.changeMarkStyle(for: attention, change) }
    }
}

/// The sphere's own movements.
private struct SphereSection: View {
    @ObservedObject var model: SettingsModel
    let look: WidgetTheme.Look

    var body: some View {
        let sphere = look.sphereMotion
        Section {
            Toggle("Halo in the colour of the most important state", isOn: field(\.halo))
            LabeledContent("Halo breathes while a session needs you") {
                HStack {
                    CycleSlider(value: field(\.haloCycle), range: WidgetTheme.ranges.haloCycle)
                        .disabled(!sphere.halo || !sphere.haloBreathes)
                    Toggle("", isOn: field(\.haloBreathes)).labelsHidden().toggleStyle(.switch)
                        .disabled(!sphere.halo)
                }
            }
            LabeledContent("Colours sway while anything works or waits") {
                HStack {
                    CycleSlider(value: field(\.swayDegrees), range: WidgetTheme.ranges.swayDegrees, unit: "°")
                        .help("How far the colours sway each way.")
                        .disabled(!sphere.sway)
                    CycleSlider(value: field(\.swayCycle), range: WidgetTheme.ranges.swayCycle)
                        .disabled(!sphere.sway)
                    Toggle("", isOn: field(\.sway)).labelsHidden().toggleStyle(.switch)
                }
            }
            LabeledContent("Swells once when a count changes") {
                HStack {
                    CycleSlider(
                        value: field(\.swellScale), range: WidgetTheme.ranges.swellScale, unit: "×", decimals: 2
                    )
                    .help("How much larger it gets.")
                    .disabled(!sphere.swell)
                    CycleSlider(value: field(\.swellSeconds), range: WidgetTheme.ranges.swellSeconds)
                        .help("How long the swell takes.")
                        .disabled(!sphere.swell)
                    Toggle("", isOn: field(\.swell)).labelsHidden().toggleStyle(.switch)
                }
            }
            LabeledContent("Halo size and strength") {
                HStack {
                    CycleSlider(value: field(\.haloRadius), range: WidgetTheme.ranges.haloRadius, unit: "pt")
                        .help("How far the halo reaches.")
                    CycleSlider(
                        value: field(\.haloOpacity), range: WidgetTheme.ranges.fraction, unit: "", decimals: 2
                    )
                    .help("How strong the halo is while it holds still.")
                }
                .disabled(!sphere.halo)
            }
            LabeledContent("Halo breathes between") {
                HStack {
                    CycleSlider(
                        value: field(\.haloBreathLow), range: WidgetTheme.ranges.fraction, unit: "", decimals: 2
                    )
                    CycleSlider(
                        value: field(\.haloBreathHigh), range: WidgetTheme.ranges.fraction, unit: "",
                        decimals: 2)
                }
                .disabled(!sphere.halo || !sphere.haloBreathes)
            }
        } header: {
            Heading(title: "Sphere", hint: "The Sphere icon's movements. Its colours are the states' above.")
        } footer: {
            SectionButtons(note: "The examples above change their counts every three seconds.") {
                Button("Restore Default Sphere") { model.editTheme { $0.sphere = WidgetTheme.standard.dark.sphere } }
            }
        }
    }

    private func field<Value>(_ path: WritableKeyPath<WidgetTheme.Sphere, Value>) -> Binding<Value> {
        Binding(
            get: { model.editedLook.sphereMotion[keyPath: path] },
            set: { value in model.editTheme { $0.sphere[keyPath: path] = value } }
        )
    }
}

/// How the menu's session lines mark their sessions.
private struct MenuSection: View {
    @ObservedObject var model: SettingsModel
    let look: WidgetTheme.Look

    var body: some View {
        Section {
            HStack(alignment: .top, spacing: 16) {
                VStack(alignment: .leading, spacing: 10) {
                    Picker("Mark colour", selection: colours) {
                        Text("Its state's").tag(WidgetTheme.MenuColors.state)
                        Text("Its session's lamp").tag(WidgetTheme.MenuColors.lamp)
                    }
                    Picker("Mark motion", selection: motion) {
                        Text("None").tag(WidgetTheme.MenuMotion.none)
                        Text("Like its state").tag(WidgetTheme.MenuMotion.state)
                        Text("Like its session's lamp").tag(WidgetTheme.MenuMotion.lamp)
                    }
                }
                MenuLinesPreview(look: look)
                    .frame(width: MenuLinesPreview.width, height: MenuLinesPreview.height)
            }
        } header: {
            Heading(title: "Menu", hint: "The mark at the start of each session line in the menu.")
        } footer: {
            Footnote(
                "A line stands for one session, so “its session's lamp” is exactly the lamp its row has in the "
                    + "widget. Moving marks are drawn only while the menu is open.")
        }
    }

    private var colours: Binding<WidgetTheme.MenuColors> {
        Binding(
            get: { model.editedLook.menuColors },
            set: { value in model.editTheme { $0.menuColors = value } }
        )
    }

    private var motion: Binding<WidgetTheme.MenuMotion> {
        Binding(
            get: { model.editedLook.menuMotion },
            set: { value in model.editTheme { $0.menuMotion = value } }
        )
    }
}

// MARK: - The list of themes

/// The themes a person made or brought in: edit, export or delete each.
struct ThemesPane: View {
    @ObservedObject var model: SettingsModel
    @State private var deleting: WidgetTheme?

    var body: some View {
        let _ = model.revision
        let custom = model.themes.customThemes
        let words = SettingsWords.current.yourThemes
        Form {
            Section {
                if custom.isEmpty {
                    Text(words.noneYet).foregroundStyle(.secondary)
                }
                ForEach(custom, id: \.name) { theme in
                    HStack {
                        Text(theme.name)
                        if theme.name == model.themes.theme.name {
                            Text(words.inUse).font(.caption).foregroundStyle(.secondary)
                        }
                        Spacer()
                        Button(words.edit) { model.edit(theme) }
                        Button(words.duplicate) { model.duplicate(theme) }
                        Button(words.export) { model.export(theme) }
                        Button(words.delete) { deleting = theme }
                    }
                }
            } header: {
                Text(words.title)
            } footer: {
                SectionButtons(note: model.themeProblem ?? model.themeFolderNote) {
                    Button(words.import) { model.importTheme() }
                    Button(words.newTheme) { model.newTheme() }
                    Button(words.showFolder) { model.showThemeFolder() }
                }
            }
        }
        .confirmationDialog(
            "Move “\(deleting?.name ?? "")” to the Trash?",
            isPresented: Binding(get: { deleting != nil }, set: { if !$0 { deleting = nil } })
        ) {
            Button("Move to Trash", role: .destructive) {
                if let deleting { model.delete(deleting) }
                deleting = nil
            }
            Button("Cancel", role: .cancel) {}.keyboardShortcut(.defaultAction)
        } message: {
            Text(
                "Its file goes to the Trash, where it can be put back. If it is in use, the built-in theme takes over.")
        }
    }
}
