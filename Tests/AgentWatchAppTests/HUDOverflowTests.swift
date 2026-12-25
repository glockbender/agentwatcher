import AgentWatchCore
import AgentWatchCoreBridge
import AgentWatchTestSupport
import AppKit
import XCTest

@testable import AgentWatchApp

/// The two `+N` counters, measured on a list view that is really laid out and really
/// resized. Feeding synthetic rectangles to the counting function cannot catch a count
/// taken against a scroll view that has not finished moving.
@MainActor
final class HUDOverflowTests: XCTestCase {
    private let now = Date(timeIntervalSince1970: 7_000)

    func testNothingIsReportedHiddenWhenEveryRowFits() {
        let list = listView(sessionCount: 3)
        place(list, height: 300)

        XCTAssertEqual(list.hiddenSessions, .none)
        XCTAssertTrue(list.counterAbove.isHidden)
        XCTAssertTrue(list.counterBelow.isHidden)
    }

    func testRowsPastTheBottomAreReported() {
        let list = listView(sessionCount: 8)
        place(list, height: 60)

        XCTAssertGreaterThan(list.hiddenSessions.below, 0)
        XCTAssertEqual(list.hiddenSessions.above, 0, "nothing has been scrolled past yet")
    }

    /// Each counter says how many rows lie that way, and which way that is: both stand in one
    /// corner.
    func testEachCounterNamesItsSideAndItsCount() throws {
        let list = listView(sessionCount: 8)
        place(list, height: 80)
        let below = list.hiddenSessions.below
        XCTAssertGreaterThan(below, 0, "this size really does cut rows off")
        XCTAssertEqual(list.counterBelow.label.stringValue, "↓ +\(below)")

        try scrollToBottom(list)

        XCTAssertEqual(list.counterAbove.label.stringValue, "↑ +\(list.hiddenSessions.above)")
    }

    /// The complaint the two counters answer: one number counting both ways stood at the
    /// bottom of the list announcing sessions that had already been read. Each corner now
    /// reports only what lies that way, so the bottom one goes quiet exactly when there is
    /// nothing below — and the top one takes over.
    func testAtTheBottomOfTheListOnlyTheCounterAboveIsLeft() throws {
        let list = listView(sessionCount: 8)
        place(list, height: 80)
        XCTAssertGreaterThan(list.hiddenSessions.below, 0, "this size really does cut rows off")
        XCTAssertTrue(list.counterAbove.isHidden, "nothing is above the view at the top")

        try scrollToBottom(list)

        XCTAssertEqual(list.hiddenSessions.below, 0, "nothing is below the view any more")
        XCTAssertTrue(list.counterBelow.isHidden)
        XCTAssertGreaterThan(list.hiddenSessions.above, 0, "but the rows scrolled past are")
        XCTAssertFalse(list.counterAbove.isHidden)
    }

    /// A counter still counts every row that way, and when some of them need a person it
    /// names those too: `+5 · 2 need you`. Said in the words and colour the menu uses for
    /// that state, so a session left waiting past the edge is not only one of a number.
    func testACounterNamesTheHiddenRowsThatNeedYou() throws {
        // The widget puts the rows that need a person first, so at the bottom of the list
        // they are among the rows scrolled past.
        let list = listView(sessionCount: 8, phases: [0: .waitingForUser, 1: .failed])
        place(list, height: 80)
        XCTAssertEqual(list.hiddenNeedingYou.below, 0, "both rows that need you are in view at the top")
        XCTAssertEqual(list.counterBelow.label.stringValue, "↓ +\(list.hiddenSessions.below)")

        try scrollToBottom(list)

        let above = list.hiddenSessions.above
        XCTAssertGreaterThan(above, 2, "rows that do not need you are scrolled past too")
        XCTAssertEqual(list.hiddenNeedingYou.above, 2)
        let label = list.counterAbove.label
        XCTAssertEqual(label.stringValue, "↑ +\(above) · 2 need you")
        let urgent = (label.stringValue as NSString).range(of: "2 need you")
        XCTAssertEqual(
            label.attributedStringValue.attribute(.foregroundColor, at: urgent.location, effectiveRange: nil)
                as? NSColor,
            SessionAttention.needsPerson.accent)
    }

    /// Rows cut off by an edge stay as legible as the rest. A fade into the edge was tried
    /// and turned down by the owner: it dimmed the very rows being scrolled to, the scroller
    /// with them, and the counter already says that more lies that way.
    func testRowsAtAnEdgeAreNotFaded() throws {
        let list = listView(sessionCount: 20)
        place(list, height: 120)
        try scroll(list, by: 3 * (WidgetStyle.standard.rowHeight + WidgetStyle.standard.rowSpacing))
        XCTAssertGreaterThan(list.hiddenSessions.above, 0, "rows really are above")
        XCTAssertGreaterThan(list.hiddenSessions.below, 0, "rows really are below")

        // Where a fade would go: over the list as a whole, not over one row's lamp, which
        // has masks of its own.
        let scrollView = try XCTUnwrap(firstScrollView(in: list))
        let views: [NSView?] = [scrollView, scrollView.contentView, scrollView.documentView]
        for view in views.compactMap({ $0 }) {
            XCTAssertNil(view.layer?.mask, "\(type(of: view)) is masked")
        }
    }

    /// One row down is one row fewer still to come, and one more behind. The count used to
    /// stand still here: the row that left the top was counted the moment the row that
    /// arrived at the bottom stopped being.
    func testScrollingDownMovesARowFromOneCounterToTheOther() throws {
        let list = listView(sessionCount: 8)
        place(list, height: 80)
        let atTheTop = list.hiddenSessions
        XCTAssertGreaterThan(atTheTop.below, 1, "this size really does cut rows off")

        try scroll(list, by: WidgetStyle.standard.rowHeight + WidgetStyle.standard.rowSpacing)

        XCTAssertEqual(list.hiddenSessions.below, atTheTop.below - 1)
        XCTAssertEqual(list.hiddenSessions.above, atTheTop.above + 1)
    }

