import XCTest

@testable import AgentWatchApp

/// The switch over a stand-in for macOS: a test must never touch the login items of the person
/// running it.
@MainActor
final class LoginStartTests: XCTestCase {
    private struct Refused: LocalizedError {
        let errorDescription: String? = "Operation not permitted"
    }

    /// macOS as far as the switch sees it.
    private final class FakeSystem: @unchecked Sendable {
        var isOn = false
        var refuses = false
        var turned: [Bool] = []
        var opened = 0

        var system: LoginStart.System {
            .init(
                isOn: { self.isOn },
                turn: { on in
                    self.turned.append(on)
                    if self.refuses { throw Refused() }
                    self.isOn = on
                },
                openSystemSettings: { self.opened += 1 })
        }
    }

    private let macOS = FakeSystem()

    func testItIsOffUntilAPersonTurnsItOn() {
        let login = LoginStart(system: macOS.system, refusal: nil, ask: LoginStart.atOnce)

        XCTAssertFalse(login.isOn)
        XCTAssertEqual(macOS.turned, [], "nothing is registered by starting the app")
    }

    func testTurningItOnAndOffIsWhatMacOSSaysAfterwards() {
        let login = LoginStart(system: macOS.system, refusal: nil, ask: LoginStart.atOnce)

        login.set(true)
        XCTAssertTrue(login.isOn)
        XCTAssertNil(login.problem)

        login.set(false)
        XCTAssertFalse(login.isOn)
        XCTAssertEqual(macOS.turned, [true, false])
    }

    func testAChangeMadeInSystemSettingsIsSeenWhenReadAgain() {
        macOS.isOn = true
        let login = LoginStart(system: macOS.system, refusal: nil, ask: LoginStart.atOnce)
        XCTAssertTrue(login.isOn)

        macOS.isOn = false
        login.read()

        XCTAssertFalse(login.isOn)
    }

    func testARefusalIsSaidAndGoesOnceMacOSSaysSomethingElse() {
        macOS.refuses = true
        let login = LoginStart(system: macOS.system, refusal: nil, ask: LoginStart.atOnce)

        login.set(true)
        XCTAssertFalse(login.isOn)
        XCTAssertEqual(
            login.problem,
            "macOS did not add Agent Watch to the login items: Operation not permitted. "
                + "Change it in System Settings → General → Login Items.")
        login.read()
        XCTAssertNotNil(login.problem, "coming back to the window without a change keeps the reason")

        macOS.isOn = true
        login.read()
        XCTAssertTrue(login.isOn)
        XCTAssertNil(login.problem)
    }

    /// macOS throws at turning off what System Settings has already removed. Measured on macOS 26.6.2.
    func testAnErrorIsNoProblemWhenTheAnswerIsTheWantedOne() {
        macOS.isOn = true
        let login = LoginStart(system: macOS.system, refusal: nil, ask: LoginStart.atOnce)
        macOS.isOn = false
        macOS.refuses = true

        login.set(false)

        XCTAssertFalse(login.isOn)
        XCTAssertNil(login.problem)
    }

    func testACopyThatMayNotStartAsksMacOSNothing() {
        macOS.isOn = true
        let login = LoginStart(system: macOS.system, refusal: "Not this copy.", ask: LoginStart.atOnce)

        login.read()
        login.set(true)

        XCTAssertFalse(login.isOn)
        XCTAssertEqual(macOS.turned, [])
    }

    /// On a busy Mac macOS answers late, and the menu asks each time it opens.
    func testTheMainThreadNeverWaitsForMacOS() {
        let mayAnswer = DispatchSemaphore(value: 0)
        let answered = expectation(description: "macOS was asked away from the main thread")
        let login = LoginStart(
            system: .init(
                isOn: {
                    _ = mayAnswer.wait(timeout: .now() + 20)
                    if !Thread.isMainThread { answered.fulfill() }
                    return true
                }, turn: { _ in }, openSystemSettings: {}),
            refusal: nil, ask: LoginStart.away)
        XCTAssertFalse(login.isOn, "it is here although macOS has not answered")

        let shown = expectation(description: "the answer is shown")
        let watch = login.$isOn.filter { $0 }.sink { _ in shown.fulfill() }
        mayAnswer.signal()
        wait(for: [answered, shown], timeout: 60)
        watch.cancel()
    }

