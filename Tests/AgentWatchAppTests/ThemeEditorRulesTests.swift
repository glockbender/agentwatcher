import AgentWatchCore
import AgentWatchCoreBridge
import XCTest

@testable import AgentWatchApp

/// The editor's rules come from the core, and their words have their cases in
/// `native/core/tests/theme_editor.rs`. Here is that the core's answer reaches the editor: every
/// value the app looks up is in it, and the notes, the opacity and a Timing number read as the
/// pages show them.
@MainActor
final class ThemeEditorRulesTests: XCTestCase {
    /// A name missing from the answer stops the app where it is looked up.
    func testTheCoreNamesEveryValueTheEditorLooksUp() {
        let core = ThemeEditorCore.vocabulary(systemHasLiquidGlass: true)
        XCTAssertEqual(Set(core.scopes.keys), Set(SettingsModel.ThemeScope.allCases.map(\.rawValue)))
        XCTAssertEqual(Set(core.materials.keys), Set(WidgetMaterial.allCases.map(\.rawValue)))
        XCTAssertEqual(Set(core.motions.keys), Set(SessionLampAppearance.Motion.allCases.map(\.rawValue)))
        XCTAssertEqual(Set(core.units.keys), ["seconds", "fraction", "points"])
        XCTAssertEqual(
            Set(core.stateColourHelp.keys), Set(SessionPhase.allCases.map(\.rawValue) + ["own"]))
        XCTAssertEqual(core.corners, ["right": "topRight", "left": "topLeft"])
    }

    func testANoteSaysTheRefusalFirstThenTheUnreadableFilesThenWhatAThemeIs() {
        let builtIn =
            "Default is built in. The first change makes a copy of it, and the copy is used from then on."
        let own =
            "Every change is used and saved at once. A theme has a look for light and one for dark; "
            + "“Light and Dark” changes both."
        let holds = "A theme holds every colour and animation, the widget's panel included, for light and dark."
        let cases: [(problem: String?, unreadable: [String], inUse: String, name: String, themes: String)] = [
            ("That name is taken.", ["a.json: bad"], "Default", "That name is taken.", "That name is taken."),
            (nil, [], WidgetTheme.standard.name, builtIn, holds),
            (nil, [], "Mine", own, holds),
            (
                nil, ["a.json: bad", "b.json: worse"], "Mine", own,
                "Some theme files could not be read: a.json: bad; b.json: worse"
            ),
        ]
        for (problem, unreadable, inUse, name, themes) in cases {
            let notes = ThemeEditorCore.notes(problem: problem, unreadable: unreadable, inUseName: inUse)
            let label = "\(problem ?? "-") \(unreadable) \(inUse)"
            XCTAssertEqual(notes?.name, name, label)
            XCTAssertEqual(notes?.themes, themes, label)
        }
    }

    func testTheOpacityHelpIsAWholePercentage() {
        for step in 0...1000 {
            let opacity = Double(step) / 1000
            XCTAssertEqual(
                ThemeEditorCore.opacityText(opacity), "\(Int((opacity * 100).rounded()))%", "\(opacity)")
        }
    }

    func testEveryTimingFieldIsShownAndWrittenInItsUnit() {
        // Format, unit and whether the value is written whole.
        func expected<Group>(_ field: WidgetTheme.Timing.Field<Group>) -> (String, String, Bool) {
            switch field.unit {
            case "seconds": ("%.1f", "s", false)
            case "fraction": ("%.2f", "", false)
            case "points": ("%.0f", "pt", true)
            default: ("", field.unit, false)
            }
        }
        func check<Group>(_ fields: [WidgetTheme.Timing.Field<Group>]) {
            for field in fields {
                let unit = ThemeEditorRules.unit(of: field)
                let (format, suffix, whole) = expected(field)
                XCTAssertEqual("%.\(unit.decimals)f", format, field.title)
                XCTAssertEqual(unit.suffix, suffix, field.title)
                XCTAssertEqual(unit.whole, whole, field.title)
            }
        }
        check(WidgetTheme.Timing.Widget.fields)
        check(WidgetTheme.Timing.MenuBar.fields)
        check(WidgetTheme.Timing.Dot.fields)
        XCTAssertEqual(
            ThemeEditorRules.vocabulary,
            ThemeEditorCore.vocabulary(systemHasLiquidGlass: WidgetMaterial.systemHasLiquidGlass))
    }

    func testTheKeptNotesAndOpacityFollowTheirInput() {
        let first = ThemeEditorRules.notes(problem: nil, unreadable: [], inUseName: "Default")
        let second = ThemeEditorRules.notes(problem: nil, unreadable: ["a.json: bad"], inUseName: "Mine")
        XCTAssertNotEqual(first, second)
        XCTAssertEqual(ThemeEditorRules.notes(problem: nil, unreadable: [], inUseName: "Default"), first)
        XCTAssertEqual(ThemeEditorRules.opacityText(0.5), "50%")
        XCTAssertEqual(ThemeEditorRules.opacityText(0.25), "25%")
        XCTAssertEqual(ThemeEditorRules.opacityText(0.5), "50%")
    }

    func testAScopeShowsTheLookItWritesAndTheOneOnScreenForBoth() throws {
        let preferences = try isolatedPreferences()
        let settings = WidgetSettingsStore(preferences: preferences)
        let host = FakeAppHost()
        addTeardownBlock { _ = host }
        let model = SettingsModel(
            themes: ThemeStore(preferences: preferences, folder: nil), settings: settings,
            rowLayouts: RowLayoutStore(preferences: preferences),
            shortcuts: FakeShortcutRegistrar.controller(for: settings), host: host, version: nil)
        for mode in [ThemeMode.light, .dark] {
            model.themes.select(mode)
            XCTAssertEqual(model.themes.isDark, mode == .dark)
            for scope in SettingsModel.ThemeScope.allCases {
                model.themeScope = scope
                let dark =
                    switch scope {
                    case .both: mode == .dark
                    case .light: false
                    case .dark: true
                    }
                XCTAssertEqual(model.editedLookIsDark, dark, "\(mode) \(scope)")
                XCTAssertEqual(model.editedLook, dark ? model.themes.theme.dark : model.themes.theme.light)
            }
        }
    }

    /// The first edit of a built-in theme puts a copy under a new name in use. The field a person
    /// only clicked into has to name the copy: the old name would be sent as a rename when they
    /// leave the field, and refused.
    func testTheNameFieldFollowsTheThemeUntilAnotherNameIsTyped() {
        var field = ThemeNameField()
        field.follow("Default", isTyping: false)
        XCTAssertEqual(field.text, "Default")

        field.follow("Default 2", isTyping: true)
        XCTAssertEqual(field.text, "Default 2", "clicked into, nothing typed")

        field.text = "Mi"
        field.follow("Default 3", isTyping: true)
        XCTAssertEqual(field.text, "Mi", "a half-typed name")

        field.follow("Default 3", isTyping: false)
        XCTAssertEqual(field.text, "Default 3", "a refused name leaves the field with the focus")
    }
}
