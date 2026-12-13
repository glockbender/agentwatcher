import AgentWatchCore
import Foundation
import XCTest

@testable import AgentWatchApp

/// The Swift side of `Fixtures/GitHook/`: the bytes `GitHookInstaller` writes into an agent's
/// profile, which the Rust core's `git_hook_profile` has to write the same way.
///
/// Each case is a profile before (none, for a first install), an action, and the file after,
/// byte for byte. The bundle sits in a scratch folder whose path is written `/ROOT` in the
/// fixtures, so the bytes do not depend on the machine that recorded them.
///
/// `AGENT_WATCH_RECORD_FIXTURES=1 swift test --filter GitHookProfileFixtureTests` writes the
/// fixtures again from the cases below; without it the test compares.
final class GitHookProfileFixtureTests: XCTestCase {
    private static let placeholder = "/ROOT"

    private struct Case: Sendable {
        let name: String
        let action: GitHookInstaller.Action
        /// The profile before, with `/ROOT` for the scratch folder; `nil` when there is no file.
        let before: @Sendable (AgentSource) -> String?
    }

    private static let foreign = """
        {
          "emptyList" : [],
          "emptyObject" : {},
          "hooks" : {
            "PostToolUse" : [],
            "PreToolUse" : [
              {
                "hooks" : [
                  {
                    "command" : "echo user-write-hook",
                    "type" : "command"
                  }
                ],
                "matcher" : "Write"
              }
            ]
          },
          "note" : "café/путь",
          "ratio" : 0.1
        }
        """

    /// What an older version wrote: `/bin/bash` and the quoted path of a bundle that has moved.
    private static func legacy(_ source: AgentSource) -> String {
        let host = source == .codex ? " --host codex" : ""
        return """
            {
              "hooks" : {
                "PreToolUse" : [
                  {
                    "hooks" : [
                      {
                        "command" : "/bin/bash '/ROOT/Old/AgentWatch.app/Contents/Resources/GitProtection/hooks/git-guard.sh'\(host)",
                        "timeout" : 5,
                        "type" : "command"
                      }
                    ],
                    "matcher" : "Bash"
                  }
                ]
              }
            }
            """
    }

    private static let cases: [Case] = [
        Case(name: "install-no-file", action: .install) { _ in nil },
        Case(name: "install-over-foreign", action: .install) { _ in foreign },
        Case(name: "repair-changed-command", action: .install) { legacy($0) },
        // Ours first and a person's group after it: Codex keeps an empty `Bash` group in our
        // place, because it trusts a hook by the position of its group; Claude drops ours.
        Case(name: "remove", action: .remove) { _ in nil },
    ]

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

    func testTheInstallerWritesTheRecordedBytes() throws {
        let record = ProcessInfo.processInfo.environment["AGENT_WATCH_RECORD_FIXTURES"] == "1"
        var installer = GitHookInstaller(bundle: app)
        // Recorded from the Swift edit alone, so that the core is held to Swift's bytes and
        // never to its own; compared through the core, which the app asks first.
        installer.asksTheCore = !record
        for source in AgentSource.allCases {
            for fixture in Self.cases {
                let folder = Self.fixtures.appendingPathComponent(source.rawValue)
                let beforeURL = folder.appendingPathComponent("\(fixture.name).before.json")
                let afterURL = folder.appendingPathComponent("\(fixture.name).after.json")
                let profile = root.appendingPathComponent("\(source.rawValue)-\(fixture.name)")
                let file = profile.appendingPathComponent(source == .claude ? "settings.json" : "hooks.json")
                try FileManager.default.createDirectory(at: profile, withIntermediateDirectories: true)

                var before = fixture.before(source).map { Data($0.utf8) }
                if fixture.name == "remove" {
                    before = try removeBefore(source: source, installer: installer)
                }
                if record {
                    try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
                    if let before { try before.write(to: beforeURL) }
                } else {
                    let recorded =
                        FileManager.default.fileExists(atPath: beforeURL.path) ? try Data(contentsOf: beforeURL) : nil
                    XCTAssertEqual(recorded, before, "\(source) \(fixture.name): the recorded profile before")
                }
                if let before { try localized(before).write(to: file) }

                _ = try installer.apply(fixture.action, source: source, profile: profile)
                let after = generalized(try Data(contentsOf: file))
                if record {
                    try after.write(to: afterURL)
                } else {
                    XCTAssertEqual(
                        String(decoding: after, as: UTF8.self),
                        String(decoding: try Data(contentsOf: afterURL), as: UTF8.self),
                        "\(source) \(fixture.name)")
                }
            }
        }
    }

