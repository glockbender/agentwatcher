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
    private final class FakeSystem {
        var isOn = false
        var refuses = false
        var turned: [Bool] = []
        var opened = 0

        @MainActor var system: LoginStart.System {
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
        let login = LoginStart(system: macOS.system, refusal: nil)

        XCTAssertFalse(login.isOn)
        XCTAssertEqual(macOS.turned, [], "nothing is registered by starting the app")
    }

    func testTurningItOnAndOffIsWhatMacOSSaysAfterwards() {
        let login = LoginStart(system: macOS.system, refusal: nil)

        login.set(true)
        XCTAssertTrue(login.isOn)
        XCTAssertNil(login.problem)

        login.set(false)
        XCTAssertFalse(login.isOn)
        XCTAssertEqual(macOS.turned, [true, false])
    }

    func testAChangeMadeInSystemSettingsIsSeenWhenReadAgain() {
        macOS.isOn = true
        let login = LoginStart(system: macOS.system, refusal: nil)
        XCTAssertTrue(login.isOn)

        macOS.isOn = false
        login.read()

        XCTAssertFalse(login.isOn)
    }

    func testARefusalIsSaidAndGoesOnceMacOSSaysSomethingElse() {
        macOS.refuses = true
        let login = LoginStart(system: macOS.system, refusal: nil)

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
        let login = LoginStart(system: macOS.system, refusal: nil)
        macOS.isOn = false
        macOS.refuses = true

        login.set(false)

        XCTAssertFalse(login.isOn)
        XCTAssertNil(login.problem)
    }

    func testACopyThatMayNotStartAsksMacOSNothing() {
        macOS.isOn = true
        let login = LoginStart(system: macOS.system, refusal: "Not this copy.")

        login.read()
        login.set(true)

        XCTAssertFalse(login.isOn)
        XCTAssertEqual(macOS.turned, [])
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
