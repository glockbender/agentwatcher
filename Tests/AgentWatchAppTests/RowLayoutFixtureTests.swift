import AgentWatchCore
import AgentWatchTestSupport
import Foundation
import XCTest

@testable import AgentWatchApp

/// The Swift side of `Fixtures/RowLayout/`: what this app writes into the settings file for the
/// row's template, what it reads back from files written by hand, and which characters it
/// trims from a piece of a list. The Rust core's `widget_row` reads and writes the same keys and
/// checks itself against these files.
///
/// Recorded on macOS 27.2 by the Swift reader and writer, before they moved to the core (step
/// 3.1 of the Windows plan): since then the app reads and writes through the core, and the
/// fixtures say what it did on its own.
/// `AGENT_WATCH_RECORD_FIXTURES=RowLayoutFixtureTests swift test --filter
/// RowLayoutFixtureTests` writes them again — from the core now, which is no longer a check.
final class RowLayoutFixtureTests: XCTestCase {
    private static let fixtures = URL(fileURLWithPath: #filePath)
        .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
        .appendingPathComponent("Fixtures/RowLayout")

    private var record: Bool {
        recordsFixtures(of: Self.self)
    }

    /// The settings file of a first launch, then the same file after the Rows page chose a
    /// template: the bytes `PreferenceFile` writes.
    func testTheSettingsFileHoldsTheRecordedTemplate() throws {
        let folder = FileManager.default.temporaryDirectory
            .appendingPathComponent("AgentWatchRowLayout.\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        addTeardownBlock { try? FileManager.default.removeItem(at: folder) }
        let file = folder.appendingPathComponent("settings.json")
        let preferences = PreferenceFile(directoryURL: folder)
        let store = RowLayoutStore(preferences: preferences)

        preferences.seed(store.defaultValues)
        try compare(try Data(contentsOf: file), with: "seeded.json")

        store.setLayout(Self.chosen)
        try compare(try Data(contentsOf: file), with: "chosen.json")
    }

    /// Settings files written by hand, and the template this app reads from each. One case is the
    /// stated difference: a comma before a combining mark separated nothing in Swift, which read
    /// the line as graphemes, and separates the pieces in the core.
    func testTheTemplatesReadFromHandWrittenFilesAreTheRecordedOnes() throws {
        var reads: [Read] = []
        for settings in Self.handWritten {
            let preferences = try isolatedPreferences()
            preferences.replace(settings)
            reads.append(Read(settings: settings, layout: Spelled(RowLayoutStore(preferences: preferences).layout)))
        }
        if record {
            try compare(try Self.encoder.encode(reads), with: "reads.json")
            return
        }
        let recorded = try JSONDecoder().decode(
            [Read].self, from: Data(contentsOf: Self.fixtures.appendingPathComponent("reads.json")))
        XCTAssertEqual(recorded.map(\.settings), reads.map(\.settings))
        for (swift, core) in zip(recorded, reads) {
            if swift.settings["rowLayout.parts"] == .string("name,\u{301}project,gap") {
                XCTAssertEqual(swift.layout.parts, ["gap"])
                XCTAssertEqual(core.layout.parts, ["name", "gap"])
                continue
            }
            XCTAssertEqual(core, swift, "\(swift.settings)")
        }
    }

    /// Every Unicode scalar `CharacterSet.whitespaces` holds, each checked to be trimmed from
    /// both ends of a piece. Its documentation names the space separators and the tab; what
    /// else it holds only a sweep says.
    func testTheCharactersTrimmedFromAPieceAreTheRecordedOnes() throws {
        var trimmed: [UInt32] = []
        for value in UInt32(0)...0x10FFFF {
            guard let scalar = Unicode.Scalar(value), CharacterSet.whitespaces.contains(scalar) else {
                continue
            }
            let piece = String(scalar) + "name" + String(scalar)
            XCTAssertEqual(piece.trimmingCharacters(in: .whitespaces), "name", String(format: "U+%04X", value))
            trimmed.append(value)
        }
        try compare(try Self.encoder.encode(trimmed), with: "whitespaces.json")
    }

    // MARK: - Cases

    private static let chosen = RowLayout(
        parts: [.lamp, .name, .gap, .branch, .resources],
        flexible: .branch,
        counterKinds: [.shell, .tool],
        nameStyle: .title,
        modelStyle: .effort,
        contextStyle: .both,
        resourceStyle: .processor,
        reservesDismissColumn: true
    )

    private static let handWritten: [[String: JSONValue]] = [
        [:],
        ["rowLayout.parts": .string("lamp,name,gap,timer")],
        ["rowLayout.parts": .string("timer, lamp, name, gap"), "rowLayout.counterKinds": .string("shell, tool")],
        ["rowLayout.parts": .string("timer,usageLimits,name,gap")],
        ["rowLayout.parts": .string(",,timer,, name ,branch,gap,"), "rowLayout.flexible": .string(" branch")],
        ["rowLayout.parts": .string("\ttimer\u{A0},\u{3000}lamp\u{2009},\u{200B}agent,name\n,\rgap")],
        ["rowLayout.parts": .string("name,\u{301}project,gap")],
        ["rowLayout.parts": .string("usageLimits"), "rowLayout.nameStyle": .string("title")],
        ["rowLayout.parts": .string(" , "), "rowLayout.counterKinds": .string("shell")],
        ["rowLayout.parts": .number(1), "rowLayout.reservesDismissColumn": .bool(true)],
        ["rowLayout.parts": .string("counters,gap"), "rowLayout.counterKinds": .string("usageLimits")],
        ["rowLayout.parts": .string("counters,gap"), "rowLayout.counterKinds": .string(",")],
        ["rowLayout.parts": .string("counters,gap"), "rowLayout.counterKinds": .bool(true)],
        [
            "rowLayout.parts": .string("lamp,gap"), "rowLayout.nameStyle": .string("title "),
            "rowLayout.modelStyle": .string("effort"), "rowLayout.contextStyle": .string("Both"),
            "rowLayout.resourceStyle": .string("processor"),
        ],
        ["rowLayout.parts": .string("lamp,gap"), "rowLayout.reservesDismissColumn": .bool(true)],
        ["rowLayout.parts": .string("lamp,gap"), "rowLayout.reservesDismissColumn": .number(1)],
        ["rowLayout.parts": .string("lamp,gap"), "rowLayout.reservesDismissColumn": .string("true")],
        ["rowLayout.parts": .string("lamp,timer,gap,lamp,gap"), "rowLayout.flexible": .string("timer")],
        ["rowLayout.parts": .string("lamp,timer"), "rowLayout.flexible": .string("")],
        [
            "rowLayout.parts": .string("project,model,gap"), "rowLayout.flexible": .string("model"),
            "rowLayout.counterKinds": .string("tool,shell,tool"),
        ],
    ]

    // MARK: - Files

    private struct Read: Codable, Equatable {
        let settings: [String: JSONValue]
        let layout: Spelled
    }

    /// A template as the file spells it, its kinds in the order the row counts them.
    private struct Spelled: Codable, Equatable {
        let parts: [String]
        let flexible: String?
        let counterKinds: [String]
        let nameStyle: String
        let modelStyle: String
        let contextStyle: String
        let resourceStyle: String
        let reservesDismissColumn: Bool

        init(_ layout: RowLayout) {
            parts = layout.parts.map(\.rawValue)
            flexible = layout.flexible?.rawValue
            counterKinds = ActivityKind.allCases.filter(layout.counterKinds.contains).map(\.rawValue)
            nameStyle = layout.nameStyle.rawValue
            modelStyle = layout.modelStyle.rawValue
            contextStyle = layout.contextStyle.rawValue
            resourceStyle = layout.resourceStyle.rawValue
            reservesDismissColumn = layout.reservesDismissColumn
        }
    }

    private static let encoder: JSONEncoder = {
        let encoder = JSONEncoder()
        encoder.outputFormatting = [.prettyPrinted, .sortedKeys, .withoutEscapingSlashes]
        return encoder
    }()

    private func compare(_ bytes: Data, with name: String) throws {
        let url = Self.fixtures.appendingPathComponent(name)
        if record {
            try FileManager.default.createDirectory(at: Self.fixtures, withIntermediateDirectories: true)
            try bytes.write(to: url)
            return
        }
        XCTAssertEqual(
            String(decoding: bytes, as: UTF8.self), String(decoding: try Data(contentsOf: url), as: UTF8.self), name)
    }
}