    /// The complaint this answers, measured on a real list rather than on rectangles: dragging
    /// the widget three points shorter clipped the last row by three points of its nineteen,
    /// and the counter stood up to announce a session that was in fact almost wholly on
    /// screen. Eight points short is over a third of the row, and then it is right to.
    /// The widget sizes itself from this height, and its list carries the Projects and Settings
    /// strip: every row fits only when the height counts the strip.
    func testTheSelfSizedHeightLeavesRoomForTheNavigationStrip() {
        let strip = WidgetStyle.standard.navigationHeight
        let fits = HUDSessionListView.selfSizedHeight(
            sessionCount: 4, usageLimits: [], background: .graphite, navigation: true)

        let sized = listView(sessionCount: 4)
        place(sized, height: fits - strip)
        XCTAssertEqual(sized.hiddenSessions, .none)

        let withoutStrip = listView(sessionCount: 4)
        place(
            withoutStrip,
            height: HUDSessionListView.selfSizedHeight(
                sessionCount: 4, usageLimits: [], background: .graphite) - strip)
        XCTAssertEqual(withoutStrip.hiddenSessions.below, 1, "the strip takes a row's worth of the list")
    }

    func testAWidgetShortByAFewPointsDoesNotAnnounceTheRowItClips() {
        let fits = HUDSessionListView.selfSizedHeight(sessionCount: 4, usageLimits: [], background: .graphite)

        let barely = listView(sessionCount: 4)
        place(barely, height: fits - 3)
        XCTAssertEqual(barely.hiddenSessions, .none, "the last row is clipped by 3 points of 19 and still readable")
        XCTAssertTrue(barely.counterBelow.isHidden)

        let properly = listView(sessionCount: 4)
        place(properly, height: fits - 8)
        XCTAssertEqual(properly.hiddenSessions.below, 1, "8 points of 19 is past the third and worth saying")
        XCTAssertFalse(properly.counterBelow.isHidden)
    }

    /// The two features have to hold together: the badge answers for what is cut off, and the
    /// scale changes how tall a row is. The allowance is a fraction of the row's own frame, so
    /// it follows the scale without being told — 3.6 points at half size, 11.4 at double.
    /// Stated at every size on offer, because a fraction swapped for a count of points would
    /// pass at 100% and be wrong everywhere else.
    func testTheAllowanceFollowsTheSizeThePersonChose() {
        for scale in WidgetSettingsStore.offeredScales {
            let style = WidgetStyle(scale: scale)
            let fits = HUDSessionListView.selfSizedHeight(
                sessionCount: 4, usageLimits: [], background: .graphite, style: style
            )
            let allowance = style.rowHeight * 0.3
            let percent = Int(scale * 100)

            let under = listView(sessionCount: 8, style: style)
            place(under, height: fits - (allowance - 1), style: style)
            let over = listView(sessionCount: 8, style: style)
            place(over, height: fits - (allowance + 1), style: style)

            XCTAssertEqual(
                over.hiddenSessions.below,
                under.hiddenSessions.below + 1,
                "at \(percent)% the row clipped past the allowance counts and the one under it does not"
            )
        }
    }

    /// The widget keeps the place a scrolled list was left at, and hands it to the list it
    /// builds next. The complaint this answers: it did not keep it. Dragging the widget's
    /// width, choosing a new size, changing the theme — anything that makes the list
    /// afresh rather than reusing it — dropped a scrolled list back to the top.
    ///
    /// The cause was the moment, not the intent: the offset was applied from `layout()`, and
    /// a parent lays out before its children, so the rows still had no height and the clip
    /// view clamped the offset to nothing. The one-shot flag was spent by then, so no later
    /// pass tried again.
    func testTheListOpensWhereItWasLeft() throws {
        let oneRow = WidgetStyle.standard.rowHeight + WidgetStyle.standard.rowSpacing

        let list = listView(sessionCount: 8, restoredScrollOffset: NSPoint(x: 0, y: 2 * oneRow))
        place(list, height: 80)

        let scrollView = try XCTUnwrap(firstScrollView(in: list))
        XCTAssertEqual(
            scrollView.documentVisibleRect.minY,
            2 * oneRow,
            accuracy: 0.5,
            "the list has to open two rows down, where it was left"
        )
    }

    /// The whole chain a rebuild really goes through, in the arrangement the widget uses: the
    /// list inside `HUDContentContainer`, scrolled by a person, then swapped for a new one
    /// built from the offset that was reported back. The unit above checks the new list alone;
    /// this checks that the old one does not report a scroll of its own while it is being
    /// taken down, after the controller has already read the offset — which would hand the
    /// next list a place nobody was at.
    func testARebuiltListOpensWhereThePersonLeftTheOneBefore() throws {
        let oneRow = WidgetStyle.standard.rowHeight + WidgetStyle.standard.rowSpacing
        var saved: NSPoint?
        let container = HUDContentContainer()
        let window = NSWindow(
            contentRect: NSRect(x: 0, y: 0, width: 400, height: 80),
            styleMask: [.borderless],
            backing: .buffered,
            defer: false
        )
        window.contentView = container

        func build(offset: NSPoint?) -> HUDSessionListView {
            HUDSessionListView(
                models: rowModels((0..<8).map { session(index: $0) }, now: now),
                usageLimits: [],
                now: now,
                availableWidth: 400,
                focus: { _ in },
                remove: { _ in },
                background: .graphite,
                lampScheme: LampScheme(),
                backgroundOpacity: 1,
                restoredScrollOffset: offset,
                onScroll: { saved = $0 }
            )
        }

        let before = build(offset: nil)
        container.setBody(before)
        window.setContentSize(NSSize(width: 400, height: 80))
        container.layoutSubtreeIfNeeded()
        try scroll(before, by: 2 * oneRow)
        XCTAssertEqual(saved?.y ?? -1, 2 * oneRow, accuracy: 0.5, "the scroll is reported back to be kept")

        // What the controller does: read the remembered place, then swap the body for a list
        // built from it.
        let after = build(offset: saved)
        container.setBody(after)
        container.layoutSubtreeIfNeeded()

        let scrollView = try XCTUnwrap(firstScrollView(in: after))
        XCTAssertEqual(
            scrollView.documentVisibleRect.minY,
            2 * oneRow,
            accuracy: 0.5,
            "the rebuilt list opens where the person left the one before it"
        )
        XCTAssertEqual(saved?.y ?? -1, 2 * oneRow, accuracy: 0.5, "and the place survives the swap")
    }

