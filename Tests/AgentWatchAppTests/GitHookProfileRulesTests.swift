import AgentWatchCore
import AgentWatchCoreBridge
import Foundation
import XCTest

@testable import AgentWatchApp

/// The core's edit of Git protection's hook (`git_hook_profile`) against the edit the app makes
/// itself of a profile the core does not read: the same profile, the same action and the same agent
/// give the same bytes, the same state and the same refusal. `GitHookProfileFixtureTests` holds a
/// few cases byte for byte; these are the shapes a person's profile can take around them.
final class GitHookProfileRulesTests: XCTestCase {
    private var root: URL!
    private var app: URL!

    override func setUpWithError() throws {
        root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        app = root.appendingPathComponent("Agent Watch's Test.app")
        for name in ["Contents/Resources/GitProtection/hooks/git-guard.sh", "Contents/MacOS/AgentWatchGit"] {
            let file = app.appendingPathComponent(name)
            try FileManager.default.createDirectory(
                at: file.deletingLastPathComponent(), withIntermediateDirectories: true)
            let content =
                name.hasSuffix("/git-guard.sh")
                ? "#!/bin/bash\n[[ \"$1\" == --check ]] && echo agent-watch-git-hook-ok\n" : "# Test fixture\n"
            try Data(content.utf8).write(to: file)
            try FileManager.default.setAttributes([.posixPermissions: 0o700], ofItemAtPath: file.path)
        }
    }

    override func tearDownWithError() throws {
        try? FileManager.default.removeItem(at: root)
    }

    /// Commands as a profile would hold them, written as JSON strings.
    private struct Commands {
        let current: String
        let legacy: String
        let movedCurrent: String
        let movedLegacy: String
        let other = "echo user-bash-hook"
    }

    private func commands(_ source: AgentSource) throws -> Commands {
        var swift = GitHookInstaller(bundle: app)
        swift.asksTheCore = false
        let profile = root.appendingPathComponent("seed-\(source.rawValue)")
        _ = try swift.apply(.install, source: source, profile: profile)
        let file = profile.appendingPathComponent(source == .claude ? "settings.json" : "hooks.json")
        let document = try XCTUnwrap(JSONSerialization.jsonObject(with: Data(contentsOf: file)) as? [String: Any])
        let events = try XCTUnwrap(document["hooks"] as? [String: Any])
        let groups = try XCTUnwrap(events["PreToolUse"] as? [[String: Any]])
        let entries = try XCTUnwrap(groups.first?["hooks"] as? [[String: Any]])
        let current = try XCTUnwrap(entries.first?["command"] as? String)
        let suffix = "/Contents/Resources/GitProtection/hooks/git-guard.sh"
        let host = source == .codex ? " --host codex" : ""
        return Commands(
            current: current,
            legacy: "/bin/bash " + ShellWord.quoted(app.path + suffix) + host,
            movedCurrent: current.replacingOccurrences(of: app.path, with: "/Users/me/Elsewhere/Agent Watch Beta.app"),
            movedLegacy: "/bin/bash " + ShellWord.quoted("/Old/AgentWatch.app" + suffix) + host)
    }

    private static func quoted(_ text: String) -> String {
        let encoder = JSONEncoder()
        encoder.outputFormatting = .withoutEscapingSlashes
        return (try? String(decoding: encoder.encode(text), as: UTF8.self)) ?? "\"\""
    }

    private static func group(_ command: String, timeout: String = "10", extra: String = "", matcher: String = "Bash")
        -> String
    {
        #"{"matcher": "\#(matcher)", "hooks": [{"type": "command", "command": \#(quoted(command)), "timeout": \#(timeout)\#(extra)}]}"#
    }

    private static func profile(_ groups: [String], besides: String = "") -> String {
        #"{\#(besides)"hooks": {"PostToolUse": [], "PreToolUse": [\#(groups.joined(separator: ", "))]}}"#
    }

