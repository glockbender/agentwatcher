import XCTest

@testable import AgentWatchApp

/// What may be written into a script for Ghostty and then typed into a person's shell.
final class GhosttyScriptingTests: XCTestCase {
    func testOnlyALineBothReadAsPlainTextIsTyped() {
        for line in [
            "claude attach 3345bfdf",
            "env CLAUDE_CONFIG_DIR='/Users/someone/Мои агенты/$(x); .claude-work' claude attach 3345bfdf",
        ] {
            XCTAssertTrue(GhosttyScripting.isTypeable(line), line)
        }
        for line in [
            "", "claude; ls", "claude $(ls)", "claude /tmp", "claude 'open", "claude 'a\"b'", "claude 'a\\b'",
            "claude 'a!b'", "claude 'a\u{1B}b'", "claude 'a\tb'", "claude 'a\nb'", "claude 'a\u{2028}b'",
            "claude 'a'\\''b'", String(repeating: "a", count: 1024),
        ] {
            XCTAssertFalse(GhosttyScripting.isTypeable(line), line)
        }
    }
}