    /// And the counters have to agree with it on the first layout, without waiting for a
    /// wheel: two rows behind the view is two rows the upper capsule has to be reporting
    /// before anybody touches the widget.
    func testBothCountersAgreeWithTheRestoredPlace() {
        let oneRow = WidgetStyle.standard.rowHeight + WidgetStyle.standard.rowSpacing
        let fromTheTop = listView(sessionCount: 8)
        place(fromTheTop, height: 80)

        let list = listView(sessionCount: 8, restoredScrollOffset: NSPoint(x: 0, y: 2 * oneRow))
        place(list, height: 80)

        XCTAssertEqual(list.hiddenSessions.above, 2, "two rows were scrolled past before the rebuild")
        XCTAssertFalse(list.counterAbove.isHidden)
        XCTAssertEqual(list.hiddenSessions.below, fromTheTop.hiddenSessions.below - 2)
    }

    /// A place the list can no longer reach — the sessions that made it that long have gone
    /// — must not leave the list stuck, nor stop it reporting where it is scrolled to
    /// afterwards. It lands as far down as it can and carries on.
    func testAPlaceTheListCanNoLongerReachStillLeavesItWorking() throws {
        var reported: [NSPoint] = []
        let list = HUDSessionListView(
            models: rowModels((0..<3).map { session(index: $0) }, now: now),
            usageLimits: [],
            now: now,
            availableWidth: 400,
            focus: { _ in },
            remove: { _ in },
            background: .graphite,
            lampScheme: LampScheme(),
            backgroundOpacity: 1,
            restoredScrollOffset: NSPoint(x: 0, y: 4_000),
            onScroll: { reported.append($0) }
        )
        place(list, height: 60)
        let scrollView = try XCTUnwrap(firstScrollView(in: list))
        let document = try XCTUnwrap(scrollView.documentView)

        XCTAssertEqual(
            scrollView.documentVisibleRect.maxY,
            document.frame.height,
            accuracy: 0.5,
            "as far down as three rows go, and no further"
        )

        try scroll(list, by: -10)
        XCTAssertFalse(reported.isEmpty, "and a scroll after that is still reported back")
    }

    /// The counter used to sit under the list and take a strip of height from it, so it was partly
    /// the cause of what it reported; then it lay over the end rows and hid what those say. In the
    /// strip that is there anyway it costs the rows neither.
    func testTheCountersCostTheRowsNothingAndCoverNoneOfThem() throws {
        for scale in WidgetSettingsStore.offeredScales {
            let style = WidgetStyle(scale: scale)
            for base: CGFloat in [200, 420] {
                let label = "\(Int(base)) points at \(Int(scale * 100))%"
                let width = style.points(base)
                let list = listView(
                    sessionCount: 40, phases: [0: .waitingForUser], usageLimits: [limits], style: style, width: width)
                let height = 5 * (style.rowHeight + style.rowSpacing) + 60 * scale
                place(list, width: width, height: height, style: style)
                let scrollView = try XCTUnwrap(firstScrollView(in: list))
                let atTheTop = scrollView.frame
                // Two digits on each side.
                try scroll(list, by: 15 * (style.rowHeight + style.rowSpacing))

                XCTAssertGreaterThan(list.hiddenSessions.above, 9, label)
                XCTAssertGreaterThan(list.hiddenSessions.below, 9, label)
                XCTAssertEqual(scrollView.frame, atTheTop, label)

                let strip = try XCTUnwrap(list.strip)
                XCTAssertFalse(strip.frame.intersects(scrollView.frame), label)
                let shown = strip.subviews.filter { !$0.isHidden }
                XCTAssertEqual(shown.count, 4, "two buttons and two counters, \(label)")
                for (index, view) in shown.enumerated() {
                    XCTAssertTrue(strip.bounds.contains(view.frame), "\(view.frame) leaves the strip, \(label)")
                    for other in shown.dropFirst(index + 1) {
                        XCTAssertFalse(
                            view.frame.intersects(other.frame), "\(view.frame) meets \(other.frame), \(label)")
                    }
                }
            }
        }
    }

    /// Where the words of the buttons and the counters do not fit side by side the buttons show
    /// their symbols, and where that is not enough the counters keep the number alone. The border
    /// still says that somebody waits, and what is heard stays whole.
    func testTheStripGivesUpTheButtonsWordsFirstAndTheCountersWordsNext() throws {
        let middle = 3 * (WidgetStyle.standard.rowHeight + WidgetStyle.standard.rowSpacing)
        func strip(width: CGFloat, scrolledBy offset: CGFloat) throws -> HUDStrip {
            // By arrival, so that one of those waiting is past each end.
            let list = listView(
                sessionCount: 12, phases: [0: .waitingForUser, 1: .waitingForUser, 2: .waitingForUser], width: width)
            place(list, width: width, height: 100)
            try scroll(list, by: offset)
            return try XCTUnwrap(list.strip)
        }
        func symbolsShown(_ strip: HUDStrip) -> Bool {
            strip.subviews.compactMap { $0 as? HUDActionButton }.filter { !$0.isHidden }
                .allSatisfy { $0.imagePosition == .imageOnly }
        }

        let wide = try strip(width: 420, scrolledBy: middle)
        XCTAssertFalse(symbolsShown(wide))
        XCTAssertEqual(wide.above.label.stringValue, "↑ +3 · 3 need you")

        let narrow = try strip(width: 240, scrolledBy: middle)
        XCTAssertTrue(symbolsShown(narrow))
        XCTAssertEqual(narrow.above.label.stringValue, "↑ +3 · 3 need you")

        let narrowest = try strip(width: 200, scrolledBy: middle)
        XCTAssertTrue(symbolsShown(narrowest))
        XCTAssertEqual(narrowest.above.label.stringValue, "↑ +3")
        XCTAssertEqual(narrowest.above.accessibilityLabel(), "+3 · 3 need you above")
        XCTAssertEqual(
            narrowest.above.layer?.borderColor,
            SessionAttention.needsPerson.accent
                .withAlphaComponent(ThemeInUse.timing.widget.counterBorder).cgColor)
    }