    /// What the installer's writer makes of what the profiles above do not hold: keys that differ
    /// in case or hold digits, numbers of every size, and control characters in strings. A profile
    /// is a person's file, so any of these can be in it.
    private static let writerProbe = #"""
        {"b":1,"B":2,"a":3,"A":4,"a10":5,"a2":6,"_x":7,"1":8,"é":9,"e":10,"Z":11,"ä":12,
         "$schema":13,"name@market-place":14,"a-b":15,"a.b":16,"a/b":17,"a:b":18,"a b":19,"a_b":20,"A_B":21,
         "a02":22,"aB":23,"Ab":24,"Ä":25,"путь":26,
         "a!b":30,"a\"b":31,"a#b":32,"a$b":33,"a%b":34,"a&b":35,"a'b":36,"a(b":37,"a)b":38,"a*b":39,"a+b":40,
         "a,b":41,"a;b":42,"a<b":43,"a=b":44,"a>b":45,"a?b":46,"a@b":47,"a[b":48,"a\\b":49,"a]b":50,"a^b":51,
         "a`b":52,"a{b":53,"a|b":54,"a}b":55,"a~b":56,
         "numbers":[1.0, 0.5, 100.25, 1e16, 1e17, 1e20, 1e-5, 1e-7, 3e300, -0.0, 12345678901234567, -42, 2.5e-308, true, false, null],
         "strings":["\u0001\b\f\t\r\n", "\u007f", "  ", "😀", "\u0000x", "a\"b\\c/d", "\u000b\u001f"]}

        """#

    /// An integer past what a double holds exactly, apart from the probe above so that the probe
    /// can match byte for byte where this one does not yet.
    private static let bigIntegerProbe = """
        {"number":123456789012345678901}

        """

    /// The installer's own two calls, as `GitHookInstaller.apply` makes them.
    private static func installerWriter(_ data: Data) throws -> Data {
        try JSONSerialization.data(
            withJSONObject: JSONSerialization.jsonObject(with: data),
            options: [.prettyPrinted, .sortedKeys, .withoutEscapingSlashes])
    }

    func testTheWriterFormOfKeysNumbersAndStrings() throws {
        try compareWriter(probe: "probe", input: Self.writerProbe, writer: Self.installerWriter)
    }

    func testTheWriterFormOfAnIntegerPastADouble() throws {
        try compareWriter(probe: "big-integer", input: Self.bigIntegerProbe, writer: Self.installerWriter)
    }

    /// The probe's keys through `JSONEncoder`, the writer Agent Watch uses for the files it owns
    /// itself, which sorts keys by a rule of its own.
    func testTheEncoderOrderOfTheSameKeys() throws {
        let keys = try XCTUnwrap(JSONSerialization.jsonObject(with: Data(Self.writerProbe.utf8)) as? [String: Any])
            .keys.filter { $0 != "numbers" && $0 != "strings" }
        let input = try JSONSerialization.data(
            withJSONObject: Dictionary(uniqueKeysWithValues: keys.map { ($0, 1) }),
            options: [.sortedKeys, .withoutEscapingSlashes])
        try compareWriter(probe: "encoder-keys", input: String(decoding: input, as: UTF8.self) + "\n") { data in
            let encoder = JSONEncoder()
            encoder.outputFormatting = [.prettyPrinted, .sortedKeys]
            return try encoder.encode(JSONDecoder().decode([String: Int].self, from: data))
        }
    }

    private func compareWriter(probe: String, input: String, writer: (Data) throws -> Data) throws {
        let folder = Self.fixtures.appendingPathComponent("writer")
        let beforeURL = folder.appendingPathComponent("\(probe).before.json")
        let afterURL = folder.appendingPathComponent("\(probe).after.json")
        let before = Data(input.utf8)
        let after = try writer(before)
        if ProcessInfo.processInfo.environment["AGENT_WATCH_RECORD_FIXTURES"] == "1" {
            try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
            try before.write(to: beforeURL)
            try after.write(to: afterURL)
        } else {
            XCTAssertEqual(try Data(contentsOf: beforeURL), before, "the recorded input")
            XCTAssertEqual(
                String(decoding: after, as: UTF8.self), String(decoding: try Data(contentsOf: afterURL), as: UTF8.self))
        }
    }

    /// Our group as the installer writes it, followed by a person's own `Bash` group.
    private func removeBefore(source: AgentSource, installer: GitHookInstaller) throws -> Data {
        let profile = root.appendingPathComponent("\(source.rawValue)-remove-seed")
        _ = try installer.apply(.install, source: source, profile: profile)
        let file = profile.appendingPathComponent(source == .claude ? "settings.json" : "hooks.json")
        var root = try XCTUnwrap(JSONSerialization.jsonObject(with: Data(contentsOf: file)) as? [String: Any])
        var events = try XCTUnwrap(root["hooks"] as? [String: Any])
        var groups = try XCTUnwrap(events["PreToolUse"] as? [[String: Any]])
        groups.append(["matcher": "Bash", "hooks": [["type": "command", "command": "echo user-bash-hook"]]])
        events["PreToolUse"] = groups
        root["hooks"] = events
        let data = try JSONSerialization.data(
            withJSONObject: root, options: [.prettyPrinted, .sortedKeys, .withoutEscapingSlashes])
        return generalized(data)
    }

    private func generalized(_ data: Data) -> Data {
        Data(String(decoding: data, as: UTF8.self).replacingOccurrences(of: root.path, with: Self.placeholder).utf8)
    }

    private func localized(_ data: Data) -> Data {
        Data(String(decoding: data, as: UTF8.self).replacingOccurrences(of: Self.placeholder, with: root.path).utf8)
    }

    private static let fixtures = URL(fileURLWithPath: #filePath)
        .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
        .appendingPathComponent("Fixtures/GitHook")
}
