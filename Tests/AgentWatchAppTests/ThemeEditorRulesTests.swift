import AgentWatchCore
import AgentWatchCoreBridge
import XCTest

@testable import AgentWatchApp

/// The editor's rules come from the core; a core that does not answer leaves the words this app
/// wrote before (`ThemeEditorRules.unanswered`). The two must say the same, so that a release
/// build shows nothing different either way — and every answer here is the core's own, not the
/// fallback.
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

    func testATimingNumberIsShownAndWrittenAsBefore() {
        let fields: [(String, ClosedRange<Double>, Double, String)] = [
            ("seconds", 0...10, 0.05, "%.1f"), ("fraction", 0...1, 0.005, "%.2f"), ("points", 0...200, 0.5, "%.0f"),
        ]
        for (name, range, step, format) in fields {
            let unit = ThemeEditorRules.vocabulary.units[name]
            XCTAssertEqual("%.\(unit?.decimals ?? -1)f", format, name)
            var value = range.lowerBound
            while value <= range.upperBound {
                let written = unit?.whole == true ? value.rounded() : value
                XCTAssertEqual(written, name == "points" ? value.rounded() : value, "\(name) \(value)")
                value += step
            }
        }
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
        for scope in SettingsModel.ThemeScope.allCases {
            model.themeScope = scope
            let expectedDark =
                switch scope {
                case .both: model.themes.isDark
                case .light: false
                case .dark: true
                }
            XCTAssertEqual(model.editedLookIsDark, expectedDark, "\(scope)")
        }
    }
}
