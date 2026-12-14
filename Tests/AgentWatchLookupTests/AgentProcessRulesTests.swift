import AgentWatchCore
import XCTest

@testable import AgentWatchLookup

/// What an agent cannot tell is answered with nothing by its own rules, rather than by an
/// `if source == .claude` in each caller that remembered to ask.
final class AgentProcessRulesTests: XCTestCase {
    /// Codex's processes do not count its sessions — one desktop process holds many threads —
    /// so no row is ever built from one.
    func testCodexSessionsAreNeverFoundFromProcesses() {
        XCTAssertEqual(AgentSource.codex.processRules.liveSessions(), [])
    }
}
