import AppKit
import XCTest

@testable import AgentWatchApp

/// Which text a colour takes: the one that stands out from it more, by WCAG contrast.
@MainActor
final class WidgetBackgroundTests: XCTestCase {
    func testLightBackgroundsUseDarkTextIndependentOfSystemAppearance() throws {
        for background in [WidgetBackground.pearl, .of("#FAEDD6"), .of("#E0F5EB")] {
            XCTAssertEqual(background.foregroundColor.srgbHex, "#222933")
            XCTAssertEqual(background.secondaryForegroundColor.srgbHexWithAlpha, "#5C6774")
        }
    }

    func testDarkBackgroundsUseWhiteText() throws {
        for background in [WidgetBackground.graphite, .defaultBackground, .of("#2B1A38")] {
            XCTAssertEqual(background.foregroundColor.srgbHex, "#FFFFFF", "\(background.color)")
            XCTAssertEqual(background.secondaryForegroundColor.srgbHexWithAlpha, "#FFFFFFAD", "\(background.color)")
        }
    }

    /// Either side of where the rule turns over, so a change to the text colours or to the
    /// arithmetic that moves the line shows up here rather than on somebody's widget.
    func testAnOwnColourTakesTheTextThatStandsOutFromIt() throws {
        XCTAssertEqual(WidgetBackground.of("#828282").foregroundColor.srgbHex, "#FFFFFF")
        XCTAssertEqual(WidgetBackground.of("#838383").foregroundColor.srgbHex, "#222933")
        XCTAssertEqual(WidgetBackground.of("#0000FF").foregroundColor.srgbHex, "#FFFFFF")
        XCTAssertEqual(WidgetBackground.of("#FFFF00").foregroundColor.srgbHex, "#222933")
    }

    /// A colour with no `#RRGGBB` spelling cannot be kept, so a look keeps the one it had rather
    /// than draw it once and lose it at the next launch.
    func testAColourTheFileCannotKeepIsNotABackground() {
        let pattern = NSColor(patternImage: NSImage(size: NSSize(width: 2, height: 2)))

        var look = WidgetTheme.standard.dark
        look.setBackground(pattern)
        XCTAssertEqual(look, WidgetTheme.standard.dark)
    }

}
