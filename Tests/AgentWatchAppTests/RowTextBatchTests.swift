import AgentWatchCore
import AgentWatchCoreBridge
import AppKit
import Foundation
import XCTest

@testable import AgentWatchApp

/// A render asks the core for the words of every row at once (`HUDRowModel.models`). These
/// check that a list's answer is each row's own answer and carries words, that asking twice
/// changes nothing — a model that compared unequal on a second render would rebuild every row —
/// and what a row shows when the core cannot answer for it.
@MainActor
final class RowTextBatchTests: XCTestCase {
    private static var sessions: [SessionSnapshot] {
        get throws {
            struct Memory: Decodable { let sessions: [SessionSnapshot] }
            let url = URL(fileURLWithPath: #filePath)
                .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
                .appendingPathComponent("Fixtures/WidgetText/sessions.json")
            return try JSONDecoder().decode(Memory.self, from: Data(contentsOf: url)).sessions
        }
    }

    private let now = Date(timeIntervalSinceReferenceDate: 800_000_400)

    private func models(_ sessions: [SessionSnapshot], layout: RowLayout = .standard) -> [HUDRowModel] {
        var words = RowWordsCache()
        return HUDRowModel.models(of: sessions, now: now, layout: layout, watchesResources: true, words: &words)
    }

    func testAListsModelsAreTheModelsOfItsRowsOneByOneAndCarryWords() throws {
        let sessions = try Self.sessions
        for layout in [RowLayout.standard, RowLayout.standard.changing(nameStyle: .title)] {
            let together = models(sessions, layout: layout)
            let oneByOne = sessions.map {
                HUDRowModel(snapshot: $0, now: now, layout: layout, watchesResources: true)
            }
            XCTAssertEqual(together, oneByOne)
            // Blank rows would compare equal too: the words have to be there.
            XCTAssertGreaterThan(together.filter { $0.texts.unmarkedName != nil }.count, 20)
            XCTAssertFalse(together.allSatisfy { $0.texts.counters.isEmpty })
        }
    }

    func testTheSameSessionsRenderedTwiceChangeNothing() throws {
        let sessions = try Self.sessions
        XCTAssertTrue(rowListUpdate(from: models(sessions), to: models(sessions)).changesNothing)
    }

    func testTheModelCarriesTheWordsTheOldRowDrew() throws {
        let busy = try XCTUnwrap(try Self.sessions.first { $0.id == "claude:busy" })
        let model = HUDRowModel(snapshot: busy, now: now, layout: .standard)
        XCTAssertEqual(model.flexibleText, "Port the widget")
        XCTAssertEqual(model.texts.unmarkedName, "Port the widget")
        XCTAssertEqual(
            model.texts.counters.map(\.kind), ["compaction", "advisor", "subagent", "shell", "backgroundTask", "tool"],
            "the order the old Swift row recorded in Fixtures/WidgetText")
        XCTAssertEqual(model.texts.context, "62%")
    }

    func testTheRowDrawsTheWordsItIsGiven() {
        let snapshot = SessionSnapshot(
            id: "claude:given", source: .claude, arrivalIndex: 0, title: "Real title", projectName: "real-project",
            lastObservedAt: now)
        let given = RowTextCore.Row(
            parts: ["name": "Given name", "project": "given-project"], unmarkedName: "Given name", counters: [],
            context: nil)
        let layout = RowLayout(parts: [.name, .project, .gap], flexible: nil)
        let row = HUDSessionRowView(
            snapshot: snapshot, now: now, background: .graphite, lampScheme: LampScheme(), layout: layout,
            onFocus: {}, dismissal: .notOffered(until: .distantFuture), onRemove: {}, texts: given)
        let words = row.arrangedSubviews.compactMap { $0 as? NSTextField }.map(\.stringValue)
        XCTAssertTrue(words.contains("given-project"), "\(words)")
        XCTAssertFalse(words.contains("real-project"), "\(words)")
    }

    /// A session the core cannot read — a moment before 1677 — is a row without words, and only
    /// that row: the rest of the list keeps theirs.
    func testAnUnreadableSessionCostsOnlyItsOwnRowsWords() throws {
        var sessions = try Self.sessions
        var far = sessions[0]
        far.lastObservedAt = .distantPast
        sessions.insert(far, at: 1)
        let texts = RowLayout.standard.texts(of: sessions)
        XCTAssertEqual(texts.count, sessions.count)
        XCTAssertEqual(texts[1], RowTextCore.Row(parts: [:], unmarkedName: nil, counters: [], context: nil))
        XCTAssertEqual(texts[0].unmarkedName, "Phase idle")
        XCTAssertEqual(texts[2].unmarkedName, "Phase planning")
    }

    func testTheCacheAsksAgainOnlyWhenTheSessionsOrTheTemplateChange() throws {
        let sessions = try Self.sessions
        var cache = RowWordsCache()
        let first = cache.texts(of: sessions, layout: .standard)
        XCTAssertEqual(cache.texts(of: sessions, layout: .standard), first)

        var changed = sessions
        changed[0].title = "Renamed"
        XCTAssertEqual(cache.texts(of: changed, layout: .standard)[0].unmarkedName, "Renamed")
        let noName = try XCTUnwrap(changed.firstIndex { $0.id == "claude:no-name" })
        XCTAssertNotNil(cache.texts(of: changed, layout: .standard)[noName].unmarkedName)
        XCTAssertNil(
            cache.texts(of: changed, layout: .standard.changing(nameStyle: .title))[noName].unmarkedName,
            "a title-only template draws no stand-in")
    }

    /// A tick whose question the core did not answer keeps the timer it shows rather than
    /// blanking it.
    func testATimerWithNoAnswerKeepsItsText() {
        let snapshot = SessionSnapshot(id: "claude:t", source: .claude, arrivalIndex: 0, lastObservedAt: now)
        let row = HUDSessionRowView(
            snapshot: snapshot, now: now, background: .graphite, lampScheme: LampScheme(), layout: .standard,
            onFocus: {}, dismissal: .notOffered(until: .distantFuture), onRemove: {}, elapsed: "5s")
        let timer = {
            row.arrangedSubviews.compactMap { $0 as? NSTextField }.first { $0.font == WidgetStyle.standard.timerFont }
        }
        XCTAssertEqual(timer()?.stringValue, "5s", "born with the text it was given")
        XCTAssertFalse(row.refreshTimer(now: now, elapsed: nil))
        XCTAssertEqual(timer()?.stringValue, "5s")
        XCTAssertTrue(row.refreshTimer(now: now, elapsed: "6s"))
        XCTAssertEqual(timer()?.stringValue, "6s")
    }

    func testAListWithNoSessionsHasNoRows() {
        XCTAssertEqual(RowLayout.standard.texts(of: []), [])
        XCTAssertEqual(models([]), [])
    }
}
