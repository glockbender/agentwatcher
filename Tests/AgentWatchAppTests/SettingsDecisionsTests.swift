import AgentWatchCore
import AgentWatchCoreBridge
import XCTest

@testable import AgentWatchApp

/// What the core decides for the settings window, asked through the bridge (`SettingsWindowCore`):
/// the Rows page's list and switches, the window's history, a drag, the Order page's made-up list
/// and the sample session. What is expected is written out here.
final class SettingsDecisionsTests: XCTestCase {
    /// The parts of the standard template, then the ones it leaves out.
    private static let standardList = [
        "timer", "lamp", "agent", "fault", "name", "gap", "counters", "context", "project", "branch", "model", "host",
        "thread", "resources",
    ]

    func testTheRowsPageDecidesForTheStandardTemplate() throws {
        let page = try XCTUnwrap(SettingsWindowCore.rowsPage(RowLayout.standard.spelling))

        XCTAssertEqual(page.parts.count, RowPart.allCases.count)
        XCTAssertEqual(page.parts.values.filter(\.isLast).count, 0)
        XCTAssertEqual(page.parts.values.filter { $0.variantIndex != 0 }.count, 0)
        XCTAssertEqual(page.counterKindsTitle, "All kinds")
        XCTAssertEqual(page.shortenable, ["name"])
        XCTAssertEqual(page.rowsDetail, "7 parts")
        XCTAssertEqual(
            page.parts.mapValues(\.note),
            [
                "timer": "always", "lamp": "always", "agent": "always", "fault": "only with a problem",
                "name": "once it is named", "project": "almost always", "branch": "only in a git repo",
                "model": "once it is known", "host": "almost always", "thread": "only a subagent",
                "counters": "only while at work", "context": "when reported", "resources": "while its process runs",
                "gap": "always",
            ])
        for (part, decided) in page.parts {
            XCTAssertEqual(
                decided.noteUnwatched, part == "resources" ? "off: turn on watching in Resources" : decided.note, part)
        }
    }

    /// The last part stays, whichever it is, and the gap beside it stays with it.
    func testTheLastPartStaysAndSaysWhy() throws {
        let rows: [(parts: [RowPart], last: String)] = [([.lamp, .gap], "lamp"), ([.gap, .name], "name")]
        for (parts, last) in rows {
            let page = try XCTUnwrap(SettingsWindowCore.rowsPage(RowLayout(parts: parts).spelling))
            XCTAssertEqual(Set(page.parts.filter(\.value.isLast).keys), [last, "gap"])
            XCTAssertEqual(page.parts[last]?.note, "stays: a row has to draw something")
            XCTAssertEqual(page.parts[last]?.noteUnwatched, "stays: a row has to draw something")
            XCTAssertEqual(page.parts["branch"]?.note, "only in a git repo")
            XCTAssertEqual(page.rowsDetail, "1 parts")
        }
    }

    func testTheRowsPageReadsTheChosenVariants() throws {
        let second = RowLayout(
            parts: RowPart.allCases, nameStyle: .title, modelStyle: .effort, contextStyle: .tokens,
            resourceStyle: .processor)
        let page = try XCTUnwrap(SettingsWindowCore.rowsPage(second.spelling))
        XCTAssertEqual(
            page.parts.mapValues(\.variantIndex).filter { $0.value != 0 },
            ["name": 1, "model": 1, "context": 1, "resources": 1])
        XCTAssertEqual(page.rowsDetail, "13 parts")
        XCTAssertEqual(page.shortenable, second.parts.filter(\.canGiveWay).map(\.rawValue))

        let both = RowLayout.standard.changing(contextStyle: .both, resourceStyle: .both)
        XCTAssertEqual(
            try XCTUnwrap(SettingsWindowCore.rowsPage(both.spelling)).parts.mapValues(\.variantIndex)
                .filter { $0.value != 0 },
            ["context": 2, "resources": 2])
    }

    /// Every set of kinds of work counted, the menu's title for each.
    func testTheCounterMenuTitleForEverySetOfKinds() throws {
        let titles = [
            "0 of 7 kinds", "1 of 7 kinds", "2 of 7 kinds", "3 of 7 kinds", "4 of 7 kinds", "5 of 7 kinds",
            "6 of 7 kinds", "All kinds",
        ]
        let kinds = ActivityKind.allCases
        for mask in 0..<(1 << kinds.count) {
            let counted = Set(kinds.indices.filter { mask & (1 << $0) != 0 }.map { kinds[$0] })
            let layout = RowLayout.standard.changing(counterKinds: counted)
            let page = try XCTUnwrap(SettingsWindowCore.rowsPage(layout.spelling))
            XCTAssertEqual(page.counterKindsTitle, titles[layout.counterKinds.count])
        }
    }

