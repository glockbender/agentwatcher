import AgentWatchCore
import AgentWatchTestSupport
import Foundation
import XCTest

@testable import AgentWatchApp

/// The Swift side of `Fixtures/Menu/`: what the status menu says and what its icon decides
/// before it draws, for a set of sessions, counts and figures. The Rust core's `menu` and
/// `menu_icon` check themselves against these files (`native/core/tests/menu_fixture.rs`).
///
/// Recorded on macOS 27.2 by the Swift rules before they moved to the core (step 3.2 of the
/// Windows plan).
/// `AGENT_WATCH_RECORD_FIXTURES=MenuFixtureTests swift test --filter MenuFixtureTests` writes
/// them again; after the move that records the core, which is no longer a check.
@MainActor
final class MenuFixtureTests: XCTestCase {
    private static let fixtures = URL(fileURLWithPath: #filePath)
        .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
        .appendingPathComponent("Fixtures/Menu")

    nonisolated private static let base = Date(timeIntervalSinceReferenceDate: 800_000_000)

    func testTheMenuSaysWhatWasRecorded() throws {
        try compare(try Self.encoder.encode(Memory(sessions: Self.sessions)), with: "sessions.json")
        try compare(try Self.encoder.encode(MenuTexts()), with: "menu.json")
    }

    func testTheIconDecidesWhatWasRecorded() throws {
        try compare(try Self.encoder.encode(IconDecisions()), with: "icon.json")
    }

    // MARK: - Sessions

    nonisolated private static var sessions: [SessionSnapshot] {
        var list: [SessionSnapshot] = []
        func add(_ label: String, _ change: (inout SessionSnapshot) -> Void) {
            var snapshot = SessionSnapshot(
                id: SessionSnapshot.id(source: .claude, sessionLabel: label), source: .claude,
                arrivalIndex: list.count, lastObservedAt: base)
            change(&snapshot)
            list.append(snapshot)
        }
        for phase in SessionPhase.allCases {
            add("phase-\(phase.rawValue)") {
                $0.phase = phase
                $0.title = "Phase \(phase.rawValue)"
            }
        }
        add("untitled-in-project") { $0.projectName = "agent-watch" }
        add("untitled-empty-project") { $0.projectName = "" }
        add("untitled-nowhere") { _ in }
        add("empty-title") {
            $0.title = ""
            $0.projectName = "agent-watch"
        }
        add("headless-working") {
            $0.clientKind = .headless
            $0.phase = .executing
            $0.title = "Nightly run"
        }
        add("headless-untitled") {
            $0.clientKind = .headless
            $0.projectName = "agent-watch"
        }
        add("headless-terminal-closed") {
            $0.clientKind = .headless
            $0.phase = .terminalClosed
        }
        add("background-terminal-closed") {
            $0.clientKind = .background
            $0.viewerProcessID = 77
            $0.phase = .terminalClosed
            $0.title = "Watched"
        }
        add("background-headless-like") {
            $0.clientKind = .background
            $0.phase = .waitingForUser
            $0.title = "Asks"
        }
        return list
    }

    private struct Memory: Encodable {
        let sessions: [SessionSnapshot]
    }

    // MARK: - Menu

    private struct MenuTexts: Encodable {
        /// The summary line for counts of needs you, working, done and idle.
        let summaries: [Summary]
        /// Each state's name where a person picks it.
        let names: [Name]
        /// The widget line's title, shown and hidden.
        let widgetTitles: [WidgetTitle]
        /// The session lines for each listing, with a way to end the agent and without one.
        let sessionLines: [Listing]
        /// The machine line for each figure.
        let machineLines: [Machine]

        init() {
            let values = [0, 1, 2, 7]
            summaries = values.flatMap { needsPerson in
                values.flatMap { working in
                    values.flatMap { done in
                        values.map { quiet in
                            let counts = SessionAttentionCounts(
                                needsPerson: needsPerson, working: working, done: done, quiet: quiet)
                            return Summary(
                                counts: [needsPerson, working, done, quiet], text: MenuBarSummaryText.line(for: counts))
                        }
                    }
                }
            }
            names = SessionAttention.allCases.map { Name(attention: $0.rawValue, name: $0.name) }
            widgetTitles = [true, false].map {
                WidgetTitle(isWidgetVisible: $0, title: StatusMenu.widgetTitle(isWidgetVisible: $0))
            }
            let listings: [[SessionAttention]] = [
                SessionAttention.counted, [.needsPerson, .done], [.closed, .working], [],
            ]
            sessionLines = listings.flatMap { listing in
                [true, false].map { canEnd in
                    let lines = menuSessionLines(
                        for: MenuFixtureTests.sessions, listing: Set(listing),
                        reach: { MenuFixtureTests.reach(of: $0, canEnd: canEnd) })
                    return Listing(listing: listing.map(\.rawValue), canEnd: canEnd, lines: lines.map(Line.init))
                }
            }
            let nothing = ResourceFigure(footprint: 0, cpuLoad: nil)
            let gigabyte: UInt64 = 1 << 30
            let figures: [(UInt64, UInt64, UInt64, MemoryPressure?, Int?, Double?)] = [
                (16 * gigabyte, 10 * gigabyte, 0, nil, 8, 2),
                (16 * gigabyte, 900 << 20, 3 * gigabyte / 2, .warning, nil, 1),
                (8 * gigabyte, 7 * gigabyte + 300 << 20, gigabyte, .critical, 0, 3),
                (32 * gigabyte, 0, 0, .normal, 10, 0.004),
                (64 * gigabyte, 1023 << 20, 1 << 20, nil, 12, nil),
            ]
            machineLines = figures.map { physical, used, swap, pressure, cores, load in
                let figure = MachineFigure(
                    physical: physical, used: used, swapUsed: swap, pressure: pressure, cores: cores, load: load,
                    agents: nothing, applications: nothing, agentWatch: nil, leftBehind: nothing,
                    everythingElse: nothing)
                let line = StatusMenu.machineLine(figure)
                return Machine(
                    physical: physical, used: used, swapUsed: swap, pressure: pressure.map { "\($0)" }, cores: cores,
                    load: load, title: line.title, tooltip: line.tooltip)
            }
        }
    }

    /// A headless run or a closed terminal that can be ended, or one that nothing here can end.
    nonisolated private static func reach(of snapshot: SessionSnapshot, canEnd: Bool) -> SessionReach {
        if snapshot.hostKind == .headless {
            return .headlessRun(canEnd ? .terminate(processID: 4_242) : nil)
        }
        return .closedTerminal(canEnd ? .discardOutput(devicePath: "/dev/ttys004") : nil)
    }

    private struct Summary: Encodable {
        let counts: [Int]
        let text: String
    }

    private struct Name: Encodable {
        let attention: String
        let name: String
    }

    private struct WidgetTitle: Encodable {
        let isWidgetVisible: Bool
        let title: String
    }

    private struct Listing: Encodable {
        let listing: [String]
        let canEnd: Bool
        let lines: [Line]
    }

    private struct Line: Encodable {
        let sessionID: String
        let attention: String
        let phase: String
        let title: String
        let isEnabled: Bool
        let leadsToQuestion: Bool

        init(_ line: MenuSessionLine) {
            sessionID = line.sessionID
            attention = line.attention.rawValue
            phase = line.phase.rawValue
            title = line.title
            isEnabled = line.isEnabled
            leadsToQuestion = line.leadsToQuestion
        }
    }

    /// Optionals are written as `null` rather than left out: the Rust side reads every key.
    private struct Machine: Encodable {
        let physical: UInt64
        let used: UInt64
        let swapUsed: UInt64
        let pressure: String?
        let cores: Int?
        let load: Double?
        let title: String
        let tooltip: String

        private enum Keys: String, CodingKey {
            case physical, used, swapUsed, pressure, cores, load, title, tooltip
        }

        func encode(to encoder: any Encoder) throws {
            var container = encoder.container(keyedBy: Keys.self)
            try container.encode(physical, forKey: .physical)
            try container.encode(used, forKey: .used)
            try container.encode(swapUsed, forKey: .swapUsed)
            try container.encode(pressure, forKey: .pressure)
            try container.encode(cores, forKey: .cores)
            try container.encode(load, forKey: .load)
            try container.encode(title, forKey: .title)
            try container.encode(tooltip, forKey: .tooltip)
        }
    }

    // MARK: - Icon

    private struct IconDecisions: Encodable {
        /// Where each of `count` cells stands, as columns of indices.
        let grids: [Grid]
        /// Each state's share of the sphere and its angle.
        let spheres: [Sphere]
        /// How opaque a mark is at a point of its breath.
        let breaths: [Breath]

        init() {
            grids = (0...5).map { Grid(count: $0, columns: MenuBarIconGrid.columns(count: $0)) }
            let counts: [[Int]] = [
                [1], [3], [1, 1], [2, 5], [5, 2], [1, 2, 3], [5, 1, 1, 1], [1, 1, 1, 1], [40, 1, 3, 7],
            ]
            spheres = counts.flatMap { counts in
                [true, false].map { first in
                    Sphere(
                        counts: counts, needsPersonFirst: first,
                        shares: MenuBarSphereShare.layout(counts: counts, needsPersonFirst: first).map {
                            Share(share: Double($0.share), angle: Double($0.angle))
                        })
                }
            }
            breaths = [0, 0.25, 0.5, 1].flatMap { depth in
                [0, 0.1, 0.25, 0.5, 0.75, 1, 1.5].map { phase in
                    Breath(
                        depth: depth, phase: phase,
                        fraction: Double(MenuBarIconDrawing.breathFraction(depth: CGFloat(depth), phase: phase)))
                }
            }
        }
    }

    private struct Grid: Encodable {
        let count: Int
        let columns: [[Int]]
    }

    private struct Sphere: Encodable {
        let counts: [Int]
        let needsPersonFirst: Bool
        let shares: [Share]
    }

    private struct Share: Encodable {
        let share: Double
        let angle: Double
    }

    private struct Breath: Encodable {
        let depth: Double
        let phase: Double
        let fraction: Double
    }

    // MARK: - Files

    nonisolated private static let encoder: JSONEncoder = {
        let encoder = JSONEncoder()
        encoder.outputFormatting = [.prettyPrinted, .sortedKeys, .withoutEscapingSlashes]
        return encoder
    }()

    private func compare(_ bytes: Data, with name: String) throws {
        let url = Self.fixtures.appendingPathComponent(name)
        if recordsFixtures(of: Self.self) {
            try FileManager.default.createDirectory(at: Self.fixtures, withIntermediateDirectories: true)
            try bytes.write(to: url)
            return
        }
        XCTAssertEqual(
            String(decoding: bytes, as: UTF8.self), String(decoding: try Data(contentsOf: url), as: UTF8.self), name)
    }
}