    /// Foreign content the core writes as Foundation does. Keys outside ASCII and a minus zero
    /// are cases of their own: the core leaves them to Foundation.
    private static let foreign = #"""
        "b":1,"B":2,"a10":5,"a2":6,"Z":11,"a/b":17,"a\"b":31,
        "numbers":[1.0, 0.5, 1e-5, 1e-7, 1e16, 1e17, 12345678901234567, -42, 2.5e-308, true, null],
        "strings":["\u0001\b\f\t\r\n", "\u007f", "😀", "a\"b\\c/d", "\u000b\u001f"],
        """#

    private func cases(_ source: AgentSource) throws -> [(String, String?)] {
        let c = try commands(source)
        let mine = Self.group(c.other)
        let deep = String(repeating: "[", count: 200) + String(repeating: "]", count: 200)
        return [
            ("no file", nil),
            ("an empty file", ""),
            ("a file cut mid-write", #"{"hooks": "#),
            ("a list", "[]"),
            ("hooks as a list", #"{"hooks": []}"#),
            ("hooks as null", #"{"hooks": null}"#),
            ("PreToolUse as an object", #"{"hooks": {"PreToolUse": {}}}"#),
            ("a number among the groups", #"{"hooks": {"PreToolUse": [1]}}"#),
            ("a group whose hooks are text", #"{"hooks": {"PreToolUse": [{"hooks": "x"}]}}"#),
            ("an empty object", "{}"),
            ("only a person's hook", Self.profile([mine])),
            ("ours as written now", Self.profile([Self.group(c.current)])),
            ("ours with the timeout as 10.0", Self.profile([Self.group(c.current, timeout: "10.0")])),
            ("ours with another timeout", Self.profile([Self.group(c.current, timeout: "5")])),
            (
                "ours without a timeout",
                #"{"hooks": {"PreToolUse": [{"matcher": "Bash", "hooks": [{"type": "command", "command": \#(Self.quoted(c.current))}]}]}}"#
            ),
            ("ours in the old form", Self.profile([Self.group(c.legacy, timeout: "5")])),
            ("ours from a moved bundle", Self.profile([Self.group(c.movedCurrent)])),
            ("ours from a moved bundle in the old form", Self.profile([Self.group(c.movedLegacy)])),
            ("ours first, a person's after", Self.profile([Self.group(c.current), mine])),
            ("a person's first, ours after", Self.profile([mine, Self.group(c.legacy)])),
            ("two copies of ours", Self.profile([Self.group(c.current), mine, Self.group(c.legacy)])),
            ("ours with a key added to the entry", Self.profile([Self.group(c.current, extra: #", "x": 1"#)])),
            ("ours under another matcher", Self.profile([Self.group(c.current, matcher: "Write")])),
            (
                "ours with a key added to the group",
                #"{"hooks": {"PreToolUse": [{"matcher": "Bash", "note": "mine", "hooks": [{"type": "command", "command": \#(Self.quoted(c.current))}]}]}}"#
            ),
            (
                "ours beside a person's in one group",
                #"{"hooks": {"PreToolUse": [{"matcher": "Bash", "hooks": [{"type": "command", "command": \#(Self.quoted(c.current))}, {"type": "command", "command": "mine"}]}]}}"#
            ),
            (
                "ours as a prompt",
                #"{"hooks": {"PreToolUse": [{"matcher": "Bash", "hooks": [{"type": "prompt", "command": \#(Self.quoted(c.current))}]}]}}"#
            ),
            ("foreign keys, numbers and strings", Self.profile([mine, Self.group(c.legacy)], besides: Self.foreign)),
            ("a byte order mark", "\u{FEFF}" + Self.profile([Self.group(c.legacy)])),
            ("hooks written twice", #"{"hooks": {"PreToolUse": [\#(Self.group(c.legacy))]}, "hooks": 1}"#),
            ("a whole number past every integer", Self.profile([mine], besides: #""n": 123456789012345678901, "#)),
            ("a whole number past every integer with an exponent", Self.profile([mine], besides: #""n": 1e21, "#)),
            (
                "a line nested deeper than the core reads",
                Self.profile([Self.group(c.legacy)], besides: #""deep": \#(deep), "#)
            ),
            ("null alone", "null"), ("a number alone", "7"), ("text alone", #""x""#), ("true alone", "true"),
            ("UTF-16", Self.profile([Self.group(c.legacy)])),
            ("an empty PreToolUse", #"{"hooks": {"PreToolUse": []}}"#),
            ("PreToolUse as null", #"{"hooks": {"PreToolUse": null}}"#),
            (
                "ours beside a number in the entries",
                #"{"hooks": {"PreToolUse": [{"matcher": "Bash", "hooks": [{"type": "command", "command": \#(Self.quoted(c.current))}, 1]}]}}"#
            ),
            (
                "a command as a number",
                #"{"hooks": {"PreToolUse": [{"matcher": "Bash", "hooks": [{"type": "command", "command": 5}]}]}}"#
            ),
            (
                "a type as true",
                #"{"hooks": {"PreToolUse": [{"matcher": "Bash", "hooks": [{"type": true, "command": \#(Self.quoted(c.current))}]}]}}"#
            ),
            (
                "a matcher as a number",
                Self.profile([Self.group(c.current, matcher: "x").replacingOccurrences(of: #""x""#, with: "1")])
            ),
            (
                "the command written twice in the entry",
                Self.profile([Self.group(c.current, extra: #", "command": "other""#)])
            ),
            (
                "the matcher written twice in the group",
                Self.profile([
                    Self.group(c.current).replacingOccurrences(
                        of: #"{"matcher": "Bash", "#, with: #"{"matcher": "Bash", "matcher": "Write", "#)
                ])
            ),
            (
                "Czech and Polish keys",
                Self.profile([mine], besides: #""čtečka": 1, "dom": 2, "łąka": 3, "lis": 4, "śnieg": 5, "sok": 6, "#)
            ),
            ("German keys", Self.profile([mine], besides: #""größe": 1, "grot": 2, "Straße": 3, "strasse": 4, "#)),
            ("Russian keys with ё", Self.profile([mine], besides: #""ёлка": 1, "яблоко": 2, "ель": 3, "Ёж": 4, "#)),
            (
                "Greek, CJK and emoji keys",
                Self.profile([mine], besides: #""αβ": 1, "ωμέγα": 2, "日本": 3, "中文": 4, "😀": 5, "ﬁle": 6, "file": 7, "#)
            ),
            ("é composed and decomposed", Self.profile([mine], besides: "\"\u{E9}\": 1, \"e\u{301}\": 2, ")),
            ("minus zero as a whole number", Self.profile([mine], besides: #""z": -0, "#)),
            ("a fraction longer than a double", Self.profile([mine], besides: #""f": 0.12345678901234567890123, "#)),
            (
                "ASCII keys in mixed case and signs",
                Self.profile(
                    [mine],
                    besides:
                        #""Aa": 1, "ab": 2, "aB": 3, "AB": 4, "a-b": 5, "ab-": 6, "a_b": 7, "a b": 8, "Ab1": 9, "ab10": 10, "AB2": 11, "#
                )
            ),
            (
                "fractions of 16 digits",
                Self.profile([mine], besides: #""f": 0.1234567890123456, "g": 1.000000000000001, "#)
            ),
            (
                "fractions of 17 digits",
                Self.profile(
                    [mine], besides: #""f": 0.12345678901234567, "g": 0.30000000000000004, "h": 1.0000000000000002, "#)
            ),
            (
                "fractions of 18 digits",
                Self.profile([mine], besides: #""f": 0.123456789012345678, "g": 123456789.123456789, "#)
            ),
            (
                "a long fraction that is a short double",
                Self.profile([mine], besides: #""f": 0.50000000000000000000, "g": 1.0e0, "h": 1E2, "#)
            ),
            (
                "integers at the edges",
                Self.profile(
                    [mine],
                    besides:
                        #""a": 9223372036854775807, "b": 9223372036854775808, "c": 18446744073709551615, "d": -9223372036854775808, "e": -9223372036854775809, "#
                )
            ),
        ]
    }

    /// The bytes the core does not take as Foundation does; the app edits them itself.
    private static let notRead: Set = [
        "an empty file", "a file cut mid-write", "a whole number past every integer",
        "a whole number past every integer with an exponent",
        "a line nested deeper than the core reads",
        "null alone", "a number alone", "text alone", "true alone", "UTF-16",
        "Czech and Polish keys", "German keys", "Russian keys with ё", "Greek, CJK and emoji keys",
        "é composed and decomposed", "minus zero as a whole number", "a fraction longer than a double",
        "fractions of 18 digits", "integers at the edges",
    ]

    private enum Outcome: Equatable {
        /// The state, the file after, and whether the file was written.
        case done(GitHookInstaller.State, String?, Bool)
        case failed(String)
    }

    private static func bytes(_ text: String, utf16: Bool) -> Data {
        utf16 ? text.data(using: .utf16) ?? Data() : Data(text.utf8)
    }

    private func run(
        _ installer: GitHookInstaller, _ action: GitHookInstaller.Action, _ source: AgentSource, on text: String?,
        utf16: Bool, in name: String
    ) throws -> Outcome {
        let profile = root.appendingPathComponent(name)
        try FileManager.default.createDirectory(at: profile, withIntermediateDirectories: true)
        let file = profile.appendingPathComponent(source == .claude ? "settings.json" : "hooks.json")
        if let text { try Self.bytes(text, utf16: utf16).write(to: file) }
        defer { try? FileManager.default.removeItem(at: profile) }
        // An atomic write replaces the file, so its number tells a rewrite from a file left alone.
        func identity() -> Int? {
            (try? FileManager.default.attributesOfItem(atPath: file.path))?[.systemFileNumber] as? Int
        }
        let before = identity()
        do {
            let state = try installer.apply(action, source: source, profile: profile)
            let after = (try? Data(contentsOf: file)).map { String(decoding: $0, as: UTF8.self) }
            return .done(state, after?.replacingOccurrences(of: profile.path, with: "/PROFILE"), identity() != before)
        } catch {
            return .failed(error.localizedDescription.replacingOccurrences(of: profile.path, with: "/PROFILE"))
        }
    }

    func testTheCoreEditsAProfileAsTheAppDoes() throws {
        let core = GitHookInstaller(bundle: app)
        var swift = GitHookInstaller(bundle: app)
        swift.asksTheCore = false
        for source in AgentSource.allCases {
            for (said, text) in try cases(source) {
                let utf16 = said == "UTF-16"
                for action in [GitHookInstaller.Action.status, .install, .remove] {
                    let label = "\(source) \(action) \(said)"
                    // The question the app sends, so that a profile the core does not read cannot
                    // pass for one it edits.
                    let answer = core.askTheCore(
                        text.map { Self.bytes($0, utf16: utf16) }, action: action, source: source)
                    XCTAssertNotNil(answer, label)
                    XCTAssertEqual(answer == .notRead, Self.notRead.contains(said), label)
                    XCTAssertEqual(
                        try run(core, action, source, on: text, utf16: utf16, in: "core"),
                        try run(swift, action, source, on: text, utf16: utf16, in: "swift"), label)
                }
            }
        }
    }
}