    /// The rest of the strip moves the widget, so a counter takes no press.
    func testNeitherCounterTakesClicks() throws {
        let list = listView(sessionCount: 8)
        place(list, height: 60)
        let strip = try XCTUnwrap(list.strip)

        for badge in [strip.above, strip.below] {
            XCTAssertNil(badge.hitTest(NSPoint(x: badge.bounds.midX, y: badge.bounds.midY)))
        }
        let counter = NSPoint(
            x: strip.frame.minX + strip.below.frame.midX, y: strip.frame.minY + strip.below.frame.midY)
        XCTAssertNil(strip.hitTest(counter), "and the strip hands it on to the widget")
    }

    // MARK: - The limits under the rows

    private var limits: AgentUsageLimits {
        AgentUsageLimits(
            source: .claude, fiveHour: .init(usedPercentage: 21, resetsAt: now + 3_600),
            sevenDay: .init(usedPercentage: 3, resetsAt: now + 86_400 * 3), observedAt: now)
    }

    private func limitsLine(in list: HUDSessionListView) -> NSTextField? {
        allSubviews(of: list).compactMap { $0 as? NSTextField }.first { $0.stringValue.hasPrefix("Claude") }
    }

    /// The line in full does not fit a narrow widget, and cut at its end it lost the week. The
    /// menu's short form says both windows.
    func testANarrowWidgetSaysTheLimitsInTheirShortForm() throws {
        let full = widgetUsageText(for: limits)
        let wide = try XCTUnwrap(limitsLine(in: listView(sessionCount: 2, usageLimits: [limits], width: 420)))
        XCTAssertEqual(wide.stringValue, full)

        let narrow = try XCTUnwrap(limitsLine(in: listView(sessionCount: 2, usageLimits: [limits], width: 200)))
        XCTAssertEqual(narrow.stringValue, "Claude 5h 21% · 7d 3%")
    }

    /// The short form has no times in it, so it says itself when a window has started again.
    func testTheShortFormOfTheLimitsFollowsTheMoment() throws {
        let list = listView(sessionCount: 2, usageLimits: [limits], width: 200)
        let line = try XCTUnwrap(limitsLine(in: list))

        list.apply(models: rowModels((0..<2).map { session(index: $0) }, now: now + 3_700), now: now + 3_700)

        XCTAssertEqual(line.stringValue, "Claude 5h expired · 7d 3%")
        XCTAssertEqual(list.limitsChangeAt, now + 86_400 * 3)
    }

    /// The moments the widget wakes for are the ones at which the core changes a word: checked
    /// against its words, a second to each side.
    func testTheShortFormChangesExactlyWhenTheWidgetWakes() throws {
        func figures(fiveHour: Date?, sevenDay: Date?) -> AgentUsageLimits {
            AgentUsageLimits(
                source: .claude, fiveHour: .init(usedPercentage: 21, resetsAt: fiveHour),
                sevenDay: .init(usedPercentage: 3, resetsAt: sevenDay), observedAt: now)
        }
        for limits in [
            limits, figures(fiveHour: nil, sevenDay: nil), figures(fiveHour: now - 60, sevenDay: now + 90),
        ] {
            var moment = now
            var words = widgetUsageText(for: limits, compactAt: moment)
            for _ in 0..<2 {
                let change = try XCTUnwrap(CardCore.shortUsageChange([limits], after: moment))
                XCTAssertEqual(widgetUsageText(for: limits, compactAt: change - 1), words)
                let next = widgetUsageText(for: limits, compactAt: change)
                XCTAssertNotEqual(next, words)
                (moment, words) = (change, next)
            }
            XCTAssertNil(CardCore.shortUsageChange([limits], after: moment))
        }
        XCTAssertNil(listView(sessionCount: 2, usageLimits: [limits], width: 420).limitsChangeAt)
    }

    /// What VoiceOver reaches: the element AppKit hands out for the line, not the view it is in.
    func testTheLimitsAndTheCountersAreHeardOnceAndWhole() throws {
        let list = listView(sessionCount: 8, usageLimits: [limits], width: 200)
        place(list, width: 200, height: 80)
        let line = try XCTUnwrap(limitsLine(in: list))
        let element = try XCTUnwrap(NSAccessibility.unignoredDescendant(of: line) as? NSAccessibilityProtocol)
        XCTAssertEqual(line.stringValue, "Claude 5h 21% · 7d 3%")
        XCTAssertEqual(element.accessibilityValue() as? String, widgetUsageText(for: limits))
        list.apply(models: rowModels((0..<8).map { session(index: $0) }, now: now + 3_700), now: now + 3_700)
        XCTAssertEqual(line.stringValue, "Claude 5h expired · 7d 3%")
        XCTAssertEqual(element.accessibilityValue() as? String, widgetUsageText(for: limits))
        XCTAssertEqual(try XCTUnwrap(list.strip).below.accessibilityChildren()?.count, 0)

        let newer = AgentUsageLimits(source: .claude, fiveHour: .init(usedPercentage: 40), observedAt: now + 60)
        list.apply(models: rowModels((0..<8).map { session(index: $0) }, now: now), usageLimits: [newer], now: now)
        XCTAssertEqual(element.accessibilityValue() as? String, widgetUsageText(for: newer))
    }

