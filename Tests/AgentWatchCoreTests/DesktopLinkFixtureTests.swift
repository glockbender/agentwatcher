import AgentWatchCore
import AgentWatchCoreBridge
import AgentWatchTestSupport
import Foundation
import XCTest

/// The Swift side of `Fixtures/DesktopLink/links.json`: the link `DesktopSessionLink` builds for
/// a Claude.app session identifier and for a Codex transcript, as text, or none. The Rust core's
/// `desktop_session_link` checks itself against it (`native/core/tests/desktop_link_fixture.rs`).
///
/// The threads here are invented.
/// `AGENT_WATCH_RECORD_FIXTURES=DesktopLinkFixtureTests swift test --filter
/// DesktopLinkFixtureTests` writes the file again.
final class DesktopLinkFixtureTests: XCTestCase {
    private static let fixture = URL(fileURLWithPath: #filePath)
        .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
        .appendingPathComponent("Fixtures/DesktopLink/links.json")

    private struct ClaudeCase: Encodable {
        let desktopSessionID: String
        let link: String?

        func encode(to encoder: any Encoder) throws {
            var container = encoder.container(keyedBy: CodingKeys.self)
            try container.encode(desktopSessionID, forKey: .desktopSessionID)
            try container.encode(link, forKey: .link)
        }

        private enum CodingKeys: String, CodingKey { case desktopSessionID, link }
    }

    private struct CodexCase: Encodable {
        let fileName: String
        /// The file's name without its extension, as the app hands it to the core.
        let stem: String
        let sessionLabel: String
        let link: String?

        func encode(to encoder: any Encoder) throws {
            var container = encoder.container(keyedBy: CodingKeys.self)
            try container.encode(fileName, forKey: .fileName)
            try container.encode(stem, forKey: .stem)
            try container.encode(sessionLabel, forKey: .sessionLabel)
            try container.encode(link, forKey: .link)
        }

        private enum CodingKeys: String, CodingKey { case fileName, stem, sessionLabel, link }
    }

    private struct Recording: Encodable {
        let claude: [ClaudeCase]
        let codex: [CodexCase]
    }

    private static let thread = "019a2b3c-4d5e-7f60-8a9b-0c1d2e3f4a5b"

    /// The shape Claude.app checks, `^local_[A-Za-z0-9-]{1,64}$`, at its edges: the length, the
    /// characters around ASCII letters and digits, and letters and digits outside ASCII.
    private static let desktopSessionIDs = [
        "local_3f2a9c1e-8b47-4d05-a6e2-91c0d7b4e5f8", "local_", "local_a", "local_" + String(repeating: "a", count: 64),
        "local_" + String(repeating: "a", count: 65), "local_a_b", "local_a%20b", "local_a b", "local_é", "local_٣",
        "local_ＡＢ", "local_abc\n", "LOCAL_abc", "xlocal_abc", "", "local_-", "local_e\u{301}",
    ]

    /// A transcript named after the row's thread or another one, and names whose last 36
    /// characters only look like a thread: upper case, digits outside ASCII, a letter that is
    /// no hexadecimal digit, a name shorter than a thread.
    private static var transcripts: [(fileName: String, labelOf: String)] {
        let fullwidth = String(
            thread.map { character -> Character in
                guard let digit = character.wholeNumberValue, character.isASCII, character.isNumber else {
                    return character
                }
                return Character(UnicodeScalar(0xFF10 + UInt32(digit))!)
            })
        let fullwidthLetters = thread.replacingOccurrences(of: "a", with: "\u{FF41}")
        return [
            ("rollout-2026-10-07T20-59-15-\(thread).jsonl", thread),
            ("rollout-2026-10-07T20-59-15-\(thread).jsonl", "0a0b0c0d-0000-7000-8000-000000000001"),
            ("\(thread).jsonl", thread),
            ("notes.jsonl", thread),
            ("abc.jsonl", thread),
            ("rollout-\(thread.uppercased()).jsonl", thread.uppercased()),
            ("rollout-\(fullwidth).jsonl", fullwidth),
            ("rollout-é\(thread).jsonl", thread),
            (
                "rollout-\(thread.replacingOccurrences(of: "a", with: "g")).jsonl",
                thread.replacingOccurrences(of: "a", with: "g")
            ),
            ("rollout-\(thread).tar.jsonl", thread),
            ("rollout-\(thread) .jsonl", thread),
            (
                "rollout-\(thread.replacingOccurrences(of: "-", with: "")).jsonl",
                thread.replacingOccurrences(of: "-", with: "")
            ),
            ("rollout-\(thread)", thread),
            ("rollout-\(fullwidthLetters).jsonl", fullwidthLetters),
            ("rollout-\u{0600}\(thread).jsonl", thread),
        ]
    }

    /// The names the core answers otherwise, none of which Codex writes. Swift's
    /// `Character.isHexDigit` takes fullwidth digits and letters, and the address then carries
    /// them percent-encoded; the core takes ASCII alone. Swift counts the last 36 characters,
    /// the core the last 36 bytes, so a prepended character that joins the thread's first digit
    /// into one character hides the thread from Swift alone.
    private static let knownDifferences: Set<String> = [
        "rollout-０１９a２b３c-４d５e-７f６０-８a９b-０c１d２e３f４a５b.jsonl",
        "rollout-019\u{FF41}2b3c-4d5e-7f60-8\u{FF41}9b-0c1d2e3f4\u{FF41}5b.jsonl",
        "rollout-\u{0600}019a2b3c-4d5e-7f60-8a9b-0c1d2e3f4a5b.jsonl",
    ]

    /// The bridge answers each case itself — a link or an explicit none, never a refusal — and
    /// with what Swift built.
    func testTheCoreAnswersEveryCaseAsSwiftDoes() throws {
        for id in Self.desktopSessionIDs {
            let answer = try XCTUnwrap(DesktopLinkCore.link(.claude(desktopSessionID: id)), id)
            XCTAssertEqual(answer.link, DesktopSessionLink.claude(desktopSessionID: id)?.absoluteString, id)
        }
        var differences: Set<String> = []
        for transcript in Self.transcripts {
            let file = URL(fileURLWithPath: "/Users/someone/.codex/sessions/2026/10/07/\(transcript.fileName)")
            let label = HookCaptureRedactor.label(forRawIdentifier: transcript.labelOf)
            let answer = try XCTUnwrap(
                DesktopLinkCore.link(
                    .codex(transcriptStem: file.deletingPathExtension().lastPathComponent, sessionLabel: label)))
            if answer.link != DesktopSessionLink.codex(transcript: file, sessionLabel: label)?.absoluteString {
                differences.insert(transcript.fileName)
            }
        }
        XCTAssertEqual(differences, Self.knownDifferences)
    }

    func testEveryLinkIsWhatWasRecorded() throws {
        let recording = Recording(
            claude: Self.desktopSessionIDs.map {
                ClaudeCase(desktopSessionID: $0, link: DesktopSessionLink.claude(desktopSessionID: $0)?.absoluteString)
            },
            codex: Self.transcripts.map { transcript in
                let file = URL(fileURLWithPath: "/Users/someone/.codex/sessions/2026/10/07/\(transcript.fileName)")
                let label = HookCaptureRedactor.label(forRawIdentifier: transcript.labelOf)
                return CodexCase(
                    fileName: transcript.fileName, stem: file.deletingPathExtension().lastPathComponent,
                    sessionLabel: label,
                    link: DesktopSessionLink.codex(transcript: file, sessionLabel: label)?.absoluteString)
            })
        let encoder = JSONEncoder()
        encoder.outputFormatting = [.prettyPrinted, .sortedKeys, .withoutEscapingSlashes]
        let bytes = try encoder.encode(recording)
        if recordsFixtures(of: Self.self) {
            try FileManager.default.createDirectory(
                at: Self.fixture.deletingLastPathComponent(), withIntermediateDirectories: true)
            try bytes.write(to: Self.fixture)
            return
        }
        XCTAssertEqual(
            String(decoding: bytes, as: UTF8.self), String(decoding: try Data(contentsOf: Self.fixture), as: UTF8.self))
    }
}
