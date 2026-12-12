import AgentWatchCore
import AgentWatchCoreBridge
import AgentWatchTestSupport
import AppKit
import XCTest

@testable import AgentWatchApp

/// What has to happen to the list of rows so it shows the new models — decided over the
/// models alone, with no view anywhere near it.
///
/// The point of stating it this way is that the answer for an ordinary event is "rebuild one
/// row". The widget used to rebuild all of them for every event, which is why the row under
/// the pointer, the scroll position and the tooltip each needed rescuing by hand.
@MainActor
final class RowListUpdateTests: XCTestCase {
    private let now = Date(timeIntervalSince1970: 1_000_000)

    func testAnEventAboutOneSessionRebuildsOnlyThatRow() {
        let quiet = model(index: 0, title: "тихая")
        let busy = model(index: 1, title: "шумная", phase: .idle)
        let busyWorking = model(index: 1, title: "шумная", phase: .executing)

        let update = rowListUpdate(from: [quiet, busy], to: [quiet, busyWorking])

        XCTAssertEqual(update.rebuilt, [busy.id])
        XCTAssertEqual(update.inserted, [])
        XCTAssertEqual(update.removed, [])
    }

    func testASessionThatLeftIsRemovedAndOneThatArrivedIsInserted() {
        let staying = model(index: 0, title: "остаётся")
        let leaving = model(index: 1, title: "уходит")
        let arriving = model(index: 2, title: "приходит")

        let update = rowListUpdate(from: [staying, leaving], to: [staying, arriving])

        XCTAssertEqual(update.removed, [leaving.id])
        XCTAssertEqual(update.inserted, [arriving.id])
        XCTAssertEqual(update.rebuilt, [])
    }

    /// A closed session sinks below the live ones. Nothing about either row changed, so both
    /// views are kept and only their places swap.
    func testAReorderKeepsEveryRowAndStatesTheNewOrder() {
        let first = model(index: 0, title: "первая")
        let second = model(index: 1, title: "вторая")

        let update = rowListUpdate(from: [first, second], to: [second, first])

        XCTAssertEqual(update.rebuilt, [])
        XCTAssertEqual(update.order, [second.id, first.id])
    }

    /// The quiet row's `×` arrives from the clock, not from an event of its own. Before the
    /// diff every event rebuilt every row, so it appeared on somebody else's event; the diff
    /// has to notice it by itself or the button would wait for a session that never speaks.
    func testARowThatBecameDismissibleIsRebuiltWithoutAnEventOfItsOwn() {
        let waiting = testSession(index: 0, phase: .waitingForUser, lastObservedAt: now)
        let before = HUDRowModel(snapshot: waiting, now: now, layout: .standard)
        let after = HUDRowModel(
            snapshot: waiting,
            now: now.addingTimeInterval(SessionFreshnessEvaluator.defaultDisconnectAfter),
            layout: .standard
        )

        XCTAssertEqual(rowListUpdate(from: [before], to: [after]).rebuilt, [before.id])
    }

    /// The commonest answer of all: the sweep ran, nothing moved, and the list must be left
    /// alone. Asked of the update itself so no caller has to work it out from four fields.
    func testAnIdenticalReportChangesNothing() {
        let models = [model(index: 0, title: "первая"), model(index: 1, title: "вторая")]

        XCTAssertTrue(rowListUpdate(from: models, to: models).changesNothing)
    }

    func testAReorderIsAChange() {
        let first = model(index: 0, title: "первая")
        let second = model(index: 1, title: "вторая")

        XCTAssertFalse(rowListUpdate(from: [first, second], to: [second, first]).changesNothing)
    }

