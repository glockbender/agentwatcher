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
final class RowAnswerTests: XCTestCase {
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
        var answers = RowAnswers()
        return HUDRowModel.models(of: sessions, now: now, layout: layout, watchesResources: true, answers: &answers)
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
        let given = RowCore.Row(
            parts: ["name": "Given name", "project": "given-project"], unmarkedName: "Given name", counters: [],
            context: nil, dismissal: .now, showsResources: false)
        let layout = RowLayout(parts: [.name, .project, .gap], flexible: nil)
        let row = HUDSessionRowView(
            snapshot: snapshot, now: now, background: .graphite, lampScheme: LampScheme(), layout: layout,
            onFocus: {}, dismissal: .notOffered(until: .distantFuture), onRemove: {}, texts: given)
        let words = row.arrangedSubviews.compactMap { $0 as? NSTextField }.map(\.stringValue)
        XCTAssertTrue(words.contains("given-project"), "\(words)")
        XCTAssertFalse(words.contains("real-project"), "\(words)")
    }

    /// A session seen before 1677, a moment the core does not hold, is read at the core's first
    /// moment: one stray time costs no row its words. A moment the core cannot read at all — not
    /// a number — never leaves Swift, whose encoder refuses it.
    func testASessionSeenBeforeTheCoresFirstMomentKeepsItsWords() throws {
        var sessions = try Self.sessions
        var far = sessions[0]
        far.lastObservedAt = .distantPast
        sessions.insert(far, at: 1)
        let texts = RowLayout.standard.rows(of: sessions, now: now, watchesResources: true)
        XCTAssertEqual(texts.count, sessions.count)
        XCTAssertTrue(texts[1].isRead)
        XCTAssertEqual(texts[1].unmarkedName, "Phase idle")
        XCTAssertEqual(texts[1].dismissal, .now, "a session that old is one a person can clear")
        XCTAssertEqual(texts[0].unmarkedName, "Phase idle")
        XCTAssertEqual(texts[2].unmarkedName, "Phase planning")
    }

    /// A row the core did not answer for is drawn without words, with a working `×`, and is
    /// asked about again at the next render.
    func testARowTheCoreDidNotAnswerForHasNoWordsAndCanBeCleared() {
        let row = RowCore.Row.unanswered
        XCTAssertFalse(row.isRead)
        XCTAssertEqual(row.parts, [:])
        XCTAssertNil(row.unmarkedName)
        XCTAssertFalse(row.showsResources)
        XCTAssertNil(row.fingerprint, "the list rebuilds it until the core answers")
        XCTAssertEqual(row.dismissal, .now)
    }

    func testTheCacheAsksAgainOnlyWhenTheSessionsOrTheTemplateChange() throws {
        let sessions = try Self.sessions
        var cache = RowAnswers()
        let ask = { (cache: inout RowAnswers, sessions: [SessionSnapshot], layout: RowLayout) in
            cache.rows(of: sessions, layout: layout, now: self.now, watchesResources: true)
        }
        let first = ask(&cache, sessions, .standard)
        XCTAssertEqual(ask(&cache, sessions, .standard), first)

        var changed = sessions
        changed[0].title = "Renamed"
        XCTAssertEqual(ask(&cache, changed, .standard)[0].unmarkedName, "Renamed")
        let noName = try XCTUnwrap(changed.firstIndex { $0.id == "claude:no-name" })
        XCTAssertNotNil(ask(&cache, changed, .standard)[noName].unmarkedName)
        XCTAssertNil(
            ask(&cache, changed, .standard.changing(nameStyle: .title))[noName].unmarkedName,
            "a title-only template draws no stand-in")
    }

    /// The answer is kept from the moment it was asked until the first moment one of its rows
    /// names, and asked again from then on — and when the clock goes back.
    func testAnAnswerIsKeptUntilTheFirstThresholdItNames() {
        var kept = ClockedAnswer<String, Int>()
        var asked = 0
        let threshold = now + 100
        let answer = { (moment: Date) -> Int in
            kept.answer(to: "rows", now: moment) {
                asked += 1
                return (asked, threshold)
            }
        }
        XCTAssertEqual(answer(now), 1)
        XCTAssertEqual(answer(now + 99), 1, "nothing crosses before the threshold")
        XCTAssertEqual(answer(threshold), 2, "the threshold is reached")
        XCTAssertEqual(answer(now), 3, "the clock went back")
        XCTAssertEqual(kept.answer(to: "other", now: now) { (0, nil) }, 0, "another question")
    }

    /// A render that reaches the moment a row's `×` starts working gets the working `×`: the
    /// answer kept from before is not used past the moment it named.
    /// Two rows with thresholds a minute apart: the kept answer must end at the earlier one.
    func testARowsDismissButtonStartsWorkingAtItsMomentEvenFromTheCache() throws {
        let done = try XCTUnwrap(try Self.sessions.first { $0.phase == .completed })
        var later = SessionSnapshot(
            id: "claude:later", source: .claude, arrivalIndex: 99, lastObservedAt: done.lastObservedAt + 60)
        later.phase = .completed
        var answers = RowAnswers()
        let at = { (moment: Date) in
            HUDRowModel.models(
                of: [later, done], now: moment, layout: .standard, watchesResources: false, answers: &answers
            ).map(\.dismissal)
        }
        let early = at(done.lastObservedAt + 60)
        let wakes = try XCTUnwrap(early[1].becomesDismissibleAt)
        XCTAssertEqual(early, [.notYet(at: wakes + 60), .notYet(at: wakes)])
        XCTAssertEqual(at(wakes - 1), early)
        XCTAssertEqual(at(wakes), [.notYet(at: wakes + 60), .now])
        XCTAssertEqual(at(wakes + 60), [.now, .now])
    }

    /// Switching the watching of memory on is a new question: the column appears at once.
    func testSwitchingWatchingOnAsksAgain() throws {
        var measured = try XCTUnwrap(try Self.sessions.first { coreCanMeasure($0) })
        measured.lastObservedAt = now
        var answers = RowAnswers()
        let layout = RowLayout(parts: [.name, .resources, .gap], flexible: nil)
        let shows = { (watching: Bool) in
            answers.rows(of: [measured], layout: layout, now: self.now, watchesResources: watching)[0].showsResources
        }
        XCTAssertFalse(shows(false))
        XCTAssertTrue(shows(true))
        XCTAssertFalse(shows(false))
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
        XCTAssertEqual(RowLayout.standard.rows(of: [], now: now, watchesResources: true), [])
        XCTAssertEqual(models([]), [])
    }
}