    /// The list is read again from the row when it is empty or disagrees with it, and kept — the
    /// parts switched off where a drag put them — when it agrees.
    func testTheListIsReadAgainOnlyWhenTheRowDisagrees() throws {
        let standard = RowLayout.standard.spelling
        let dragged = ["branch"] + Self.standardList.filter { $0 != "branch" }

        XCTAssertEqual(SettingsWindowCore.syncedList(standard, listed: []), Self.standardList)
        XCTAssertEqual(
            SettingsWindowCore.syncedList(standard, listed: Self.standardList.reversed()), Self.standardList)
        XCTAssertEqual(SettingsWindowCore.syncedList(standard, listed: ["gap"]), Self.standardList)
        XCTAssertEqual(SettingsWindowCore.syncedList(standard, listed: dragged), dragged)
    }

    /// The row's parts come from the list in its order, and a switch adds or takes out one.
    func testASwitchedPartTakesItsPlaceInTheList() throws {
        let standard = RowLayout.standard.spelling
        let dragged = ["timer", "branch"] + Self.standardList.filter { !["timer", "branch"].contains($0) }

        XCTAssertEqual(SettingsWindowCore.rowParts(standard, listed: dragged), standard.parts)
        XCTAssertEqual(
            SettingsWindowCore.rowParts(standard, listed: dragged, switching: ("branch", true)),
            ["timer", "branch", "lamp", "agent", "fault", "name", "gap", "counters", "context"])
        XCTAssertEqual(
            SettingsWindowCore.rowParts(standard, listed: dragged, switching: ("branch", false)), standard.parts)
        XCTAssertEqual(
            SettingsWindowCore.rowParts(standard, listed: dragged, switching: ("lamp", false)),
            ["timer", "agent", "fault", "name", "gap", "counters", "context"])
        XCTAssertEqual(
            SettingsWindowCore.rowParts(standard, listed: Self.standardList.reversed()),
            Array(standard.parts.reversed()))
    }

    /// Each part's variants, indexes past either end included. Only that part's style changes.
    func testAVariantChangesItsOwnStyleOnly() throws {
        let standard = RowLayout.standard.spelling
        for (offset, index) in (-2...4).enumerated() {
            var name = standard
            name.nameStyle = index == 1 ? "title" : "fallback"
            var model = standard
            model.modelStyle = index == 1 ? "effort" : "plain"
            var context = standard
            context.contextStyle = ["percent", "percent", "percent", "tokens", "both", "both", "both"][offset]
            var resources = standard
            resources.resourceStyle = ["memory", "memory", "memory", "processor", "both", "both", "both"][offset]
            let chosen = ["name": name, "model": model, "context": context, "resources": resources]
            for part in RowPart.allCases {
                XCTAssertEqual(
                    SettingsWindowCore.choosingVariant(standard, part: part.rawValue, index: index),
                    chosen[part.rawValue] ?? standard, "\(part) \(index)")
            }
        }
    }

    func testAKindIsCountedOrNot() throws {
        let kinds = ActivityKind.allCases.map(\.rawValue)
        for kind in kinds {
            var without = RowLayout.standard.spelling
            without.counterKinds = kinds.filter { $0 != kind }
            XCTAssertEqual(
                SettingsWindowCore.counting(RowLayout.standard.spelling, kind: kind, counted: false), without)
            XCTAssertEqual(
                SettingsWindowCore.counting(without, kind: kind, counted: true), RowLayout.standard.spelling)
        }
    }

    /// Back past the start, forward past the end, and to the page already shown: each leaves the
    /// window where it is. A page opened after going back forgets the way forward.
    func testTheHistoryWalksBackAndForward() throws {
        var history = SettingsModel.History(page: .general, back: [], forward: [])
        let steps: [(step: String, to: SettingsPage?, leaves: SettingsModel.History)] = [
            ("back", nil, .init(page: .general, back: [], forward: [])),
            ("go", .widget, .init(page: .widget, back: [.general], forward: [])),
            ("go", .widget, .init(page: .widget, back: [.general], forward: [])),
            ("go", .rows, .init(page: .rows, back: [.general, .widget], forward: [])),
            ("forward", nil, .init(page: .rows, back: [.general, .widget], forward: [])),
            ("back", nil, .init(page: .widget, back: [.general], forward: [.rows])),
            ("back", nil, .init(page: .general, back: [], forward: [.rows, .widget])),
            ("forward", nil, .init(page: .widget, back: [.general], forward: [.rows])),
            ("go", .order, .init(page: .order, back: [.general, .widget], forward: [])),
        ]
        for (index, step) in steps.enumerated() {
            history = try XCTUnwrap(SettingsModel.walked(history, step: step.step, to: step.to), "step \(index)")
            XCTAssertEqual(history, step.leaves, "step \(index)")
        }
    }

