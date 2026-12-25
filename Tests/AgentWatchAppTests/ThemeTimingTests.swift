import AppKit
import XCTest

@testable import AgentWatchApp

/// The theme's timing: a file that says nothing about it, or only part of it, still reads, and a
/// number out of range is held to the range the Timing page offers.
@MainActor
final class ThemeTimingTests: XCTestCase {
    func testAThemeWithoutTimingTakesTheDefaults() throws {
        let theme = try ThemeStore.decode(Data(#"{"name": "Old"}"#.utf8))

        XCTAssertEqual(theme.timing, WidgetTheme.standard.timing)
    }

    func testAPartOfTheTimingKeepsTheRestAsDefault() throws {
        let json = #"{"name": "Mine", "timing": {"dot": {"diameter": 12, "corner": "topLeft"}}}"#
        let timing = try ThemeStore.decode(Data(json.utf8)).timing

        XCTAssertEqual(timing.dot.ringDiameter, 24)
        XCTAssertFalse(timing.dot.isOnTheRight)
        XCTAssertEqual(timing.dot.inset, WidgetTheme.standard.timing.dot.inset)
        XCTAssertEqual(timing.widget, WidgetTheme.standard.timing.widget)
    }

    func testBeaconDiameterRoundTripsAndStaysInsideItsClickTarget() throws {
        var timing = WidgetTheme.standard.timing
        timing.dot.ringDiameter = 30
        let data = try JSONEncoder().encode(timing)
        XCTAssertEqual(try JSONDecoder().decode(WidgetTheme.Timing.self, from: data).dot.ringDiameter, 30)
        timing.dot.ringDiameter = 100
        XCTAssertEqual(timing.clamped.dot.ringDiameter, 34)
        timing.dot.ringDiameter = 0
        XCTAssertEqual(timing.clamped.dot.ringDiameter, 20)
    }

    func testANumberOutOfRangeIsHeldToIt() {
        var timing = WidgetTheme.standard.timing
        timing.widget.glassTint = 7
        timing.dot.corner = "bottom"

        let clamped = timing.clamped

        XCTAssertEqual(clamped.widget.glassTint, 1)
        XCTAssertEqual(clamped.dot.corner, "topRight")
    }

    func testATranslucentColourKeepsItsAlphaThroughAFile() throws {
        let colour = try XCTUnwrap(NSColor(hex: "#FFFFFFAD"))

        XCTAssertEqual(colour.alphaComponent, 0xAD / 255, accuracy: 0.001)
        XCTAssertEqual(colour.srgbHexWithAlpha, "#FFFFFFAD")
        XCTAssertEqual(NSColor(hex: "#1A1F26")?.srgbHexWithAlpha, "#1A1F26")
    }
}
