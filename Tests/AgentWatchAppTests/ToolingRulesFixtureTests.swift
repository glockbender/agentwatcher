import Foundation
import XCTest

@testable import AgentWatchApp
@testable import AgentWatchCore
@testable import AgentWatchCoreBridge

/// The Swift side of `Fixtures/Tooling/rules.json`: the Tooling page's rules — the agents'
/// sections, the sender note, the empty widget's complaint and the words about hooks. Each case is
/// the question as the core gets it and the answer. The Rust core checks itself against it
/// (`engine_bridge`, `every_tooling_rule_answers_as_swift_did`).
///
/// No folder in the fixture is inside a home folder: Swift writes `~` from the account's home,
/// which differs on every machine. `testFoldersInsideTheHomeAreTitledAlike` checks those live.
///
/// `AGENT_WATCH_RECORD_FIXTURES=1 swift test --filter ToolingRulesFixtureTests` writes it again.
@MainActor
final class ToolingRulesFixtureTests: XCTestCase {
    private static let fixture = URL(fileURLWithPath: #filePath)
        .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
        .appendingPathComponent("Fixtures/Tooling/rules.json")

    /// A home no folder here is in, so the fixture carries no account's path.
    private static let home = "/var/empty/home"

    private indirect enum Value: Encodable {
        case null
        case bool(Bool)
        case string(String)
        case array([Value])
        case object([String: Value])
        case state(ToolingInstallationState)

        static func text(_ text: String?) -> Value { text.map(Value.string) ?? .null }

        func encode(to encoder: any Encoder) throws {
            var container = encoder.singleValueContainer()
            switch self {
            case .null: try container.encodeNil()
            case let .bool(value): try container.encode(value)
            case let .string(value): try container.encode(value)
            case let .array(value): try container.encode(value)
            case let .object(value): try container.encode(value)
            case let .state(value): try container.encode(ToolingCore.StateForm(value))
            }
        }
    }

    private struct Case: Encodable {
        let name: String
        let rule: [String: Value]
        let answer: Value
    }

    private static let states: [(String, ToolingInstallationState)] = [
        ("absent", .absent),
        ("installed", .installed),
        ("unheard", .unheard),
        ("incomplete", .incomplete(missing: ["Stop", "SessionEnd"])),
        ("stale", .stale(senderPaths: ["/Applications/Old.app/Contents/MacOS/AgentWatchSend", "/opt/aw/send"])),
        ("unreadable", .unreadable),
    ]

    private static func rowForm(_ row: ToolingReportRow) -> Value {
        .object([
            "title": .string(row.title),
            "status": row.status.map {
                switch $0 {
                case .running: .string("running")
                case .notRunning: .string("notRunning")
                }
            } ?? .null,
            "state": .string(row.state),
            "details": .array(row.details.map(Value.string)),
            "nextStep": .text(row.nextStep),
            "actions": .array(
                row.actions.map {
                    .object([
                        "title": .string($0.title), "press": pressForm($0.press), "isEnabled": .bool($0.isEnabled),
                        "hint": .text($0.hint),
                    ])
                }),
        ])
    }

    private static func pressForm(_ press: ToolingPress) -> Value {
        switch press {
        case let .defaultHooks(source): .object(["kind": .string("defaultHooks"), "agent": .string(source.rawValue)])
        case let .installHooks(source): .object(["kind": .string("installHooks"), "agent": .string(source.rawValue)])
        case let .idePluginsPage(name):
            .object(["kind": .string("idePluginsPage"), "dataDirectoryName": .string(name)])
        case let .idePluginCheck(name):
            .object(["kind": .string("idePluginCheck"), "dataDirectoryName": .string(name)])
        case let .folderHooks(source, folder):
            .object(["kind": .string("folderHooks"), "agent": .string(source.rawValue), "folder": .string(folder)])
        case let .addFolder(source): .object(["kind": .string("addFolder"), "agent": .string(source.rawValue)])
        case let .forgetFolder(source, folder):
            .object(["kind": .string("forgetFolder"), "agent": .string(source.rawValue), "folder": .string(folder)])
        }
    }

    private static func sectionsForm(_ sections: [ToolingReportSection]) -> Value {
        .array(sections.map { .object(["title": .string($0.title), "rows": .array($0.rows.map(rowForm))]) })
    }

    /// One reading of every agent's folders: the default folder's state and file, and the folders
    /// a person listed.
    private struct Page {
        let name: String
        let defaults: [AgentSource: ToolingInstallationState]
        let folders: [AgentSource: [ToolingFolderReading]]
    }

    private static func listed(
        _ folder: String, _ state: ToolingInstallationState, exists: Bool = true
    ) -> ToolingFolderReading {
        ToolingFolderReading(
            folder: folder, isDefault: false, exists: exists, state: state, hooksPath: "\(folder)/hooks.json")
    }

    private static func defaultReading(_ source: AgentSource, _ state: ToolingInstallationState) -> ToolingFolderReading
    {
        ToolingFolderReading(
            folder: "/var/empty/.\(source.rawValue)", isDefault: true, exists: true, state: state,
            hooksPath: hooksPath(source))
    }

    private static func hooksPath(_ source: AgentSource) -> String {
        "/var/empty/.\(source.rawValue)/hooks/hooks.json"
    }

    private static var pages: [Page] {
        var pages = [
            Page(name: "nothing installed", defaults: [.claude: .absent, .codex: .absent], folders: [:]),
            Page(
                name: "both installed, the default folder listed too",
                defaults: [.claude: .installed, .codex: .unheard],
                folders: [
                    .claude: [defaultReading(.claude, .installed)], .codex: [defaultReading(.codex, .unheard)],
                ]),
        ]
        for (said, state) in states {
            pages.append(
                Page(
                    name: "a listed folder that is \(said)",
                    defaults: [.claude: state, .codex: .installed],
                    folders: [
                        .claude: [listed("/Volumes/Work/.claude", state)],
                        .codex: [listed("/opt/codex-\(said)", state), listed("/srv/codex", .absent)],
                    ]))
            pages.append(
                Page(
                    name: "a listed folder that is not there and \(said)",
                    defaults: [.claude: .absent, .codex: state],
                    folders: [.codex: [listed("/Volumes/Gone/.codex", state, exists: false)]]))
        }
        return pages
    }

    private static func cases() -> [Case] {
        var cases: [Case] = []
        for page in pages {
            let defaults = Dictionary(
                uniqueKeysWithValues: AgentSource.allCases.map { source in
                    (
                        source.rawValue,
                        Value.object([
                            "state": .state(page.defaults[source]!), "hooksPath": .string(hooksPath(source)),
                        ])
                    )
                })
            let folders = Dictionary(
                uniqueKeysWithValues: AgentSource.allCases.map { source in
                    (
                        source.rawValue,
                        Value.array(
                            (page.folders[source] ?? []).map {
                                .object([
                                    "folder": .string($0.folder), "isDefault": .bool($0.isDefault),
                                    "exists": .bool($0.exists), "state": .state($0.state),
                                    "hooksPath": .string($0.hooksPath),
                                ])
                            })
                    )
                })
            let sections = ToolingRules.agentSections(
                hookState: { page.defaults[$0]! }, hooksPath: hooksPath, folders: { page.folders[$0] ?? [] })
            cases.append(
                Case(
                    name: "sections: \(page.name)",
                    rule: [
                        "rule": .string("agentSections"), "defaultFolders": .object(defaults),
                        "folders": .object(folders), "home": .string(home),
                    ],
                    answer: sectionsForm(sections)))
        }
        for tied in [false, true] {
            let path = "/Users/Shared/Agent Watch.app/Contents/MacOS/AgentWatchSend"
            cases.append(
                Case(
                    name: "sender note: \(tied ? "tied to this build" : "a stable link")",
                    rule: [
                        "rule": .string("senderNote"), "senderPath": .string(path), "isTiedToThisBuild": .bool(tied),
                    ],
                    answer: ToolingRules.senderNote(senderPath: path, isTiedToThisBuild: tied).map(rowForm) ?? .null))
        }
        let combinations: [(String, [ToolingInstallationState])] =
            [("no folders", [])] + states.map { ("only \($0.0)", [$0.1]) } + [
                ("installed beside unreadable", [.unreadable, .installed]),
                ("incomplete beside stale", [.stale(senderPaths: ["/gone"]), .incomplete(missing: ["Stop"])]),
                ("unreadable beside stale and unheard", [.unheard, .stale(senderPaths: ["/gone"]), .unreadable]),
                ("stale beside unheard", [.unheard, .stale(senderPaths: ["/gone"])]),
                ("unheard beside absent", [.absent, .unheard]),
                ("absent twice", [.absent, .absent]),
            ]
        for (said, states) in combinations {
            cases.append(
                Case(
                    name: "complaint: \(said)",
                    rule: ["rule": .string("complaint"), "states": .array(states.map(Value.state))],
                    answer: .text(ToolingRules.complaint(states: states))))
        }
        for (said, state) in states {
            cases.append(
                Case(
                    name: "state text: \(said)", rule: ["rule": .string("hookStateText"), "state": .state(state)],
                    answer: .string(ToolingRules.hookStateText(state))))
            cases.append(
                Case(
                    name: "action title: \(said)", rule: ["rule": .string("hookActionTitle"), "state": .state(state)],
                    answer: .text(ToolingRules.hookActionTitle(state: state))))
            cases.append(
                Case(
                    name: "guide connection: \(said)",
                    rule: ["rule": .string("setupConnectionText"), "state": .state(state)],
                    answer: .string(ToolingRules.setupConnectionText(state))))
            for source in AgentSource.allCases {
                for folder in [nil, "/Volumes/Work/.\(source.rawValue)"] {
                    let path = folder.map { "\($0)/hooks.json" } ?? hooksPath(source)
                    cases.append(
                        Case(
                            name: "next step: \(said), \(source.rawValue), \(folder == nil ? "default" : "listed")",
                            rule: [
                                "rule": .string("hookNextStep"), "state": .state(state),
                                "agent": .string(source.rawValue), "path": .string(path), "folder": .text(folder),
                            ],
                            answer: .text(
                                ToolingRules.hookNextStep(state: state, source: source, path: path, folder: folder))))
                }
            }
        }
        for source in AgentSource.allCases {
            for folder in [nil, "/Volumes/Work/.\(source.rawValue)"] {
                cases.append(
                    Case(
                        name: "installed message: \(source.rawValue), \(folder == nil ? "default" : "listed")",
                        rule: [
                            "rule": .string("hooksInstalledMessage"), "agent": .string(source.rawValue),
                            "folder": .text(folder),
                        ],
                        answer: .string(ToolingRules.hooksInstalledMessage(for: source, folder: folder))))
            }
        }
        for path in [nil, "/opt/homebrew/bin/codex"] {
            cases.append(
                Case(
                    name: "agent installation: \(path == nil ? "not found" : "found")",
                    rule: ["rule": .string("agentInstallationText"), "path": .text(path)],
                    answer: .string(ToolingRules.agentInstallationText(path))))
        }
        for shortcut in [nil, "⌥⌘W"] {
            cases.append(
                Case(
                    name: "widget toggle: \(shortcut == nil ? "no shortcut" : "a shortcut")",
                    rule: ["rule": .string("setupWidgetToggleText"), "shortcut": .text(shortcut)],
                    answer: .string(ToolingRules.setupWidgetToggleText(shortcut: shortcut))))
        }
        return cases
    }

    private func recording(swiftRules: Bool) throws -> Data {
        let cases = ToolingRules.$usesSwiftRules.withValue(swiftRules) {
            ToolingRules.$home.withValue(Self.home) { Self.cases() }
        }
        let encoder = JSONEncoder()
        encoder.outputFormatting = [.prettyPrinted, .sortedKeys, .withoutEscapingSlashes]
        return try encoder.encode(cases)
    }

    /// The Swift rules write the fixture; the app's own path, through the core, must give it back.
    func testEveryRuleAnswersWhatWasRecorded() throws {
        let swift = try recording(swiftRules: true)
        if ProcessInfo.processInfo.environment["AGENT_WATCH_RECORD_FIXTURES"] == "1" {
            try FileManager.default.createDirectory(
                at: Self.fixture.deletingLastPathComponent(), withIntermediateDirectories: true)
            try swift.write(to: Self.fixture)
            return
        }
        let recorded = String(decoding: try Data(contentsOf: Self.fixture), as: UTF8.self)
        XCTAssertEqual(String(decoding: swift, as: UTF8.self), recorded, "the Swift rules")
        XCTAssertEqual(String(decoding: try recording(swiftRules: false), as: UTF8.self), recorded, "the core")
    }

    /// A listed folder's title is written from this account's home, which the fixture cannot carry:
    /// the home itself, a folder in it, and one whose name only starts like it (measured on macOS
    /// 27.2: Foundation keeps that one whole, as the core does).
    func testFoldersInsideTheHomeAreTitledAlike() {
        let home = NSHomeDirectory()
        let folders = [home, "\(home)/.codex-work", "\(home)/Projects/.claude", "\(home)-else/.codex", "/opt/.codex"]
        let page = { (swiftRules: Bool) in
            ToolingRules.$usesSwiftRules.withValue(swiftRules) {
                ToolingRules.agentSections(
                    hookState: { _ in .installed }, hooksPath: Self.hooksPath,
                    folders: { _ in folders.map { Self.listed($0, .unheard) } })
            }
        }
        let swift = page(true)
        XCTAssertEqual(page(false), swift)
        XCTAssertTrue(swift[0].rows.contains { $0.title == "Hooks in ~/.codex-work" }, "\(swift[0].rows.map(\.title))")
    }

    /// The core answers itself, not through the fallback.
    func testTheCoreAnswersEachRule() {
        XCTAssertEqual(ToolingCore.hookStateText(.absent), "Not installed")
        XCTAssertEqual(ToolingCore.complaint(states: [.installed]), .some(nil))
        XCTAssertNotNil(
            ToolingCore.agentSections(
                defaultFolders: Dictionary(
                    uniqueKeysWithValues: AgentSource.allCases.map {
                        ($0, ToolingCore.DefaultFolder(state: .absent, hooksPath: Self.hooksPath($0)))
                    }),
                folders: [:], home: nil))
    }
}