    /// The core decides a rebuild by the row's fingerprint; the models' own equality is what a
    /// rebuild has to follow. For every fixture session and each kind of change — a field the
    /// row draws, one it does not, the clock, the template, watching — the two must agree.
    func testTheCoreRebuildsExactlyTheRowsWhoseModelChanged() throws {
        struct Memory: Decodable { let sessions: [SessionSnapshot] }
        let url = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
            .appendingPathComponent("Fixtures/WidgetText/sessions.json")
        let sessions = try JSONDecoder().decode(Memory.self, from: Data(contentsOf: url)).sessions
        let at = Date(timeIntervalSinceReferenceDate: 800_000_400)
        let changes: [(String, (inout SessionSnapshot) -> Void)] = [
            ("nothing", { _ in }),
            ("title", { $0.title = "Renamed" }),
            ("project", { $0.projectName = "elsewhere" }),
            ("branch", { $0.gitBranch = "topic" }),
            ("phase", { $0.phase = $0.phase == .executing ? .completed : .executing }),
            ("work", { $0.activities = [] }),
            ("heard", { $0.lastObservedAt += 1 }),
            ("context", { $0.contextTelemetry = nil }),
            ("model", { $0.modelName = "another-model" }),
        ]
        let models = { (sessions: [SessionSnapshot], layout: RowLayout, now: Date, watching: Bool) in
            sessions.map { HUDRowModel(snapshot: $0, now: now, layout: layout, watchesResources: watching) }
        }
        // The standard template with the memory column, so that watching has something to change.
        let standard = RowLayout.standard.changing(parts: [.resources] + RowLayout.standard.parts)
        let before = models(sessions, standard, at, true)
        var checked = 0
        for (name, change) in changes {
            let after = models(
                sessions.map {
                    var changed = $0
                    change(&changed)
                    return changed
                }, standard, at, true)
            let expected = zip(before, after).filter { !drawsTheSame($0, $1) }.map(\.0.id)
            XCTAssertEqual(rowListUpdate(from: before, to: after).rebuilt, expected, name)
            if name == "nothing" {
                XCTAssertEqual(expected, [], "the same sessions draw the same rows")
            }
            checked += expected.count
        }
        let titled = standard.changing(nameStyle: .title)
        for (name, after) in [
            ("template", models(sessions, titled, at, true)),
            ("watching", models(sessions, standard, at, false)),
            ("half an hour later", models(sessions, standard, at + 1_800, true)),
        ] {
            let expected = zip(before, after).filter { !drawsTheSame($0, $1) }.map(\.0.id)
            XCTAssertFalse(expected.isEmpty, name)
            XCTAssertEqual(rowListUpdate(from: before, to: after).rebuilt, expected, name)
        }
        XCTAssertGreaterThan(checked, 100, "the changes reach most rows")
    }

    /// Whether two models draw the same row, the fingerprint left out: the oracle the core's
    /// decision is checked against has to be independent of it, or a fingerprint that changed
    /// with nothing drawn would agree with itself.
    private func drawsTheSame(_ one: HUDRowModel, _ other: HUDRowModel) -> Bool {
        one.snapshot == other.snapshot && one.layout == other.layout && one.flexibleText == other.flexibleText
            && one.dismissal == other.dismissal && one.showsResources == other.showsResources
            && one.texts.parts == other.texts.parts && one.texts.unmarkedName == other.texts.unmarkedName
            && one.texts.counters == other.texts.counters && one.texts.context == other.texts.context
    }

    /// A row the core gave no answer for is rebuilt when its session changes and kept when it
    /// does not: rebuilding it at every render would take it from under the pointer once a second.
    func testARowTheCoreDidNotAnswerForIsRebuiltOnlyWhenItChanges() {
        let snapshot = testSession(index: 0, title: "silent", phase: .idle, lastObservedAt: now)
        var renamed = snapshot
        renamed.title = "renamed"
        let silent = { (snapshot: SessionSnapshot) in
            HUDRowModel(snapshot: snapshot, layout: .standard, texts: .unanswered)
        }
        XCTAssertTrue(rowListUpdate(from: [silent(snapshot)], to: [silent(snapshot)]).changesNothing)
        XCTAssertEqual(rowListUpdate(from: [silent(snapshot)], to: [silent(renamed)]).rebuilt, [snapshot.id])
    }

    private func model(index: Int, title: String, phase: SessionPhase = .idle) -> HUDRowModel {
        HUDRowModel(
            snapshot: testSession(index: index, title: title, phase: phase, lastObservedAt: now),
            now: now,
            layout: .standard
        )
    }
}
