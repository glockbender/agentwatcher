import AgentWatchCore
import Foundation
import XCTest

@testable import AgentWatchApp

/// The link a click on a ChatGPT.app row is sent to, as the app now asks the core for it.
final class DesktopLinkRulesTests: XCTestCase {
    private static let thread = "019a2b3c-4d5e-7f60-8a9b-0c1d2e3f4a5b"

    private static func transcript(named stem: String) -> URL {
        URL(fileURLWithPath: "/Users/someone/.codex/sessions/2026/10/07/\(stem).jsonl")
    }

    func testTheRowsOwnThreadGetsItsLink() {
        let link = DesktopLinkRules.codex(
            transcript: Self.transcript(named: "rollout-2026-10-07T20-59-15-\(Self.thread)"),
            sessionLabel: HookCaptureRedactor.label(forRawIdentifier: Self.thread))

        XCTAssertEqual(link?.absoluteString, "codex://threads/\(Self.thread)")
    }

    /// A core that says there is no link has answered: `DesktopSessionLink` is not asked after it.
    /// Here it would find a thread in fullwidth letters, which the core does not take.
    func testNoLinkFromTheCoreIsFinal() {
        let thread = Self.thread.replacingOccurrences(of: "a", with: "\u{FF41}")
        let transcript = Self.transcript(named: "rollout-\(thread)")
        let label = HookCaptureRedactor.label(forRawIdentifier: thread)

        XCTAssertNotNil(DesktopSessionLink.codex(transcript: transcript, sessionLabel: label))
        XCTAssertNil(DesktopLinkRules.codex(transcript: transcript, sessionLabel: label))
    }
}
