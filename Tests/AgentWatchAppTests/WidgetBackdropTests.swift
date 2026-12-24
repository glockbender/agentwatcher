import AgentWatchCore
import AppKit
import SwiftUI
import XCTest

@testable import AgentWatchApp

/// The panel under the widget. Liquid Glass itself is drawn only on macOS 26 by a build of
/// Xcode 26, so what is checked here is what every material shares: where the content goes,
/// what the text is drawn for, and how much colour the glass would take.
@MainActor
final class WidgetBackdropTests: XCTestCase {
    /// On glass the desktop is behind the text, so the text follows the mode; on the others it
    /// is drawn for the theme's own colour.
    func testTextOnGlassFollowsTheModeAndElsewhereTheThemesColour() {
        let look = WidgetTheme.standard.dark
        let theme = look.widgetBackground
        for material in [WidgetMaterial.glass, .clearGlass] {
            XCTAssertEqual(material.textBackground(for: look, dark: true), .graphite, material.rawValue)
            XCTAssertEqual(material.textBackground(for: look, dark: false), .pearl, material.rawValue)
        }
        for material in [WidgetMaterial.frosted, .solid] {
            XCTAssertEqual(material.textBackground(for: look, dark: true), theme, material.rawValue)
            XCTAssertEqual(material.textBackground(for: look, dark: false), theme, material.rawValue)
        }
    }

    /// A hint of the colour, scaled by the opacity slider: half of it at full opacity, a quarter
    /// on clear glass, and nothing is kept back as a floor.
    func testTheGlassTakesTheColourInProportionToTheOpacity() {
        let colour = NSColor(sRGB: "#006996")
        XCTAssertEqual(glassTint(colour, opacity: 1).alphaComponent, 0.5, accuracy: 0.001)
        XCTAssertEqual(glassTint(colour, opacity: 1, clear: true).alphaComponent, 0.25, accuracy: 0.001)
        XCTAssertEqual(glassTint(colour, opacity: 0.1).alphaComponent, 0.05, accuracy: 0.001)
    }

    /// Where glass is not drawn, the content is a view of its own above the surface, so it
    /// stays at full strength while a frosted surface fades with the opacity.
    func testContentSitsAboveTheSurfaceWhereThereIsNoGlass() {
        for material in [WidgetMaterial.frosted, .solid] {
            let backdrop = Backdrop(cornerRadius: 8, tint: .red, opacity: 0.5, material: material)
            XCTAssertTrue(backdrop.content.superview === backdrop, material.rawValue)
            XCTAssertTrue(backdrop.subviews.last === backdrop.content, material.rawValue)
            XCTAssertEqual(backdrop.content.alphaValue, 1, material.rawValue)
        }
    }

    /// The samples in the settings pages lie above the glass, and so does their colour: inside it
    /// neither is drawn (`Backdrop` says why).
    func testTheSettingsSamplesLieAboveTheGlass() {
        for material in [WidgetMaterial.glass, .clearGlass] {
            let backdrop = makeBackdrop(cornerRadius: 8, tint: .red, material: material, contentAboveGlass: true)
            XCTAssertTrue(backdrop.content.superview === backdrop, material.rawValue)
            XCTAssertTrue(backdrop.subviews.last === backdrop.content, material.rawValue)
        }
        let holder = NSHostingView(
            rootView: SampleRowsPreview(
                look: WidgetTheme.standard.dark, dark: true, layout: .standard, samples: SampleRowsPreview.pair))
        holder.frame = NSRect(x: 0, y: 0, width: 500, height: SampleRowsPreview.pairHeight)
        holder.layoutSubtreeIfNeeded()
        let backdrops = descendants(of: holder).compactMap { $0 as? Backdrop }
        XCTAssertFalse(backdrops.isEmpty)
        for backdrop in backdrops {
            XCTAssertTrue(backdrop.content.superview === backdrop)
        }
        let order = SessionOrderPreviewView()
        order.setBackground(.defaultBackground, opacity: 1)
        XCTAssertTrue(
            order.subviews.compactMap { $0 as? Backdrop }.allSatisfy { $0.content.superview === $0 })
    }