    func testAChangeIsShownAtOnceAndAnOlderAnswerDoesNotUndoIt() {
        var late: [() -> Void] = []
        let login = LoginStart(
            system: macOS.system, refusal: nil,
            ask: { question, answered in
                let answer = question()
                late.append { MainActor.assumeIsolated { answered(answer) } }
            })
        var ended = 0
        login.set(true) { MainActor.assumeIsolated { ended += 1 } }
        XCTAssertTrue(login.isOn)

        late.removeFirst()()
        XCTAssertTrue(login.isOn, "the answer to the question from before the change")
        XCTAssertEqual(ended, 0)

        late.removeFirst()()
        XCTAssertTrue(login.isOn)
        XCTAssertEqual(ended, 1)
        // The question before did not close the door to the next one.
        macOS.isOn = false
        login.read()
        late.removeFirst()()
        XCTAssertFalse(login.isOn)
    }

    func testTheLastOfTwoQuickChangesCounts() {
        var late: [() -> Void] = []
        let login = LoginStart(
            system: macOS.system, refusal: nil,
            ask: { question, answered in
                late.append {
                    let answer = question()
                    MainActor.assumeIsolated { answered(answer) }
                }
            })
        login.set(true)
        login.set(false)
        login.read()
        while !late.isEmpty { late.removeFirst()() }

        XCTAssertEqual(macOS.turned, [true, false])
        XCTAssertFalse(login.isOn)
        XCTAssertNil(login.problem)
    }

    func testAReadAskedForDuringAnotherIsMadeAfterIt() {
        var late: [() -> Void] = []
        let login = LoginStart(
            system: macOS.system, refusal: nil,
            ask: { question, answered in
                let answer = question()
                late.append { MainActor.assumeIsolated { answered(answer) } }
            })
        // The first answer is made and not shown yet; then System Settings changes it.
        macOS.isOn = true
        login.read()
        login.read()
        XCTAssertEqual(late.count, 1)

        late.removeFirst()()
        XCTAssertFalse(login.isOn)
        XCTAssertEqual(late.count, 1)
        late.removeFirst()()
        XCTAssertTrue(login.isOn)
        XCTAssertEqual(late.count, 0, "once, however often it was asked for")
    }

    func testAChangeAskedForRightBeforeQuittingIsMade() {
        let made = expectation(description: "macOS was asked for the change")
        let login = LoginStart(
            system: .init(
                isOn: { false },
                turn: { _ in
                    Thread.sleep(forTimeInterval: 0.3)
                    made.fulfill()
                }, openSystemSettings: {}),
            refusal: nil, ask: LoginStart.away)
        login.set(true)

        login.finishChange()

        // No waiting: the process is gone after this.
        wait(for: [made], timeout: 0)
    }

    func testOnlyAnInstalledCopyMayStartAtLogin() throws {
        let here = FileManager.default.temporaryDirectory
        XCTAssertNil(LoginStart.refusal(for: here, isDevelopmentBuild: false, isTestCopy: false))
        XCTAssertNotNil(LoginStart.refusal(for: here, isDevelopmentBuild: true, isTestCopy: false))
        XCTAssertNotNil(LoginStart.refusal(for: here, isDevelopmentBuild: false, isTestCopy: true))
        // macOS runs a downloaded copy from a read-only place that is gone after it quits.
        // In a folder of its own: the real one stands right here and holds other apps.
        let folder = here.appendingPathComponent(UUID().uuidString)
        let moved = folder.appendingPathComponent("AppTranslocation/\(UUID().uuidString)/d/AgentWatch.app")
        try FileManager.default.createDirectory(at: moved, withIntermediateDirectories: true)
        addTeardownBlock { try? FileManager.default.removeItem(at: folder) }
        XCTAssertNotNil(LoginStart.refusal(for: moved, isDevelopmentBuild: false, isTestCopy: false))
    }
}
