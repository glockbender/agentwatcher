import AgentWatchCore
import Foundation
import XCTest

@testable import AgentWatchApp

/// The Swift side of `Fixtures/WidgetText/`: a set of sessions, and every text this app writes
/// about them in a row, its counters, its hover card and the usage line. The Rust core's
/// `widget_text` and `widget_card` write the same texts and check themselves against these
/// files.
///
/// Recorded on macOS 27.2 by the Swift texts before they moved to the core (step 3.1 of the
/// Windows plan). `AGENT_WATCH_RECORD_FIXTURES=1 swift test --filter WidgetTextFixtureTests`
/// writes them again; after the move that records the core, which is no longer a check.
///
/// Dates are whole seconds, and the usage line's clock is written in `en_GB` at UTC, so the
/// files do not depend on the machine that recorded them.
@MainActor
final class WidgetTextFixtureTests: XCTestCase {
    private static let fixtures = URL(fileURLWithPath: #filePath)
        .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
        .appendingPathComponent("Fixtures/WidgetText")

    nonisolated private static let base = Date(timeIntervalSinceReferenceDate: 800_000_000)
    nonisolated private static let now = base.addingTimeInterval(400)

    func testTheTextsOfEachSessionAreTheRecordedOnes() throws {
        let sessions = Self.sessions
        let texts = sessions.map(SessionTexts.init)
        try compare(try Self.encoder.encode(Memory(sessions: sessions)), with: "sessions.json")
        try compare(try Self.encoder.encode(texts), with: "texts.json")
    }

    func testTheTextsOfNumbersAndLimitsAreTheRecordedOnes() throws {
        try compare(try Self.encoder.encode(Shared()), with: "shared.json")
    }

    /// What the row decides beside its words: whether and from when its `×` works, at moments
    /// around each threshold, and whether its memory and processor can be measured. Recorded
    /// before these moved to the core (step 3.1(b2)).
    func testTheDecisionsOfEachRowAreTheRecordedOnes() throws {
        try compare(try Self.encoder.encode(Self.sessions.map(Decisions.init)), with: "decisions.json")
    }

    // MARK: - Sessions

    private static var sessions: [SessionSnapshot] {
        var list: [SessionSnapshot] = []
        func add(_ label: String, _ source: AgentSource = .claude, _ change: (inout SessionSnapshot) -> Void) {
            var snapshot = SessionSnapshot(
                id: SessionSnapshot.id(source: source, sessionLabel: label), source: source,
                arrivalIndex: list.count, lastObservedAt: base)
            change(&snapshot)
            list.append(snapshot)
        }
        let started = base.addingTimeInterval(-30)
        for phase in SessionPhase.allCases {
            add("phase-\(phase.rawValue)") {
                $0.phase = phase
                $0.title = "Phase \(phase.rawValue)"
                $0.projectName = "agent-watch"
                $0.gitBranch = "main"
                $0.agentProcessID = 4242
            }
        }
        for kind in [UserInputRequestKind.approval, .selection, .elicitation] {
            add("asks-\(kind.rawValue)") {
                $0.phase = .waitingForUser
                $0.userInputRequestKind = kind
                $0.projectName = "agent-watch"
            }
        }
        add("no-name") {
            $0.projectName = "plata"
            $0.gitBranch = "feature/x"
        }
        add("no-name-no-project") { _ in }
        add("empty-project") {
            $0.projectName = ""
            $0.gitBranch = "main"
        }
        add("busy") {
            $0.phase = .executing
            $0.title = "Port the widget"
            $0.projectName = "agent-watch"
            $0.gitBranch = "claude/core-widget-texts"
            $0.modelName = "claude-opus-5-5"
            $0.reasoningEffort = "high"
            $0.contextTelemetry = SessionContextTelemetry(totalInputTokens: 123_456, usedPercentage: 61.5)
            $0.activities = [
                SessionActivity(id: "s1", kind: .shell, startedAt: started),
                SessionActivity(id: "s2", kind: .shell, startedAt: started),
                SessionActivity(id: "a1", kind: .subagent, startedAt: started, outlivesTurn: true),
                SessionActivity(id: "t1", kind: .tool, startedAt: started),
                SessionActivity(id: "c1", kind: .compaction, startedAt: started),
                SessionActivity(id: "v1", kind: .advisor, startedAt: started),
                SessionActivity(id: "e1", kind: .elicitation, startedAt: started),
                SessionActivity(id: "b1", kind: .backgroundTask, startedAt: started),
                SessionActivity(id: "b2", kind: .backgroundTask, startedAt: started),
                SessionActivity(id: "b3", kind: .backgroundTask, startedAt: started),
            ]
            $0.agentProcessID = 4243
            $0.clientKind = .cli
        }
        add("small-context") {
            $0.phase = .idle
            $0.title = "Small"
            $0.contextTelemetry = SessionContextTelemetry(totalInputTokens: 999)
        }
        add("full-context") {
            $0.title = "Full"
            $0.contextTelemetry = SessionContextTelemetry(totalInputTokens: 1_000_000, usedPercentage: 100)
        }
        add("background-work") {
            $0.title = "Background"
            $0.phase = .idle
            $0.backgroundWork = [.shell, .shell, .subagent, .monitor, .workflow, .other, .other]
            $0.agentProcessID = 4244
        }
        add("background-only-other") {
            $0.title = "Others"
            $0.backgroundWork = [.other]
        }
        add("background-in-terminal") {
            $0.title = "Attached"
            $0.clientKind = .background
            $0.viewerProcessID = 5555
            $0.agentProcessID = 4245
        }
        add("background-alone") {
            $0.title = "Headless"
            $0.clientKind = .background
            $0.agentProcessID = 4246
        }
        add("codex-thread", .codex) {
            $0.title = "Review the port"
            $0.clientKind = .desktop
            $0.modelName = "gpt-5.5-codex"
            $0.reasoningEffort = "medium"
            $0.threadKind = .subagent
            $0.threadNickname = "Darwin"
            $0.phase = .executing
        }
        add("codex-thread-closed", .codex) {
            $0.title = "Closed thread"
            $0.clientKind = .desktop
            $0.phase = .sessionClosed
        }
        add("codex-review", .codex) {
            $0.clientKind = .cli
            $0.threadKind = .review
            $0.agentProcessID = 4247
            $0.projectName = "agent-watch"
        }
        add("codex-user-thread", .codex) {
            $0.title = "Main"
            $0.threadKind = .user
            $0.threadNickname = "Ignored"
        }
        for fault in MonitoringFault.allCases {
            add("fault-\(fault.rawValue)") {
                $0.title = "Faulted"
                $0.monitoringFault = fault
            }
        }
        add("discovered") {
            $0.phase = .idle
            $0.discoveredProcess = DiscoveredAgentProcess(
                source: .claude, processID: 4248, startedAt: started, projectName: "found")
            $0.agentProcessID = 4248
        }
        add("discovered-codex", .codex) {
            $0.discoveredProcess = DiscoveredAgentProcess(
                source: .codex, processID: 4249, startedAt: started, projectName: nil, clientKind: .cli)
            $0.agentProcessID = 4249
        }
        add("closed-long-ago") {
            $0.title = "Done"
            $0.phase = .completed
            $0.lastObservedAt = base.addingTimeInterval(-90_000)
        }
        add("rate-limited") {
            $0.title = "Limited"
            $0.phase = .rateLimited
            $0.rateLimitReachedAt = base
        }
        add("title-spaces") {
            $0.title = "   "
            $0.projectName = "   "
        }
        add("title-empty") {
            $0.title = ""
            $0.projectName = "plata"
        }
        add("long-name") {
            $0.title = String(repeating: "Long title ", count: 12)
            $0.projectName = "a-project-with-a-long-name"
            $0.gitBranch = "feature/a-branch-with-a-long-name"
        }
        return list
    }

    // MARK: - What Swift writes

    private struct Memory: Encodable {
        let sessions: [SessionSnapshot]
    }

    /// Every text of one session, under the names of the Swift functions that write them.
    private struct SessionTexts: Encodable {
        let id: String
        /// `rowName`, per name style, marked and not.
        let names: [String: String?]
        /// `rowPartText` per part, under a key naming the template's styles.
        let parts: [String: [String: String?]]
        let activityCounts: [Counted]
        let activitiesText: String
        let backgroundWorkText: String
        /// `widgetContextText` per context style.
        let context: [String: String?]
        let threadText: String?
        let noNameText: String
        /// `hoverCardText` at `now`: with the standard template, with the title template, and
        /// with a card that has not read memory and processor yet.
        let card: String
        let cardTitled: String
        let cardNotRead: String
        /// The card with memory and processor read: `measured` of the fixture's resources.
        let cardMeasured: String
        let dismissHint: String?
        let lampName: String

        @MainActor
        init(_ snapshot: SessionSnapshot) {
            id = snapshot.id
            var names: [String: String?] = [:]
            for style in [RowLayout.NameStyle.fallback, .title] {
                let layout = RowLayout.standard.changing(nameStyle: style)
                names["\(style.rawValue)"] = rowName(for: snapshot, layout: layout)
                names["\(style.rawValue),unmarked"] = rowName(for: snapshot, layout: layout, marked: false)
            }
            self.names = names
            var parts: [String: [String: String?]] = [:]
            for layout in WidgetTextFixtureTests.layouts {
                parts[WidgetTextFixtureTests.key(layout)] = Dictionary(
                    uniqueKeysWithValues: RowPart.allCases.map {
                        ($0.rawValue, rowPartText($0, for: snapshot, layout: layout))
                    })
            }
            self.parts = parts
            activityCounts = AgentWatchApp.activityCounts(for: snapshot).map {
                Counted(kind: $0.kind.rawValue, count: $0.count, text: counterText(for: $0.kind, count: $0.count))
            }
            activitiesText = AgentWatchApp.activitiesText(for: snapshot)
            backgroundWorkText = AgentWatchApp.backgroundWorkText(for: snapshot)
            context = Dictionary(
                uniqueKeysWithValues: [RowLayout.ContextStyle.percent, .tokens, .both].map {
                    ($0.rawValue, widgetContextText(for: snapshot, style: $0))
                })
            threadText = AgentWatchApp.threadText(for: snapshot)
            noNameText = AgentWatchApp.noNameText(for: snapshot)
            let now = WidgetTextFixtureTests.now
            card = hoverCardText(for: snapshot, now: now, layout: .standard)
            cardTitled = hoverCardText(for: snapshot, now: now, layout: RowLayout.standard.changing(nameStyle: .title))
            cardNotRead = hoverCardText(for: snapshot, now: now, layout: .standard, resources: .notRead)
            cardMeasured = hoverCardText(
                for: snapshot, now: now, layout: .standard,
                resources: .measured(WidgetTextFixtureTests.resources[0].session, source: snapshot.source))
            dismissHint = AgentWatchApp.dismissHint(coreDismissal(of: snapshot, now: now), now: now)
            lampName = SessionLamp.builtInAppearance(for: snapshot).name
        }

        /// Optionals are written as `null` rather than left out: the Rust side reads every key.
        func encode(to encoder: any Encoder) throws {
            var container = encoder.container(keyedBy: Keys.self)
            try container.encode(id, forKey: .id)
            try container.encode(names.mapValues(Nullable.init), forKey: .names)
            try container.encode(parts.mapValues { $0.mapValues(Nullable.init) }, forKey: .parts)
            try container.encode(activityCounts, forKey: .activityCounts)
            try container.encode(activitiesText, forKey: .activitiesText)
            try container.encode(backgroundWorkText, forKey: .backgroundWorkText)
            try container.encode(context.mapValues(Nullable.init), forKey: .context)
            try container.encode(Nullable(threadText), forKey: .threadText)
            try container.encode(noNameText, forKey: .noNameText)
            try container.encode(card, forKey: .card)
            try container.encode(cardTitled, forKey: .cardTitled)
            try container.encode(cardNotRead, forKey: .cardNotRead)
            try container.encode(cardMeasured, forKey: .cardMeasured)
            try container.encode(Nullable(dismissHint), forKey: .dismissHint)
            try container.encode(lampName, forKey: .lampName)
        }

        private enum Keys: String, CodingKey {
            case id, names, parts, activityCounts, activitiesText, backgroundWorkText, context, threadText
            case noNameText, card, cardTitled, cardNotRead, cardMeasured, dismissHint, lampName
        }
    }

    /// Seconds after the sessions were last heard, around the half hour of silence after which
    /// any row can be dismissed.
    nonisolated private static let decisionOffsets: [TimeInterval] = [-60, 0, 400, 1_799, 1_800, 1_801, 7_200, 100_000]
    /// A fraction of a second added to when each session was last heard, for `shifted`: real
    /// moments are not whole seconds, and the core holds them in nanoseconds.
    nonisolated private static let shift: TimeInterval = 0.123_456_789
    /// Seconds after the shifted moment, a tenth of a millisecond either side of the half hour.
    nonisolated private static let shiftedOffsets: [TimeInterval] = [1_799.999_9, 1_800.000_1]

    private struct Decisions: Encodable {
        let id: String
        /// The row's `×` at `base` plus each of `decisionOffsets`, in order. Recorded from the
        /// Swift rule before it moved to the core; compared now with the core's answers.
        let dismissals: [Dismissal]
        /// The same session last heard `shift` later, at that moment plus each of
        /// `shiftedOffsets`.
        let shifted: [Dismissal]
        let canMeasure: Bool
        let isAppThread: Bool

        init(_ snapshot: SessionSnapshot) {
            id = snapshot.id
            dismissals = WidgetTextFixtureTests.decisionOffsets.map {
                Dismissal(
                    coreDismissal(of: snapshot, now: WidgetTextFixtureTests.base.addingTimeInterval($0)))
            }
            var later = snapshot
            later.lastObservedAt += WidgetTextFixtureTests.shift
            shifted = WidgetTextFixtureTests.shiftedOffsets.map {
                Dismissal(coreDismissal(of: later, now: later.lastObservedAt.addingTimeInterval($0)))
            }
            canMeasure = WidgetResources.canMeasure(snapshot)
            isAppThread = WidgetResources.isAppThread(snapshot)
        }
    }

    /// A dismissal spelled out: `now`, or `notYet` and `notOffered` with their moment in
    /// seconds since 2001, as the session memory writes dates.
    private struct Dismissal: Encodable {
        let kind: String
        let at: Double?

        init(_ dismissal: RowDismissal) {
            switch dismissal {
            case .now: (kind, at) = ("now", nil)
            case let .notYet(date): (kind, at) = ("notYet", date.timeIntervalSinceReferenceDate)
            case let .notOffered(date): (kind, at) = ("notOffered", date.timeIntervalSinceReferenceDate)
            }
        }

        func encode(to encoder: any Encoder) throws {
            var container = encoder.container(keyedBy: Keys.self)
            try container.encode(kind, forKey: .kind)
            try container.encode(at, forKey: .at)
        }

        private enum Keys: String, CodingKey { case kind, at }
    }

    private struct Counted: Encodable {
        let kind: String
        let count: Int
        let text: String?

        func encode(to encoder: any Encoder) throws {
            var container = encoder.container(keyedBy: Keys.self)
            try container.encode(kind, forKey: .kind)
            try container.encode(count, forKey: .count)
            try container.encode(Nullable(text), forKey: .text)
        }

        private enum Keys: String, CodingKey { case kind, count, text }
    }

    /// A text that may be absent, written as `null` when it is.
    private struct Nullable: Encodable {
        let value: String?

        init(_ value: String?) {
            self.value = value
        }

        func encode(to encoder: any Encoder) throws {
            var container = encoder.singleValueContainer()
            if let value {
                try container.encode(value)
            } else {
                try container.encodeNil()
            }
        }
    }

    /// The texts that are not about one session.
    private struct Shared: Encodable {
        /// `compactElapsed` of these seconds.
        let elapsed: [Elapsed]
        /// `counterText` of every kind at these counts.
        let counters: [Counted]
        /// `widgetUsageText`, the full line and the menu's short form at a moment.
        let usage: [Usage]
        let faults: [Fault]
        let transcriptIntervals: [Interval]
        let transcriptSummaries: [Summary]
        /// `resourceCardLines` of each of `resources`, for a Claude session and a Codex one.
        let resourceLines: [ResourceLines]

        init() {
            resourceLines =
                WidgetTextFixtureTests.resources.map { entry in
                    ResourceLines(
                        input: entry.input,
                        claude: resourceCardLines(.measured(entry.session, source: .claude)),
                        codex: resourceCardLines(.measured(entry.session, source: .codex)))
                } + [ResourceLines(input: nil, claude: resourceCardLines(.notRead), codex: resourceCardLines(.notRead))]
            elapsed = [
                -5, 0, 0.4, 0.5, 1.5, 2.5, 59, 59.5, 60, 119, 3_599, 3_599.5, 3_600, 86_399, 86_400, 172_800, 8_553_600,
                9e9,
            ]
            .map { Elapsed(seconds: $0, text: compactElapsed($0)) }
            counters = ActivityKind.allCases.flatMap { kind in
                [0, 1, 2, 3, 10].map {
                    Counted(kind: kind.rawValue, count: $0, text: counterText(for: kind, count: $0))
                }
            }
            let observed = WidgetTextFixtureTests.base
            let limits = [
                AgentUsageLimits(
                    source: .claude,
                    fiveHour: UsageWindow(usedPercentage: 21.4, resetsAt: observed.addingTimeInterval(3 * 3_600)),
                    sevenDay: UsageWindow(usedPercentage: 3.5, resetsAt: observed.addingTimeInterval(4 * 86_400)),
                    observedAt: observed),
                AgentUsageLimits(
                    source: .codex, fiveHour: UsageWindow(usedPercentage: 99.6), sevenDay: nil, observedAt: observed),
                AgentUsageLimits(
                    source: .claude,
                    fiveHour: UsageWindow(usedPercentage: 50, resetsAt: observed.addingTimeInterval(-60)),
                    sevenDay: UsageWindow(usedPercentage: 2.5, resetsAt: observed.addingTimeInterval(86_400)),
                    observedAt: observed),
                AgentUsageLimits(source: .codex, observedAt: observed),
            ]
            let moments: [Double?] = [nil, 60, 3 * 3_600, 6 * 3_600, 8 * 86_400]
            let zone = TimeZone(identifier: "UTC")!
            let locale = Locale(identifier: "en_GB")
            usage = limits.enumerated().flatMap { index, limit in
                moments.map { offset in
                    Usage(
                        limits: index, compactAtOffset: offset,
                        text: widgetUsageText(
                            for: limit, timeZone: zone, locale: locale,
                            compactAt: offset.map { observed.addingTimeInterval($0) }))
                }
            }
            faults = MonitoringFault.allCases.map {
                Fault(fault: $0.rawValue, text: monitoringFaultText(for: $0), summary: monitoringFaultSummary(for: $0))
            }
            transcriptIntervals = [nil, 0, 1, 1.9, 5, 60, 90].map {
                Interval(interval: $0, title: transcriptIntervalTitle(interval: $0))
            }
            transcriptSummaries = [nil, 5].flatMap { interval in
                [false, true].flatMap { reading in
                    [0, 1, 3].map {
                        Summary(
                            interval: interval, isReading: reading, faulted: $0,
                            text: transcriptReadingSummary(
                                interval: interval, isReading: reading, faultedSessionCount: $0))
                    }
                }
            }
        }
    }

    private struct ResourceLines: Encodable {
        /// `nil` for a card that has not read memory and processor yet.
        let input: ResourceInput?
        let claude: [String]
        let codex: [String]

        func encode(to encoder: any Encoder) throws {
            var container = encoder.container(keyedBy: Keys.self)
            try container.encode(input, forKey: .input)
            try container.encode(claude, forKey: .claude)
            try container.encode(codex, forKey: .codex)
        }

        private enum Keys: String, CodingKey { case input, claude, codex }
    }

    /// One session's figures, spelled out: a part is `agent`, `commands`, `finishedCommands`,
    /// `orphans` or `helper:<name>`.
    private struct ResourceInput: Encodable {
        let parts: [Part]
        let footprint: UInt64
        let resident: UInt64
        let cpuLoad: Double?

        struct Part: Encodable {
            let part: String
            let footprint: UInt64
            let resident: UInt64
        }

        func encode(to encoder: any Encoder) throws {
            var container = encoder.container(keyedBy: Keys.self)
            try container.encode(parts, forKey: .parts)
            try container.encode(footprint, forKey: .footprint)
            try container.encode(resident, forKey: .resident)
            try container.encode(cpuLoad, forKey: .cpuLoad)
        }

        private enum Keys: String, CodingKey { case parts, footprint, resident, cpuLoad }
    }

    nonisolated private static let resources: [(input: ResourceInput, session: SessionResources)] = {
        let megabyte: UInt64 = 1_048_576
        func entry(_ parts: [(String, UInt64)], cpuLoad: Double?) -> (input: ResourceInput, session: SessionResources) {
            let input = ResourceInput(
                parts: parts.map { .init(part: $0.0, footprint: $0.1 * megabyte, resident: $0.1 * megabyte * 3 / 2) },
                footprint: parts.reduce(0) { $0 + $1.1 } * megabyte,
                resident: parts.reduce(0) { $0 + $1.1 } * megabyte * 3 / 2,
                cpuLoad: cpuLoad)
            var usage: [ResourcePart: ResourceUsage] = [:]
            for part in input.parts {
                let name: ResourcePart =
                    switch part.part {
                    case "agent": .agent
                    case "commands": .commands
                    case "finishedCommands": .finishedCommands
                    case "orphans": .orphans
                    default: .helper(String(part.part.dropFirst("helper:".count)))
                    }
                usage[name] = ResourceUsage(footprint: part.footprint, resident: part.resident)
            }
            let session = SessionResources(
                sessionID: "claude:busy", parts: usage,
                total: ResourceUsage(footprint: input.footprint, resident: input.resident), cpuLoad: cpuLoad)
            return (input, session)
        }
        return [
            entry(
                [("agent", 237), ("helper:plata-mcp", 238), ("commands", 6), ("finishedCommands", 0)], cpuLoad: 0.153),
            entry([("agent", 512)], cpuLoad: nil),
            entry(
                [("agent", 1), ("helper:beta-mcp", 40), ("helper:Alpha", 40), ("orphans", 40), ("commands", 2)],
                cpuLoad: 2.5),
            entry([("commands", 5)], cpuLoad: 0.02),
            entry([("commands", 0), ("finishedCommands", 0)], cpuLoad: nil),
            entry([("agent", 3_000), ("commands", 1_200)], cpuLoad: 0),
        ]
    }()

    private struct Elapsed: Encodable {
        let seconds: Double
        let text: String
    }

    private struct Usage: Encodable {
        let limits: Int
        let compactAtOffset: Double?
        let text: String

        func encode(to encoder: any Encoder) throws {
            var container = encoder.container(keyedBy: Keys.self)
            try container.encode(limits, forKey: .limits)
            try container.encode(compactAtOffset, forKey: .compactAtOffset)
            try container.encode(text, forKey: .text)
        }

        private enum Keys: String, CodingKey { case limits, compactAtOffset, text }
    }

    private struct Fault: Encodable {
        let fault: String
        let text: String
        let summary: String
    }

    private struct Interval: Encodable {
        let interval: Double?
        let title: String

        func encode(to encoder: any Encoder) throws {
            var container = encoder.container(keyedBy: Keys.self)
            try container.encode(interval, forKey: .interval)
            try container.encode(title, forKey: .title)
        }

        private enum Keys: String, CodingKey { case interval, title }
    }

    private struct Summary: Encodable {
        let interval: Double?
        let isReading: Bool
        let faulted: Int
        let text: String

        func encode(to encoder: any Encoder) throws {
            var container = encoder.container(keyedBy: Keys.self)
            try container.encode(interval, forKey: .interval)
            try container.encode(isReading, forKey: .isReading)
            try container.encode(faulted, forKey: .faulted)
            try container.encode(text, forKey: .text)
        }

        private enum Keys: String, CodingKey { case interval, isReading, faulted, text }
    }

    // MARK: - Templates

    /// Templates that differ in every style a text reads: the name, the model and the context.
    nonisolated private static let layouts: [RowLayout] = [RowLayout.NameStyle.fallback, .title].flatMap { name in
        [RowLayout.ModelStyle.plain, .effort].flatMap { model in
            [RowLayout.ContextStyle.percent, .tokens, .both].map { context in
                RowLayout(
                    parts: RowPart.allCases, flexible: .name, nameStyle: name, modelStyle: model,
                    contextStyle: context)
            }
        }
    }

    nonisolated private static func key(_ layout: RowLayout) -> String {
        "\(layout.nameStyle.rawValue),\(layout.modelStyle.rawValue),\(layout.contextStyle.rawValue)"
    }

    // MARK: - Files

    nonisolated private static let encoder: JSONEncoder = {
        let encoder = JSONEncoder()
        encoder.outputFormatting = [.prettyPrinted, .sortedKeys, .withoutEscapingSlashes]
        return encoder
    }()

    private func compare(_ bytes: Data, with name: String) throws {
        let url = Self.fixtures.appendingPathComponent(name)
        if ProcessInfo.processInfo.environment["AGENT_WATCH_RECORD_FIXTURES"] == "1" {
            try FileManager.default.createDirectory(at: Self.fixtures, withIntermediateDirectories: true)
            try bytes.write(to: url)
            return
        }
        XCTAssertEqual(
            String(decoding: bytes, as: UTF8.self), String(decoding: try Data(contentsOf: url), as: UTF8.self), name)
    }
}
