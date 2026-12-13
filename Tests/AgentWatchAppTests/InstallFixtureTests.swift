import AgentWatchCore
import AgentWatchTestSupport
import XCTest

@testable import AgentWatchApp

/// The bytes the hook installer writes: the Claude plugin's manifest and `hooks.json`, and Codex's
/// `hooks.json` installed over somebody else's, with the sender at `/A/AgentWatchSend` and every
/// hook. The core reads the same files and writes the same bytes
/// (`native/core/tests/agent_install.rs`); both writers ship, so each is held to the one file.
/// `AGENT_WATCH_RECORD_FIXTURES=InstallFixtureTests swift test --filter InstallFixtureTests` writes
/// them again from this installer.
@MainActor
final class InstallFixtureTests: XCTestCase {
    private static let fixtures = URL(fileURLWithPath: #filePath)
        .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
        .appendingPathComponent("Fixtures/Install")

    func testTheInstallerWritesTheRecordedBytes() throws {
        let home = FileManager.default.temporaryDirectory
            .appendingPathComponent("install-fixture-\(UUID().uuidString)", isDirectory: true)
        defer { try? FileManager.default.removeItem(at: home) }
        let installer = ToolingInstaller(home: home)
        let codexHooks = installer.hooksPath(for: .codex)
        try FileManager.default.createDirectory(
            at: codexHooks.deletingLastPathComponent(), withIntermediateDirectories: true)
        try Data(contentsOf: Self.fixtures.appendingPathComponent("codex-hooks-before.json")).write(to: codexHooks)

        let sender = "/A/AgentWatchSend"
        try installer.installHooks(for: .claude, senderPath: sender, hooks: ToolingHooks.hooks(for: .claude))
        try installer.installHooks(for: .codex, senderPath: sender, hooks: ToolingHooks.hooks(for: .codex))

        let claudeHooks = installer.hooksPath(for: .claude)
        let written = [
            "claude-plugin-manifest.json": claudeHooks.deletingLastPathComponent().deletingLastPathComponent()
                .appendingPathComponent(".claude-plugin/plugin.json"),
            "claude-plugin-hooks.json": claudeHooks,
            "codex-hooks-after.json": codexHooks,
        ]
        for (name, url) in written.sorted(by: { $0.key < $1.key }) {
            let bytes = try Data(contentsOf: url)
            let fixture = Self.fixtures.appendingPathComponent(name)
            if recordsFixtures(of: Self.self) {
                try bytes.write(to: fixture)
                continue
            }
            let recorded = try Data(contentsOf: fixture)
            XCTAssertEqual(
                bytes, recorded,
                "\(name):\n\(String(decoding: bytes, as: UTF8.self))\n≠\n\(String(decoding: recorded, as: UTF8.self))")
        }
    }
}
