import Darwin
import XCTest

@testable import AgentWatchApp

/// The two endings a click performs, on processes this test starts: everywhere else they are
/// replaced by a closure, so nothing would notice a wrong signal or a wrong answer.
final class EndingProcessesTests: XCTestCase {
    func testAHeadlessRunIsAskedToStop() throws {
        let run = try sleeper()

        XCTAssertTrue(HeadlessRun.terminate(processID: run.processIdentifier))

        run.waitUntilExit()
        XCTAssertEqual(run.terminationReason, .uncaughtSignal)
        XCTAssertEqual(run.terminationStatus, SIGTERM)
        XCTAssertFalse(HeadlessRun.terminate(processID: run.processIdentifier), "it has already ended")
    }

    func testAClosedTabsProcessesAreAllHungUp() throws {
        let agent = try sleeper()
        let shell = try sleeper()

        XCTAssertTrue(
            ClosedTerminal.hangUp(processIDs: [agent.processIdentifier, shell.processIdentifier]))

        for process in [agent, shell] {
            process.waitUntilExit()
            XCTAssertEqual(process.terminationReason, .uncaughtSignal)
            XCTAssertEqual(process.terminationStatus, SIGHUP)
        }
    }

    /// The shell goes with its agent; an agent that is not there was not reached.
    func testAShellAlreadyGoneIsNoFailureAndAGoneAgentIs() throws {
        let gone = try sleeper()
        gone.terminate()
        gone.waitUntilExit()
        let agent = try sleeper()

        XCTAssertTrue(ClosedTerminal.hangUp(processIDs: [agent.processIdentifier, gone.processIdentifier]))
        agent.waitUntilExit()
        XCTAssertFalse(ClosedTerminal.hangUp(processIDs: [gone.processIdentifier]))
    }

    private func sleeper() throws -> Process {
        let process = Process()
        process.executableURL = URL(fileURLWithPath: "/bin/sleep")
        process.arguments = ["60"]
        try process.run()
        addTeardownBlock { if process.isRunning { process.terminate() } }
        return process
    }
}
