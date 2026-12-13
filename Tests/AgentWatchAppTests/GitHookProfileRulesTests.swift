import AgentWatchCore
import AgentWatchCoreBridge
import Foundation
import XCTest

@testable import AgentWatchApp

/// The core's edit of Git protection's hook (`git_hook_profile`) against the Swift edit it
/// replaced: the same profile, the same action and the same agent give the same bytes, the same
/// state and the same refusal. `GitHookProfileFixtureTests` holds a few cases byte for byte;
/// these are the shapes a person's profile can take around them.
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

    /// Foreign content the write has to carry as Foundation writes it.
    private static let foreign = #"""
        "b":1,"B":2,"a10":5,"a2":6,"é":9,"Z":11,"путь":26,"a/b":17,"a\"b":31,
        "numbers":[1.0, 0.5, 1e-5, 1e-7, 1e16, 1e17, -0.0, 12345678901234567, -42, 2.5e-308, true, null],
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
        ]
    }

    /// The bytes the core does not take as Foundation does; the app edits them itself.
    private static let notRead: Set = [
        "an empty file", "a file cut mid-write", "a whole number past every integer",
        "a whole number past every integer with an exponent",
        "a line nested deeper than the core reads",
    ]

    private enum Outcome: Equatable {
        case done(GitHookInstaller.State, String?)
        case failed(String)
    }

    private func run(
        _ installer: GitHookInstaller, _ action: GitHookInstaller.Action, _ source: AgentSource, on text: String?,
        in name: String
    )
        throws -> Outcome
    {
        let profile = root.appendingPathComponent(name)
        try FileManager.default.createDirectory(at: profile, withIntermediateDirectories: true)
        let file = profile.appendingPathComponent(source == .claude ? "settings.json" : "hooks.json")
        if let text { try Data(text.utf8).write(to: file) }
        defer { try? FileManager.default.removeItem(at: profile) }
        do {
            let state = try installer.apply(action, source: source, profile: profile)
            let after = (try? Data(contentsOf: file)).map { String(decoding: $0, as: UTF8.self) }
            return .done(state, after?.replacingOccurrences(of: profile.path, with: "/PROFILE"))
        } catch {
            return .failed(error.localizedDescription.replacingOccurrences(of: profile.path, with: "/PROFILE"))
        }
    }

    func testTheCoreEditsAProfileAsTheAppDid() throws {
        let core = GitHookInstaller(bundle: app)
        var swift = GitHookInstaller(bundle: app)
        swift.asksTheCore = false
        for source in AgentSource.allCases {
            for (said, text) in try cases(source) {
                for action in [GitHookInstaller.Action.status, .install, .remove] {
                    let label = "\(source) \(action) \(said)"
                    let answer = GitHookInstaller.askTheCore(
                        text.map { Data($0.utf8) }, action: action, source: source,
                        command: try commands(source).current, isOurCommand: { _ in false })
                    XCTAssertNotNil(answer, label)
                    XCTAssertEqual(answer == .notRead, Self.notRead.contains(said), label)
                    XCTAssertEqual(
                        try run(core, action, source, on: text, in: "core"),
                        try run(swift, action, source, on: text, in: "swift"), label)
                }
            }
        }
    }
}