    /// The theme can change a counter's colours while the counts stay as they are.
    func testACounterFollowsTheThemeWithoutANewList() throws {
        let sessions = (0..<8).map { session(index: $0) }
        let list = listView(sessionCount: 8)
        place(list, height: 80)
        let badge = list.counterBelow
        let before = try XCTUnwrap(badge.layer?.borderColor)

        let timing = ThemeInUse.timing
        defer { ThemeInUse.timing = timing }
        ThemeInUse.timing.widget.counterBorderQuiet = timing.widget.counterBorderQuiet / 2
        XCTAssertFalse(list.apply(models: rowModels(sessions, now: now), now: now), "no row changed")

        let after = try XCTUnwrap(badge.layer?.borderColor)
        XCTAssertEqual(after.alpha, before.alpha / 2, accuracy: 0.01)
        XCTAssertFalse(badge.isHidden)
    }

    /// Every row that is wholly in view, top to bottom. The first and the last of them are the
    /// rows the two badges land on.
    private func wholeRowsInView(of list: HUDSessionListView) throws -> [HUDSessionRowView] {
        let scrollView = try XCTUnwrap(firstScrollView(in: list))
        let visible = scrollView.documentVisibleRect
        return list.rows.filter { visible.contains($0.frame) }
    }

    private func firstScrollView(in view: NSView) -> NSScrollView? {
        if let scrollView = view as? NSScrollView {
            return scrollView
        }
        return view.subviews.lazy.compactMap { self.firstScrollView(in: $0) }.first
    }

    /// Moves the list the way a wheel does, and lets the count settle afterwards.
    private func scroll(_ list: HUDSessionListView, by delta: CGFloat) throws {
        let scrollView = try XCTUnwrap(firstScrollView(in: list))
        // The document view is flipped, so a larger `y` is further down the list.
        scrollView.contentView.scroll(to: NSPoint(x: 0, y: scrollView.documentVisibleRect.minY + delta))
        scrollView.reflectScrolledClipView(scrollView.contentView)
        settle(list)
    }

    private func scrollToBottom(_ list: HUDSessionListView) throws {
        let scrollView = try XCTUnwrap(firstScrollView(in: list))
        let document = try XCTUnwrap(scrollView.documentView)
        try scroll(list, by: document.bounds.height - scrollView.documentVisibleRect.maxY)
    }

    private func colourDistance(_ a: NSColor, _ b: NSColor) -> CGFloat {
        guard
            let left = a.usingColorSpace(.deviceRGB),
            let right = b.usingColorSpace(.deviceRGB)
        else { return 0 }
        return abs(left.redComponent - right.redComponent)
            + abs(left.greenComponent - right.greenComponent)
            + abs(left.blueComponent - right.blueComponent)
    }

    /// The complaint this answers: after a few resizes the widget claimed sessions were
    /// hidden while all of them were visible.
    func testGrowingTheWidgetBackClearsTheCount() {
        let list = listView(sessionCount: 4)
        place(list, height: 300)
        place(list, height: 50)
        XCTAssertGreaterThan(list.hiddenSessions.below, 0, "this size really does cut rows off")

        place(list, height: 300)

        XCTAssertEqual(list.hiddenSessions, .none, "every row fits again, so nothing is hidden")
    }

    /// Rows the diff inserts and removes have to move the counter the way a rebuild did. The
    /// count is taken from real frames after layout, and a row `apply` has just inserted has
    /// none until the pass that follows.
    func testTheCounterFollowsRowsTheDiffAddsAndRemoves() {
        let list = listView(sessionCount: 3)
        place(list, height: 300)
        XCTAssertEqual(list.hiddenSessions, .none)

        list.apply(models: rowModels((0..<30).map { session(index: $0) }, now: now), now: now)
        list.layoutSubtreeIfNeeded()
        XCTAssertGreaterThan(list.hiddenSessions.below, 0, "thirty rows do not fit in 300 points")

        list.apply(models: rowModels((0..<3).map { session(index: $0) }, now: now), now: now)
        list.layoutSubtreeIfNeeded()
        XCTAssertEqual(list.hiddenSessions, .none, "every row fits again, so nothing is hidden")
    }

    /// Widening changes no vertical fact, so it must not change the count — and the rows
    /// here are deliberately far wider than the narrow widget, which is the situation that
    /// used to make the counter claim sessions were missing while all of them were visible.
    func testARowWiderThanTheWidgetIsNotCountedAsHidden() {
        let list = listView(sessionCount: 4, title: String(repeating: "очень длинное имя ", count: 12))
        place(list, width: 240, height: 300)
        let narrow = list.hiddenSessions

        place(list, width: 900, height: 300)

        XCTAssertEqual(narrow, .none, "every row fits vertically, however far it runs off the side")
        XCTAssertEqual(list.hiddenSessions, narrow, "width is not a vertical fact")
    }

    /// A tooltip needs about a second of hovering over a view that is still there. The list
    /// used to be rebuilt from scratch on every tick, so the view under the pointer was
    /// destroyed before any tooltip could appear.
    func testATickAdvancesTheTimersWithoutReplacingASingleRow() throws {
        let list = listView(sessionCount: 3)
        place(list, height: 300)
        let before = rows(in: list)
        let firstTimer = try XCTUnwrap(timerText(in: try XCTUnwrap(before.first)))

        list.refreshTimers(now: now.addingTimeInterval(125))

        let after = rows(in: list)
        XCTAssertEqual(after.count, before.count)
        for (old, new) in zip(before, after) {
            XCTAssertTrue(old === new, "the row under the pointer has to survive a tick")
        }
        XCTAssertEqual(firstTimer, "0s")
        XCTAssertEqual(timerText(in: try XCTUnwrap(after.first)), "2m")
    }

