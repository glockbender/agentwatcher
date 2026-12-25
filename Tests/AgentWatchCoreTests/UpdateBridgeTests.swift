import AgentWatchCoreBridge
import XCTest

/// The list of changes as the update window asks for it. The rule is the core's
/// (`native/core/tests/changelog.rs`); this holds the questions and answers together.
final class UpdateBridgeTests: XCTestCase {
    func testTheUnseenSectionsAndTheirLinesCrossTheBridge() {
        let file = "# Changelog\n\n## [0.2.0]\n\n- A bullet wrapped\n  by hand.\n\n## [0.1.0]\n\n- Old.\n"
        let unseen = ChangelogCore.unseen(in: file, installed: "0.1.0", offered: "0.2.0")
        XCTAssertEqual(unseen, "## [0.2.0]\n\n- A bullet wrapped\n  by hand.")
        XCTAssertNil(ChangelogCore.unseen(in: file, installed: "0.2.0", offered: "0.2.0"))
        XCTAssertEqual(
            ChangelogCore.noteLines(of: unseen ?? ""),
            [
                .init(kind: .version, text: "0.2.0"), .init(kind: .bullet, text: "• A bullet wrapped by hand."),
            ])
    }
}
