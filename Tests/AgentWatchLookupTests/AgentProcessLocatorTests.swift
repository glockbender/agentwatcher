import XCTest

@testable import AgentWatchLookup

final class AgentProcessLocatorTests: XCTestCase {
    /// The one call here that reads the kernel's own struct rather than a list a test built,
    /// so the layout is worth exercising for real. A PID above the system's maximum belongs to
    /// nobody and never will, which is the case a naive `sysctl` gets wrong: it succeeds and
    /// fills in nothing, so only the returned size tells the two apart.
    func testAProcessStartTimeIsReadForALivePIDAndRefusedForOneNobodyHolds() throws {
        let startedAt = try XCTUnwrap(AgentProcessLocator.startTime(of: getpid()))

        XCTAssertLessThanOrEqual(startedAt, Date())
        XCTAssertGreaterThan(startedAt, Date(timeIntervalSince1970: 1_000_000_000))
        XCTAssertNil(AgentProcessLocator.startTime(of: 999_999))
    }

    /// The argument probe, read against a process that certainly exists: this one. The
    /// kernel's answer is the test runner's own command line, and it has to come back whole
    /// — the count, the skipped executable path and the NUL-separated words are all parsed
    /// by hand, and a mistake in any of them would make a session look like a helper.
    func testAProcessesOwnArgumentsAreReadWholeAndADeadPIDHasNone() throws {
        let arguments = try XCTUnwrap(AgentProcessLocator.commandArguments(of: getpid()))

        XCTAssertEqual(arguments, CommandLine.arguments)
        XCTAssertNil(AgentProcessLocator.commandArguments(of: 999_999))
    }

    /// What the search asks of every process comes from one record of the kernel's, and it is
    /// the record the single questions read.
    func testAProcessIsDescribedAsTheSingleQuestionsDescribeIt() throws {
        let process = try XCTUnwrap(AgentProcessLocator.process(getpid()))

        XCTAssertEqual(process.processID, getpid())
        XCTAssertEqual(process.parentProcessID, getppid())
        XCTAssertEqual(process.name, AgentProcessLocator.commandName(of: getpid()))
        XCTAssertEqual(process.path, AgentProcessLocator.executablePath(for: getpid()))
        XCTAssertEqual(process.startedAt, AgentProcessLocator.startTime(of: getpid()))
        XCTAssertNil(AgentProcessLocator.process(999_999))
    }
}