    /// A tick that reads the same must write nothing: writing marks the label for redraw,
    /// and a redraw here re-blurs the translucent panel behind it. Measured, 96 of 2400
    /// ticks over five minutes of eight rows read differently.
    func testATickThatReadsTheSameWritesNothing() {
        let list = listView(sessionCount: 3)
        place(list, height: 200)
        // A minute in, the timers read in whole minutes and stay put for the next 59 seconds.
        list.refreshTimers(now: now.addingTimeInterval(90))

        XCTAssertEqual(list.refreshTimers(now: now.addingTimeInterval(91)), 0)
        XCTAssertEqual(list.refreshTimers(now: now.addingTimeInterval(100)), 0)
    }

    func testATickThatReadsDifferentlyWritesEveryRowThatChanged() {
        let list = listView(sessionCount: 3)
        place(list, height: 200)
        list.refreshTimers(now: now.addingTimeInterval(1))

        // Past the minute mark the timers switch from seconds to minutes.
        XCTAssertEqual(list.refreshTimers(now: now.addingTimeInterval(61)), 3)
    }

    private func rows(in list: HUDSessionListView) -> [HUDSessionRowView] {
        allSubviews(of: list).compactMap { $0 as? HUDSessionRowView }
    }

    private func timerText(in row: HUDSessionRowView) -> String? {
        row.arrangedSubviews.compactMap { $0 as? NSTextField }.first?.stringValue
    }

    private func allSubviews(of view: NSView) -> [NSView] {
        view.subviews.flatMap { [$0] + allSubviews(of: $0) }
    }

    /// A legacy scroller takes 15 measured points out of the clip view, and the name budget
    /// is computed against the full width — so a widget on a system set to "show scroll bars
    /// always" would size names for room they do not have.
    func testTheListReservesOnlyTheSlimLaneWhateverTheSystemScrollerStyleIs() throws {
        let list = listView(sessionCount: 6)
        place(list, width: 300, height: 80)

        let scrollView = try XCTUnwrap(allSubviews(of: list).compactMap { $0 as? NSScrollView }.first)

        XCTAssertEqual(scrollView.scrollerStyle, .overlay)
        XCTAssertEqual(scrollView.contentView.frame.width, scrollView.frame.width - 8, accuracy: 0.5)
    }

    func testVisibleScrollbarIsNarrowAndDoesNotCoverDismissButtons() throws {
        for scale in [CGFloat(0.5), 1, 2] {
            let style = WidgetStyle(scale: scale)
            let list = listView(sessionCount: 12, phase: .completed, style: style)
            place(list, width: 400, height: 120, style: style)
            let scroll = try XCTUnwrap(firstScrollView(in: list))
            scroll.flashScrollers()
            list.layoutSubtreeIfNeeded()
            let scroller = try XCTUnwrap(scroll.verticalScroller)
            XCTAssertLessThanOrEqual(scroller.frame.width, 6)
            let track = scroller.convert(scroller.bounds, to: list)
            for row in try wholeRowsInView(of: list) {
                let button = try XCTUnwrap(allSubviews(of: row).compactMap { $0 as? RowDismissButton }.first)
                let frame = button.convert(button.bounds, to: list)
                XCTAssertFalse(
                    frame.intersects(track), "The scroller must not cover the dismiss button at scale \(scale)")
            }
        }
    }

    func testNarrowViewportKeepsVisibleDismissButtonsOutsideScrollbarAtEveryHorizontalOffset() throws {
        let list = listView(sessionCount: 12, phase: .completed, style: WidgetStyle(scale: 2))
        place(list, width: 180, height: 120, style: WidgetStyle(scale: 2))
        let scroll = try XCTUnwrap(firstScrollView(in: list))
        let document = try XCTUnwrap(scroll.documentView)
        let overflow = document.frame.width - scroll.contentView.bounds.width
        XCTAssertGreaterThan(overflow, 0, "The regression needs horizontal overflow")
        var visibleButtons = 0
        for step in 0...20 {
            scroll.contentView.scroll(to: NSPoint(x: overflow * CGFloat(step) / 20, y: 0))
            scroll.reflectScrolledClipView(scroll.contentView)
            scroll.flashScrollers()
            list.layoutSubtreeIfNeeded()
            let scroller = try XCTUnwrap(scroll.verticalScroller)
            let track = scroller.convert(scroller.bounds, to: list)
            let viewport = scroll.contentView.convert(scroll.contentView.bounds, to: list)
            XCTAssertFalse(viewport.intersects(track))
            for row in rows(in: list) {
                let button = try XCTUnwrap(allSubviews(of: row).compactMap { $0 as? RowDismissButton }.first)
                let visible = button.convert(button.bounds, to: list).intersection(viewport)
                if visible.isEmpty { continue }
                visibleButtons += 1
                XCTAssertFalse(visible.intersects(track), "Offset \(step): visible button covered")
            }
        }
        XCTAssertGreaterThan(visibleButtons, 0)
    }