    /// Every page can be walked to and back from: the core knows them all by name.
    func testTheHistoryHoldsEveryPage() throws {
        var history = SettingsModel.History(page: .general, back: [], forward: [])
        let pages = SettingsPage.allCases.filter { $0 != .general }
        for page in pages {
            history = try XCTUnwrap(SettingsModel.walked(history, step: "go", to: page), page.rawValue)
        }
        XCTAssertEqual(history.back, [SettingsPage.general] + pages.dropLast())
        for _ in pages {
            history = try XCTUnwrap(SettingsModel.walked(history, step: "back"))
        }
        XCTAssertEqual(history, .init(page: .general, back: [], forward: pages.reversed()))
    }

    /// The page keeps the core's answer for its template, and its notes read the watching
    /// from that one answer, whichever way it is asked first.
    func testThePageKeepsTheCoresAnswerAndReadsTheWatchingFromIt() throws {
        let layout = RowLayout.standard.changing(parts: RowLayout.standard.parts + [.resources])
        let page = try XCTUnwrap(SettingsWindowCore.rowsPage(layout.spelling))
        XCTAssertEqual(RowsPageDecisions.of(layout), page)
        for watches in [false, true, false] {
            XCTAssertEqual(
                RowPartList.note(for: .resources, in: layout, watchesResources: watches),
                watches ? page.parts["resources"]?.note : page.parts["resources"]?.noteUnwatched)
        }
        XCTAssertEqual(RowPartList.shortenable(in: layout).map(\.rawValue), page.shortenable)
        XCTAssertEqual(RowPartText.rowsDetail(of: layout), page.rowsDetail)
        XCTAssertEqual(RowPartText.counterKindsTitle(of: layout), page.counterKindsTitle)
    }

    /// The made-up list started at three moments and played for twenty steps of lengths a
    /// theme allows, the length changed between steps.
    func testTheMadeUpListPlaysItsEightSteps() throws {
        let starts = [
            Date(timeIntervalSince1970: 1_000_000), Date(timeIntervalSinceReferenceDate: 0),
            Date(timeIntervalSinceReferenceDate: 123.5),
        ]
        for start in starts {
            var sessions = Self.madeUpSessions(at: start)
            var now = start
            var played = SettingsWindowCore.orderDemoStart(now: start)
            XCTAssertEqual(played.sessions, sessions, "\(start)")
            XCTAssertEqual(played.now, start.timeIntervalSinceReferenceDate)
            XCTAssertEqual(played.step, 0)
            for (index, step) in [2.0, 1.5, 6.0, 1.0, 4.25].cycle(20).enumerated() {
                played = try XCTUnwrap(SettingsWindowCore.orderDemoAdvance(played, step: step))
                now += step
                let change = Self.steps[index % Self.steps.count]
                sessions[change.session].phase = change.phase
                sessions[change.session].lastObservedAt = now
                XCTAssertEqual(played.sessions, sessions, "step \(index) from \(start)")
                XCTAssertEqual(played.now, now.timeIntervalSinceReferenceDate, "step \(index)")
                XCTAssertEqual(played.step, index + 1)
            }
        }
    }

    /// The core counts nanoseconds since 1970, and starts from the moment it was given.
    func testTheMadeUpListStartsWithItsCountInNanoseconds() {
        let exact = SettingsWindowCore.orderDemoStart(now: Date(timeIntervalSince1970: 1_000_000)).exact

        XCTAssertEqual(exact.now, 1_000_000_000_000_000)
        XCTAssertEqual(
            exact.heard,
            [
                999_996_000_000_000, 999_970_000_000_000, 999_910_000_000_000, 992_800_000_000_000,
                999_760_000_000_000, 999_400_000_000_000, 997_600_000_000_000,
            ])
    }

    /// The seven sessions the list starts with.
    private static func madeUpSessions(at now: Date) -> [SessionSnapshot] {
        let cast: [(title: String?, phase: SessionPhase, silentFor: TimeInterval, worked: Bool)] = [
            ("Fix the flaky login test", .executing, 4, true),
            ("Port the probe to the new API", .waitingForUser, 30, true),
            ("Review the release notes", .completed, 90, true),
            (nil, .idle, 7_200, false),
            ("Refactor the ingress", .failed, 240, true),
            ("Update the dependencies", .sessionClosed, 600, true),
            ("Tidy the changelog", .disconnected, 2_400, true),
        ]
        return cast.enumerated().map { index, member in
            var session = SessionSnapshot(
                id: "demo:session-\(index)", source: index.isMultiple(of: 2) ? .claude : .codex, arrivalIndex: index,
                title: member.title, projectName: "agent-watch", phase: member.phase,
                lastObservedAt: now - member.silentFor, clientKind: .cli)
            session.workedOnce = member.worked
            return session
        }
    }

