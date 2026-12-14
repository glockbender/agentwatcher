import AgentWatchCore
import AgentWatchCoreBridge
import Foundation
import XCTest

/// The row's `×` at `now`, from the core's rule as the app asks it (`RowCore`). A session the core
/// cannot read fails the test that asked.
func coreDismissal(
    of snapshot: SessionSnapshot, now: Date, file: StaticString = #filePath, line: UInt = #line
) -> RowDismissal {
    guard let dismissal = RowCore.dismissals(of: [snapshot], now: now)?.first ?? nil else {
        XCTFail("The core did not answer for \(snapshot.id)", file: file, line: line)
        return .now
    }
    return dismissal
}