    func testRealMouseDismissesBesideVisibleScrollbarWithoutDraggingWidget() throws {
        guard ProcessInfo.processInfo.environment["SCROLLER_CLICK_PROBE"] == "1" else {
            throw XCTSkip("Set SCROLLER_CLICK_PROBE=1 for a real mouse check")
        }
        XCTAssertTrue(AXIsProcessTrusted(), "Accessibility permission is required")
        NSApplication.shared.setActivationPolicy(.accessory)
        NSApplication.shared.finishLaunching()
        var removed: [SessionSnapshot] = []
        let list = HUDSessionListView(
            models: rowModels((0..<12).map { session(index: $0, phase: .disconnected) }, now: now),
            usageLimits: [], now: now, availableWidth: 339, focus: { _ in },
            remove: { removed.append($0) }, background: .defaultBackground, lampScheme: LampScheme(),
            backgroundOpacity: 1, restoredScrollOffset: nil, onScroll: { _ in })
        let panel = HUDPanel(
            contentRect: NSRect(x: 180, y: 180, width: 339, height: 120),
            styleMask: [.titled, .fullSizeContentView, .nonactivatingPanel], backing: .buffered, defer: false)
        panel.isReleasedWhenClosed = false
        panel.isMovableByWindowBackground = true
        panel.titleVisibility = .hidden
        panel.titlebarAppearsTransparent = true
        panel.contentView = list
        panel.level = .floating
        panel.hideStandardButtons()
        panel.orderFrontRegardless()
        NSApplication.shared.activate(ignoringOtherApps: true)
        RunLoop.current.run(until: Date().addingTimeInterval(0.3))
        defer { panel.close() }
        settle(list)
        let scroll = try XCTUnwrap(firstScrollView(in: list))
        scroll.flashScrollers()
        let row = try XCTUnwrap(wholeRowsInView(of: list).first)
        let button = try XCTUnwrap(allSubviews(of: row).compactMap { $0 as? RowDismissButton }.first)
        XCTAssertTrue(button.isEnabled)
        let before = panel.frame
        let screenPoint = panel.convertPoint(
            toScreen: button.convert(NSPoint(x: button.bounds.midX, y: button.bounds.midY), to: nil))
        let top = try XCTUnwrap(NSScreen.screens.first).frame.maxY
        let point = CGPoint(x: screenPoint.x, y: top - screenPoint.y)
        for type in [CGEventType.leftMouseDown, .leftMouseUp] {
            try XCTUnwrap(
                CGEvent(mouseEventSource: nil, mouseType: type, mouseCursorPosition: point, mouseButton: .left)
            )
            .post(tap: .cghidEventTap)
        }
        let deadline = Date().addingTimeInterval(3)
        while removed.isEmpty && Date() < deadline {
            if let event = NSApplication.shared.nextEvent(
                matching: .any, until: Date().addingTimeInterval(0.05), inMode: .default, dequeue: true)
            {
                NSApplication.shared.sendEvent(event)
            }
        }
        XCTAssertEqual(removed.count, 1, "The real click must reach the dismiss action exactly once")
        XCTAssertEqual(panel.frame, before, "Dismissing must not move the widget")
    }

    /// The window height and the content it frames come from one place now. This checks that
    /// the number the window is sized to is the height a real list of that many rows takes.
    func testTheSelfSizedHeightMatchesWhatTheListActuallyLaysOut() {
        for count in [1, 2, 4, 8] {
            let list = listView(sessionCount: count)
            let expected = HUDSessionListView.selfSizedHeight(
                sessionCount: count,
                usageLimits: [],
                background: .graphite
            )
            place(list, height: expected)

            let rows = allSubviews(of: list).compactMap { $0 as? HUDSessionRowView }
            XCTAssertEqual(rows.count, count)
            XCTAssertEqual(
                hiddenRows(
                    rowFrames: rows.map(\.frame),
                    visibleRect: try! XCTUnwrap(
                        allSubviews(of: list).compactMap { $0 as? NSScrollView }.first
                    ).documentVisibleRect
                ),
                .none,
                "\(count) rows must all fit in the height the widget was sized to"
            )
        }
    }

    /// And it matches at every size the widget can be drawn at. The height the window is
    /// given and the height its rows take are computed from the same style, so a scale that
    /// reached one of them and not the other shows up as rows cut off by the widget's own
    /// bottom edge.
    func testTheSelfSizedHeightMatchesAtEverySizeOnOffer() throws {
        for scale in WidgetSettingsStore.offeredScales {
            let style = WidgetStyle(scale: scale)
            let list = listView(sessionCount: 4, style: style)
            let expected = HUDSessionListView.selfSizedHeight(
                sessionCount: 4,
                usageLimits: [],
                background: .graphite,
                style: style
            )
            place(list, height: expected, style: style)

            let rows = allSubviews(of: list).compactMap { $0 as? HUDSessionRowView }
            let scrollView = try XCTUnwrap(allSubviews(of: list).compactMap { $0 as? NSScrollView }.first)
            XCTAssertEqual(
                hiddenRows(rowFrames: rows.map(\.frame), visibleRect: scrollView.documentVisibleRect),
                .none,
                "at \(Int(scale * 100))% the rows do not fit the height the widget was sized to"
            )
        }
    }

    /// A larger widget needs more room for the same sessions. Stated on its own because the
    /// test above would still pass if the height stopped following the scale and every row
    /// stopped growing with it too.
    func testALargerWidgetAsksForMoreHeight() {
        let small = HUDSessionListView.selfSizedHeight(
            sessionCount: 4, usageLimits: [], background: .graphite, style: .standard)
        let large = HUDSessionListView.selfSizedHeight(
            sessionCount: 4, usageLimits: [], background: .graphite, style: WidgetStyle(scale: 2))

        XCTAssertGreaterThan(large, small * 1.5, "four rows at twice the size are not nearly twice as tall")
    }

    /// The usage block is part of that height, so a widget showing account limits has to be
    /// taller than the same list without them — by the block plus its divider, not by a
    /// guess at a label's height.
    func testTheUsageBlockAddsItsOwnMeasuredHeight() {
        let bare = HUDSessionListView.selfSizedHeight(sessionCount: 3, usageLimits: [], background: .graphite)
        let withUsage = HUDSessionListView.selfSizedHeight(
            sessionCount: 3,
            usageLimits: [AgentUsageLimits(source: .claude, fiveHour: .init(usedPercentage: 17), observedAt: now)],
            background: .graphite
        )

        XCTAssertGreaterThan(withUsage - bare, 15, "a row of text plus a separator and its gaps")
        XCTAssertLessThan(withUsage - bare, 40, "and not much more than that")
    }

