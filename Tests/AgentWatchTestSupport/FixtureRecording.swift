import Foundation

/// Whether this run writes the fixtures of `testCase` again instead of comparing with them:
/// `AGENT_WATCH_RECORD_FIXTURES` names the class, as in
/// `AGENT_WATCH_RECORD_FIXTURES=MenuFixtureTests swift test --filter MenuFixtureTests`.
///
/// One class at a time, never all of them: most fixtures are the core's own answers (ADR-0071), so
/// a recording passes whatever the core did, and only the diff of the file shows what changed.
///
/// The old `=1` stops the run instead of comparing as if nothing had been asked: a green run
/// would say the fixtures were written when none was.
public func recordsFixtures(of testCase: AnyClass) -> Bool {
    let asked = ProcessInfo.processInfo.environment["AGENT_WATCH_RECORD_FIXTURES"]
    precondition(asked != "1", "AGENT_WATCH_RECORD_FIXTURES names the test class to record, not 1")
    return asked == String(describing: testCase)
}
