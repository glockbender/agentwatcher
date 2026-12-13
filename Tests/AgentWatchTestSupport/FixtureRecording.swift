import Foundation

/// Whether this run writes the fixtures of `testCase` again instead of comparing with them:
/// `AGENT_WATCH_RECORD_FIXTURES` names the class, as in
/// `AGENT_WATCH_RECORD_FIXTURES=MenuFixtureTests swift test --filter MenuFixtureTests`.
///
/// One class at a time, never all of them: a recorder that asks the core rather than Swift's own
/// rules would write the core's answers back, and the Rust side would then compare the core with
/// itself and pass whatever it did.
public func recordsFixtures(of testCase: AnyClass) -> Bool {
    ProcessInfo.processInfo.environment["AGENT_WATCH_RECORD_FIXTURES"] == String(describing: testCase)
}
