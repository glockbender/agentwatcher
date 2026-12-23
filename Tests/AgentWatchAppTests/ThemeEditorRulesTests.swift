import AgentWatchCore
import AgentWatchCoreBridge
import XCTest

@testable import AgentWatchApp

/// The editor's rules come from the core; a core that does not answer leaves the words this app
/// wrote before (`ThemeEditorRules.unanswered`). The two must say the same, so that a release
/// build shows nothing different either way. The comparisons ask `ThemeEditorCore` itself, not
/// the app's wrapper, which would take the fallback silently.
@MainActor
final class ThemeEditorRulesTests: XCTestCase {
    func testTheCoreSaysWhatTheEditorSaidWithAndWithoutGlass() throws {
        for glass in [true, false] {
            let core = try XCTUnwrap(ThemeEditorCore.vocabulary(systemHasLiquidGlass: glass))
            let swift = ThemeEditorRules.unanswered(systemHasLiquidGlass: glass)
            XCTAssertEqual(core.scopes, swift.scopes)
            XCTAssertEqual(core.materials, swift.materials, "glass: \(glass)")
            XCTAssertEqual(core.motions, swift.motions)
            XCTAssertEqual(core.stateColourHelp, swift.stateColourHelp)
            XCTAssertEqual(core.units, swift.units)
            XCTAssertEqual(core, swift, "glass: \(glass)")
        }
        // Every value the app looks up is in the core's answer.
        let core = try XCTUnwrap(ThemeEditorCore.vocabulary(systemHasLiquidGlass: true))
        XCTAssertEqual(Set(core.scopes.keys), Set(SettingsModel.ThemeScope.allCases.map(\.rawValue)))
        XCTAssertEqual(Set(core.materials.keys), Set(WidgetMaterial.allCases.map(\.rawValue)))
        XCTAssertEqual(Set(core.motions.keys), Set(SessionLampAppearance.Motion.allCases.map(\.rawValue)))
        XCTAssertEqual(Set(core.units.keys), Set(ThemeEditorRules.TimingUnit.allCases.map(\.rawValue)))
        XCTAssertEqual(
            Set(core.stateColourHelp.keys), Set(SessionPhase.allCases.map(\.rawValue) + ["own"]))
    }

    func testANoteSaysTheRefusalFirstThenTheUnreadableFilesThenWhatAThemeIs() throws {
        let cases: [(String?, [String], String)] = [
            ("That name is taken.", ["a.json: bad"], "Default"),
            (nil, [], WidgetTheme.standard.name),
            (nil, [], "Mine"),
            (nil, ["a.json: bad", "b.json: worse"], "Mine"),
        ]
        for (problem, unreadable, name) in cases {
            XCTAssertEqual(
                ThemeEditorCore.notes(problem: problem, unreadable: unreadable, inUseName: name),
                ThemeEditorRules.unansweredNotes(problem: problem, unreadable: unreadable, inUseName: name),
                "\(problem ?? "-") \(unreadable) \(name)")
        }
    }

    func testTheOpacityHelpRoundsAsTheEditorDid() {
        for step in 0...1000 {
            let opacity = Double(step) / 1000
            XCTAssertEqual(
                ThemeEditorCore.opacityText(opacity), "\(Int((opacity * 100).rounded()))%", "\(opacity)")
        }
    }

    func testEveryTimingFieldIsShownAndWrittenAsBefore() {
        // What the page wrote before the core said it: format, unit and whether the value is
        // written whole.
        func before<Group>(_ field: WidgetTheme.Timing.Field<Group>) -> (String, String, Bool) {
            switch field.unit {
            case .seconds: ("%.1f", "s", false)
            case .fraction: ("%.2f", "", false)
            case .points: ("%.0f", "pt", true)
            }
        }
        func check<Group>(_ fields: [WidgetTheme.Timing.Field<Group>]) {
            for field in fields {
                let unit = ThemeEditorRules.unit(of: field)
                let (format, suffix, whole) = before(field)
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