    func testAnEmptyListIsGivenNoHeightOfItsOwn() {
        XCTAssertEqual(
            HUDSessionListView.selfSizedHeight(sessionCount: 0, usageLimits: [], background: .graphite),
            0,
            "the empty state has its own height and this must not compete with it"
        )
    }

    /// Taking the count used to change a constraint, and the count is taken inside AppKit's
    /// own layout pass — so the layout engine was asked to run while it was already running.
    /// Captured in the running app as `_layoutSubtreeWithOldSize:` recursing on itself until
    /// the widget stopped answering the pointer.
    ///
    /// This drives the count up and down repeatedly and counts the layout passes it costs.
    func testChangingTheCountDoesNotSetOffAnotherLayoutPass() {
        let list = CountingListView(
            models: rowModels((0..<6).map { session(index: $0) }, now: now),
            usageLimits: [],
            now: now,
            availableWidth: 300,
            focus: { _ in },
            remove: { _ in },
            background: .graphite,
            lampScheme: LampScheme(),
            backgroundOpacity: 1,
            restoredScrollOffset: nil,
            onScroll: { _ in }
        )
        let window = NSWindow(
            contentRect: NSRect(x: 0, y: 0, width: 300, height: 200),
            styleMask: [.borderless],
            backing: .buffered,
            defer: false
        )
        window.contentView = list
        list.layoutSubtreeIfNeeded()

        // Heights chosen so the counter has to change on every step: all six rows fit at
        // 200, none at 40.
        list.layoutPasses = 0
        for height in [40.0, 200.0, 40.0, 200.0, 60.0, 200.0] {
            window.setContentSize(NSSize(width: 300, height: height))
            list.layoutSubtreeIfNeeded()
        }

        XCTAssertGreaterThan(list.hiddenSessions.below, -1)
        XCTAssertLessThanOrEqual(
            list.layoutPasses,
            12,
            "six size changes, at most two passes each — more means a pass is causing the next"
        )
    }

    /// The restore now happens inside the rows' own frame change, which AppKit delivers in the
    /// middle of a layout pass — and scrolling a clip view there is the sort of thing that
    /// asks the layout engine to run while it is already running. That is what hung the widget
    /// once, captured as `_layoutSubtreeWithOldSize:` recursing on itself, so it is counted
    /// rather than assumed.
    func testRestoringThePlaceDoesNotSetOffAnotherLayoutPass() {
        let oneRow = WidgetStyle.standard.rowHeight + WidgetStyle.standard.rowSpacing
        let list = CountingListView(
            models: rowModels((0..<20).map { session(index: $0) }, now: now),
            usageLimits: [],
            now: now,
            availableWidth: 300,
            focus: { _ in },
            remove: { _ in },
            background: .graphite,
            lampScheme: LampScheme(),
            backgroundOpacity: 1,
            restoredScrollOffset: NSPoint(x: 0, y: 5 * oneRow),
            onScroll: { _ in }
        )
        let window = NSWindow(
            contentRect: NSRect(x: 0, y: 0, width: 300, height: 120),
            styleMask: [.borderless],
            backing: .buffered,
            defer: false
        )
        window.contentView = list

        list.layoutPasses = 0
        list.layoutSubtreeIfNeeded()
        list.layoutSubtreeIfNeeded()

        XCTAssertEqual(list.hiddenSessions.above, 5, "the place really was restored in this pass")
        XCTAssertLessThanOrEqual(
            list.layoutPasses,
            4,
            "two asked-for passes, at most one more each — beyond that a pass is causing the next"
        )
    }

    private func listView(
        sessionCount: Int,
        title: String? = nil,
        phase: SessionPhase = .executing,
        phases: [Int: SessionPhase] = [:],
        usageLimits: [AgentUsageLimits] = [],
        style: WidgetStyle = .standard,
        width: CGFloat = 400,
        restoredScrollOffset: NSPoint? = nil
    ) -> HUDSessionListView {
        HUDSessionListView(
            models: rowModels(
                (0..<sessionCount).map { session(index: $0, title: title, phase: phases[$0] ?? phase) },
                now: now
            ),
            usageLimits: usageLimits,
            now: now,
            availableWidth: width,
            focus: { _ in },
            remove: { _ in },
            background: .graphite,
            lampScheme: LampScheme(),
            backgroundOpacity: 1,
            style: style,
            navigation: HUDNavigation(projects: {}, settings: {}),
            restoredScrollOffset: restoredScrollOffset,
            onScroll: { _ in }
        )
    }

    /// - Parameter height: what the rows and the limits have; the strip comes on top.
    private func place(
        _ list: HUDSessionListView, width: CGFloat = 400, height: CGFloat, style: WidgetStyle = .standard
    ) {
        let height = height + (list.strip == nil ? 0 : style.navigationHeight)
        let window = NSWindow(
            contentRect: NSRect(x: 0, y: 0, width: width, height: height),
            styleMask: [.borderless],
            backing: .buffered,
            defer: false
        )
        window.contentView = list
        window.setContentSize(NSSize(width: width, height: height))
        settle(list)
    }

    /// Two passes, because the counter's text is written during the first one: a label given
    /// a new string is only as wide as that string on the pass that follows. AppKit runs that
    /// second pass by itself before anything is drawn; a test has to ask for it.
    private func settle(_ list: HUDSessionListView) {
        list.layoutSubtreeIfNeeded()
        list.layoutSubtreeIfNeeded()
    }

    private func session(index: Int, title: String? = nil, phase: SessionPhase = .executing) -> SessionSnapshot {
        testSession(index: index, title: title ?? "Session \(index)", phase: phase, lastObservedAt: now)
    }
}

/// Counts how many times AppKit lays this view out.
@MainActor
private final class CountingListView: HUDSessionListView {
    var layoutPasses = 0

    override func layout() {
        layoutPasses += 1
        super.layout()
    }
}

extension HUDSessionListView {
    fileprivate var counterAbove: HUDOverflowBadge { strip!.above }
    fileprivate var counterBelow: HUDOverflowBadge { strip!.below }
}