    /// The eight changes the list plays, one a step.
    private static let steps: [(session: Int, phase: SessionPhase)] = [
        (2, .executing), (0, .completed), (1, .executing), (4, .executing), (2, .completed), (1, .waitingForUser),
        (0, .executing), (4, .failed),
    ]

    func testOnlyTheOrdersThatMoveRowsPlay() {
        XCTAssertTrue(SettingsWindowCore.orderDemoPlays(order: "recentActivity"))
        XCTAssertTrue(SettingsWindowCore.orderDemoPlays(order: "attention"))
        XCTAssertFalse(SettingsWindowCore.orderDemoPlays(order: "arrival"))
        XCTAssertFalse(SettingsWindowCore.orderDemoPlays(order: "blocks"))
    }

    /// The list as the window plays it: forty steps of 1.1 s, a length no binary fraction holds,
    /// leave its clock exactly 44 s on, which only the core's own count handed back unread can
    /// give. The last step was the eighth of the script's fifth round.
    func testTheWindowsListKeepsTheCoresCount() throws {
        var demo = SessionOrderDemo(now: Date(timeIntervalSince1970: 1_000_000))
        for _ in 0..<40 {
            demo.advance(by: 1.1)
        }
        XCTAssertEqual(demo.step, 40)
        XCTAssertEqual(demo.asked.exact.now, 1_000_044_000_000_000)
        XCTAssertEqual(demo.now.timeIntervalSince1970, 1_000_044, accuracy: 1e-5)
        XCTAssertEqual(
            demo.sessions.map(\.phase),
            [.executing, .waitingForUser, .completed, .idle, .failed, .sessionClosed, .disconnected])
        XCTAssertEqual(
            demo.sessions.sorted { $0.lastObservedAt > $1.lastObservedAt }.map(\.arrivalIndex), [4, 0, 1, 2, 5, 6, 3])
    }

    /// Every drag in lists of one to seven, as SwiftUI reports it and as `Array.move` puts it: the
    /// core's order, a list dragged over its own gaps, and an item dropped onto another.
    func testEveryDragLandsWhereSwiftUIPutsIt() throws {
        for count in 1...7 {
            let items = Array(0..<count)
            for from in items {
                for destination in 0...count {
                    var swiftUI = items
                    swiftUI.move(fromOffsets: [from], toOffset: destination)
                    let to = destination > from ? destination - 1 : destination
                    XCTAssertEqual(
                        SettingsWindowCore.moving(count: count, from: from, to: to), swiftUI,
                        "\(from) before \(destination) of \(count)")
                    XCTAssertEqual(Reorder.moving(items, fromOffsets: [from], toOffset: destination), swiftUI)
                    XCTAssertEqual(
                        Reorder.moving(from, onto: to, in: items), swiftUI, "\(from) onto \(to) of \(count)")
                }
            }
        }
        XCTAssertEqual(Reorder.moving([0, 1, 2, 3], fromOffsets: [0, 2], toOffset: 4), [1, 3, 0, 2])
    }

    /// The sample session in every phase: something for every part of a row.
    func testTheSampleHasSomethingForEveryPart() {
        let longAgo = Date(timeIntervalSinceReferenceDate: 0)
        for phase in SessionPhase.allCases {
            var sample = SessionSnapshot(
                id: "codex:sample", source: .codex, arrivalIndex: 0, title: "Port the probe to the new API",
                projectName: "agent-watch", gitBranch: "row-format", mode: .unknown, phase: phase,
                activities: [
                    SessionActivity(id: "a", kind: .shell, startedAt: longAgo),
                    SessionActivity(id: "b", kind: .tool, startedAt: longAgo),
                ],
                lastObservedAt: longAgo, clientKind: .cli)
            sample.modelName = "gpt-5-codex"
            sample.reasoningEffort = "high"
            sample.threadKind = .subagent
            sample.threadNickname = "Darwin"
            sample.monitoringFault = .transcriptNotFound
            sample.contextTelemetry = .init(totalInputTokens: 212_000, usedPercentage: 63)
            XCTAssertEqual(
                SettingsWindowCore.sampleSession(id: "codex:sample", phase: phase.rawValue), sample, "\(phase)")
        }
    }

    /// What Restore Defaults on the Order page sets.
    func testTheOrderDefaults() {
        let defaults = SettingsWindowCore.orderDefaults()
        XCTAssertEqual(defaults.order, "arrival")
        XCTAssertEqual(defaults.blocks, ["active", "inactive", "broken", "closed"])
    }
}

extension Array {
    /// The elements again and again, `count` of them in all.
    fileprivate func cycle(_ count: Int) -> [Element] {
        (0..<count).map { self[$0 % self.count] }
    }
}
