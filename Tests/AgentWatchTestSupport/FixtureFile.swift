import AgentWatchCore
import Foundation
import XCTest

/// The repository's `Fixtures/` folder as the tests that record into it see it: where a file is,
/// the JSON it is written in, and the choice between writing it and comparing with it.
///
/// The Rust side compares its own output with the same bytes, so these are not each test's to
/// choose: a test that wrote its file another way would hold the core to a form nobody else does.
public enum FixtureFile {
    /// The repository's root. This file is `Tests/AgentWatchTestSupport/FixtureFile.swift`.
    public static let repository = URL(fileURLWithPath: #filePath)
        .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()

    /// `Fixtures/<path>` in the repository.
    public static func url(_ path: String) -> URL {
        repository.appendingPathComponent("Fixtures/\(path)")
    }

    /// The hook sender, which is the Rust one in `native/sender`: `task build-sender` builds it
    /// into Cargo's target folder, `.build/devtool` unless `CARGO_TARGET_DIR` says otherwise.
    public static var sender: URL {
        let target = ProcessInfo.processInfo.environment["CARGO_TARGET_DIR"].flatMap { $0.isEmpty ? nil : $0 }
        let folder =
            target.map { $0.hasPrefix("/") ? URL(fileURLWithPath: $0) : repository.appendingPathComponent($0) }
            ?? repository.appendingPathComponent(".build/devtool")
        return folder.appendingPathComponent("debug/agent-watch-send")
    }

    /// The JSON a fixture is written in: indented, keys sorted, `/` left as it is. A new encoder
    /// each time, because one shared between tests running at once would be shared state.
    public static func encoder() -> JSONEncoder {
        let encoder = JSONEncoder()
        encoder.outputFormatting = [.prettyPrinted, .sortedKeys, .withoutEscapingSlashes]
        return encoder
    }

    /// Writes `bytes` to `url` when this run records the fixtures of `testCase`, and answers `nil`;
    /// otherwise answers the text recorded there, for the test to compare with.
    public static func recorded(_ bytes: Data, at url: URL, of testCase: AnyClass) throws -> String? {
        try recordedBytes(bytes, at: url, of: testCase).map { String(decoding: $0, as: UTF8.self) }
    }

    private static func recordedBytes(_ bytes: Data, at url: URL, of testCase: AnyClass) throws -> Data? {
        if recordsFixtures(of: testCase) {
            try FileManager.default.createDirectory(
                at: url.deletingLastPathComponent(), withIntermediateDirectories: true)
            try bytes.write(to: url)
            return nil
        }
        return try Data(contentsOf: url)
    }

    /// Records `bytes`, or checks they are the recorded ones. Compared byte for byte, as the Rust
    /// side compares them: two texts that differ only in how an accent is composed are equal to
    /// Swift, and a file is not. A mismatch shows both texts.
    public static func assertRecorded(
        _ bytes: Data, at url: URL, of testCase: AnyClass, _ message: String = "",
        file: StaticString = #filePath, line: UInt = #line
    ) throws {
        guard let recorded = try recordedBytes(bytes, at: url, of: testCase) else { return }
        assertSameBytes(bytes, recorded, message, file: file, line: line)
    }

    /// Records what the Swift rules make, or checks that they and the core each make the recorded
    /// text. `core` is not asked while recording: the fixture is Swift's, never the core's.
    public static func assertRecorded(
        swift: Data, core: () throws -> Data, at url: URL, of testCase: AnyClass,
        swiftLabel: String = "the Swift rules", coreLabel: String = "the core",
        file: StaticString = #filePath, line: UInt = #line
    ) throws {
        guard let recorded = try recordedBytes(swift, at: url, of: testCase) else { return }
        assertSameBytes(swift, recorded, swiftLabel, file: file, line: line)
        assertSameBytes(try core(), recorded, coreLabel, file: file, line: line)
    }

    private static func assertSameBytes(
        _ bytes: Data, _ recorded: Data, _ message: String, file: StaticString, line: UInt
    ) {
        XCTAssertEqual(
            bytes, recorded,
            "\(message):\n\(String(decoding: bytes, as: UTF8.self))\n≠ recorded\n\(String(decoding: recorded, as: UTF8.self))",
            file: file, line: line)
    }

    /// The sessions `WidgetTextFixtureTests` records in `Fixtures/WidgetText/sessions.json`, which
    /// the other tests of a row draw from.
    public static func widgetTextSessions() throws -> [SessionSnapshot] {
        struct Memory: Decodable { let sessions: [SessionSnapshot] }
        return try JSONDecoder().decode(Memory.self, from: Data(contentsOf: url("WidgetText/sessions.json")))
            .sessions
    }
}