    /// In a dark window the glass of a light sample is light as well, like the widget's own.
    func testTheGlassOfASampleFollowsItsModeAndNotTheWindow() throws {
        try XCTSkipIf(WidgetMaterial.glass.drawn != .glass, "No Liquid Glass here, or transparency is reduced")
        var look = WidgetTheme.standard.dark
        look.widgetMaterial = .glass
        for dark in [true, false] {
            let expected: NSAppearance.Name = dark ? .darkAqua : .aqua
            let holder = NSHostingView(
                rootView: SampleRowsPreview(
                    look: look, dark: dark, layout: .standard, samples: SampleRowsPreview.pair))
            holder.appearance = NSAppearance(named: dark ? .aqua : .darkAqua)
            holder.frame = NSRect(x: 0, y: 0, width: 500, height: SampleRowsPreview.pairHeight)
            holder.layoutSubtreeIfNeeded()
            let backdrop = try XCTUnwrap(descendants(of: holder).compactMap { $0 as? Backdrop }.first)
            let surface = try XCTUnwrap(backdrop.subviews.first)
            XCTAssertEqual(surface.effectiveAppearance.bestMatch(from: [.aqua, .darkAqua]), expected)

            let order = SessionOrderPreviewView()
            order.appearance = NSAppearance(named: dark ? .aqua : .darkAqua)
            order.setBackground(dark ? .graphite : .pearl, opacity: 1)
            let panel = try XCTUnwrap(order.subviews.compactMap { $0 as? Backdrop }.first)
            XCTAssertEqual(panel.effectiveAppearance.bestMatch(from: [.aqua, .darkAqua]), expected)
        }
    }

    private func descendants(of view: NSView) -> [NSView] {
        view.subviews.flatMap { [$0] + descendants(of: $0) }
    }

    /// Everything the widget shows goes into the backdrop's content, which on glass is inside
    /// the glass: a view added to the backdrop itself would sit outside it on macOS 26.
    func testEveryPartOfTheWidgetGoesIntoTheBackdropsContent() throws {
        let session = SampleSession.make(id: "codex:backdrop", phase: .executing)
        let list = HUDSessionListView(
            models: [HUDRowModel(snapshot: session, now: .now, layout: .standard)],
            usageLimits: [],
            now: .now,
            availableWidth: 400,
            focus: { _ in },
            remove: { _ in },
            background: .defaultBackground,
            lampScheme: LampScheme(),
            backgroundOpacity: 1,
            restoredScrollOffset: nil,
            onScroll: { _ in }
        )
        let backdrop = try XCTUnwrap(list.subviews.compactMap { $0 as? Backdrop }.first)
        let surface = try XCTUnwrap(backdrop.subviews.first)
        XCTAssertFalse(backdrop.content.subviews.isEmpty)
        XCTAssertEqual(
            backdrop.subviews.filter { $0 !== surface && $0 !== backdrop.content }.count, 0,
            "nothing but the surface and the content lies on the backdrop itself")
    }

    /// A person who asked the system to reduce transparency gets a solid panel, and the text is
    /// drawn for its colour: text for glass follows the mode and may not be readable on it.
    func testReducedTransparencyDrawsEveryMaterialSolid() {
        for material in WidgetMaterial.allCases {
            XCTAssertEqual(material.drawn(reducesTransparency: true), .solid, material.rawValue)
        }
        XCTAssertEqual(WidgetMaterial.solid.drawn(reducesTransparency: false), .solid)
        XCTAssertEqual(WidgetMaterial.frosted.drawn(reducesTransparency: false), .frosted)
    }

    /// A list is drawn once for its theme, so another theme needs another list, whatever part of
    /// it changed: a role's colour and a border's strength are on no parameter of the list.
    func testAListIsNotReusedForAnotherTheme() {
        let saved = (ThemeInUse.look, ThemeInUse.timing)
        defer { (ThemeInUse.look, ThemeInUse.timing) = saved }
        let session = SampleSession.make(id: "codex:reuse", phase: .executing)
        let models = [HUDRowModel(snapshot: session, now: .now, layout: .standard)]
        let list = HUDSessionListView(
            models: models, usageLimits: [], now: .now, availableWidth: 400, focus: { _ in }, remove: { _ in },
            background: .defaultBackground, lampScheme: LampScheme(), backgroundOpacity: 1,
            restoredScrollOffset: nil, onScroll: { _ in })
        func canShow() -> Bool {
            list.canShow(
                usageLimits: [], atWidth: 400, background: .defaultBackground, lampScheme: LampScheme(),
                backgroundOpacity: 1, style: .standard)
        }
        XCTAssertTrue(canShow())
        ThemeInUse.look.setColor(.magenta, for: WidgetTheme.Role.allCases[0])
        XCTAssertFalse(canShow(), "a role's colour changed")
        ThemeInUse.look = saved.0
        XCTAssertTrue(canShow())
        ThemeInUse.timing.widget.counterBorder /= 2
        XCTAssertFalse(canShow(), "a border's strength changed")
    }
}
