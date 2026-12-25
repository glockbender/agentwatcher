import AgentWatchCore
import AgentWatchCoreBridge
import AppKit

/// Not `final`, and the only class here that is not: `HUDOverflowTests` subclasses it to
/// count layout passes, which is the one way to see that a tick does not lay the list out.
@MainActor
class HUDSessionListView: NSView {
    /// Reduced by the row's own hover padding: the row carries that padding so the hover wash
    /// has room around its content, and the list gives back exactly as much. The text lands on
    /// `WidgetStyle.contentInset` either way, which is where the empty state puts its own.
    private var horizontalInset: CGFloat { style.contentInset - style.hoverPadding }

    /// What each row is currently showing, in the order the rows are in. Kept so the next
    /// report can be compared against it and only the rows that differ rebuilt.
    private var models: [HUDRowModel]
    private var usageLimits: [AgentUsageLimits]
    /// The moment the rows currently on screen were built against, which a row reads for the
    /// age it prints. Moved on by `apply`: a list outlives many events now, and a row rebuilt
    /// against the moment the list was created would state an age nobody asked about.
    private var now: Date
    private let availableWidth: CGFloat
    private let focus: (SessionSnapshot) -> Void
    private let remove: (SessionSnapshot) -> Void
    private let background: WidgetBackground
    private let lampScheme: LampScheme
    private let backgroundOpacity: CGFloat
    private let look = ThemeInUse.look
    private let timing = ThemeInUse.timing.widget
    private let material = ThemeInUse.look.widgetMaterial.drawn
    private let style: WidgetStyle
    private let restoredScrollOffset: NSPoint?
    private let onScroll: (NSPoint) -> Void
    private let onHoverChanged: (HUDSessionRowView, Bool) -> Void
    /// The sessions' memory and CPU now, in order, asked when rows are built and when a reading
    /// arrives.
    private let resourceFigures: ([SessionSnapshot]) -> [ResourceFigure?]
    /// The sessions that need a person, by identifier. Asked with the models: the counters of
    /// hidden rows are worked out at every layout and every step of a scroll.
    private var needingYou: Set<String>

    /// How many sessions the counters are currently reporting as out of sight, each way.
    private(set) var hiddenSessions: HiddenRows = .none
    /// Of those, the ones that need a person, which a counter also names.
    private(set) var hiddenNeedingYou: HiddenRows = .none

    private var scrollView: NSScrollView?
    /// The strip with Projects and Settings, which also carries the counters of hidden rows. A
    /// list built without it, as some drawings are, names none.
    private(set) var strip: HUDStrip?
    /// The lines of limits under the divider, one an account.
    private var limitLines: [NSTextField] = []
    /// The ones drawn in the short form, which depends on the moment: a window whose
    /// reset has passed reads `expired`.
    private var shortLimits: [(label: NSTextField, limits: AgentUsageLimits)] = []
    /// When one of those lines says something else by itself; `nil` when none ever will.
    private(set) var limitsChangeAt: Date?
    private var hasRestoredScrollOffset = false

    init(
        models: [HUDRowModel],
        usageLimits: [AgentUsageLimits],
        now: Date,
        availableWidth: CGFloat,
        focus: @escaping (SessionSnapshot) -> Void,
        remove: @escaping (SessionSnapshot) -> Void,
        background: WidgetBackground,
        lampScheme: LampScheme,
        backgroundOpacity: CGFloat,
        style: WidgetStyle = .standard,
        navigation: HUDNavigation? = nil,
        restoredScrollOffset: NSPoint?,
        onScroll: @escaping (NSPoint) -> Void,
        onHoverChanged: @escaping (HUDSessionRowView, Bool) -> Void = { _, _ in },
        resourceFigures: @escaping ([SessionSnapshot]) -> [ResourceFigure?] = { $0.map { _ in nil } }
    ) {
        self.resourceFigures = resourceFigures
        needingYou = Self.needingPerson(models)
        self.models = models
        self.usageLimits = usageLimits
        self.now = now
        self.availableWidth = availableWidth
        self.focus = focus
        self.remove = remove
        self.background = background
        self.lampScheme = lampScheme
        self.backgroundOpacity = backgroundOpacity
        self.style = style
        self.restoredScrollOffset = restoredScrollOffset
        self.onScroll = onScroll
        self.onHoverChanged = onHoverChanged
        super.init(frame: .zero)
        appearance = background.controlAppearance
        buildContent(navigation: navigation)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        nil
    }

    private func buildContent(navigation: HUDNavigation?) {
        let container = makeBackgroundView(for: background, opacity: backgroundOpacity)

        strip = navigation?.install(in: container, background: background, style: style)
        let bottom = strip?.topAnchor ?? container.bottomAnchor

        // Built whole, measured, then held to the width. Measuring happens here, while every row is
        // still detached: asking a view for its fitting size lays that view out, and a layout
        // pass started inside another one is what hung the widget once already. A row with no
        // superview and no window can only lay out itself, so this cannot reach the enclosing
        // pass whatever calls `init`.
        let rows = makeRows()
        let rowStack = FlippedStackView(views: rows)
        rowStack.orientation = .vertical
        rowStack.alignment = .leading
        rowStack.spacing = style.rowSpacing
        rowStack.translatesAutoresizingMaskIntoConstraints = false

        let scrollView = makeScrollView(documentView: rowStack)
        scrollView.setContentHuggingPriority(.defaultLow, for: .vertical)
        scrollView.setContentCompressionResistancePriority(.defaultLow, for: .vertical)
        self.scrollView = scrollView
        container.content.addSubview(scrollView)

        // The rows' own frame, watched for one thing only: the moment they have a height to
        // be scrolled within. `restoreScrollOffsetIfNeeded` says why that moment and not
        // `layout()`.
        rowStack.postsFrameChangedNotifications = true
        NotificationCenter.default.addObserver(
            self,
            selector: #selector(rowsResized),
            name: NSView.frameDidChangeNotification,
            object: rowStack
        )

        var constraints = [
            scrollView.leadingAnchor.constraint(equalTo: container.leadingAnchor, constant: horizontalInset),
            scrollView.trailingAnchor.constraint(equalTo: container.trailingAnchor, constant: -horizontalInset),
            scrollView.topAnchor.constraint(equalTo: container.topAnchor, constant: style.listVerticalPadding),
            // The row stack must be free to exceed the clip view, otherwise a row that
            // cannot shrink any further would be clipped instead of scrolled to.
            rowStack.widthAnchor.constraint(greaterThanOrEqualTo: scrollView.contentView.widthAnchor),
        ]

        // Each row fills the visible area except the scroller lane, so its trailing group — counters, context
        // size, the dismiss button — sits against the right edge and forms a column across
        // rows instead of ending wherever each name happens to end. A row whose contents
        // cannot fit keeps its own width, and scrolling reaches the rest of it.
        //
        // A constant, computed here, rather than a constraint against the clip view. Tying a
        // row to the clip view puts the row's width in the same equation as the widget's, and
        // measured on a 190 pt widget it resolved the wrong way round: the widget grew to
        // 235 pt to satisfy a row. The list is rebuilt whenever the width changes — it is an
        // input to `init` — so a constant cannot go stale.
        //
        // Also measured, for the record: with no per-row width at all every row took the
        // document's width, 207 pt, set by the one row that could not fit, and the dismiss
        // button of the rows that did fit landed at 180…204, just past the visible 178. The
        // row's own intrinsic width is no defence there — the flexible gap inside it barely
        // resists growing, which is exactly what makes the right edge work.
        //
        // A row built later — by the diff, for a session that has just arrived — is given the
        // same width the same way, in `widthConstraint(for:)`.
        constraints += rows.map(widthConstraint(for:))

        let usageStack = makeUsageStack()
        if let usageStack {
            let divider = NSBox()
            divider.boxType = .separator
            divider.translatesAutoresizingMaskIntoConstraints = false
            container.content.addSubview(divider)
            container.content.addSubview(usageStack)
            constraints += [
                divider.leadingAnchor.constraint(equalTo: container.leadingAnchor, constant: horizontalInset),
                divider.trailingAnchor.constraint(equalTo: container.trailingAnchor, constant: -horizontalInset),
                divider.topAnchor.constraint(equalTo: scrollView.bottomAnchor, constant: style.usageDividerGap),
                usageStack.leadingAnchor.constraint(equalTo: container.leadingAnchor, constant: horizontalInset),
                usageStack.trailingAnchor.constraint(
                    lessThanOrEqualTo: container.trailingAnchor,
                    constant: -horizontalInset
                ),
                usageStack.topAnchor.constraint(equalTo: divider.bottomAnchor, constant: style.usageDividerGap),
                usageStack.bottomAnchor.constraint(
                    equalTo: bottom, constant: -style.listVerticalPadding),
            ]
        } else {
            constraints += [
                // Must be an equality: the scroll view has no intrinsic height, so with only
                // its top pinned and a `lessThanOrEqualTo` at the bottom nothing would stretch
                // it and the list would collapse.
                scrollView.bottomAnchor.constraint(
                    equalTo: bottom, constant: -style.listVerticalPadding)
            ]
        }

        addSubview(container)
        container.pinToEdges(of: self)
        NSLayoutConstraint.activate(constraints)
    }

    /// Whether this list can go on being used, or has to give way to one built afresh.
    ///
    /// What it cannot change once built: the width every row was measured against, which accounts
    /// have a line of limits under the divider, and the look — a lamp reads its
    /// colours once when it is built, so a recoloured phase reaches the screen only through a
    /// row built again. That last one is not reasoning but a measurement: `LampSchemeReachesTheWidgetTests`
    /// caught the diff leaving a repainted lamp on screen in its old colour.
    func canShow(
        usageLimits: [AgentUsageLimits],
        atWidth width: CGFloat,
        background: WidgetBackground,
        lampScheme: LampScheme,
        backgroundOpacity: CGFloat,
        style: WidgetStyle
    ) -> Bool {
        abs(width - availableWidth) < 0.5
            && usageLimits.map(\.source) == self.usageLimits.map(\.source)
            && background == self.background
            && lampScheme == self.lampScheme
            && backgroundOpacity == self.backgroundOpacity
            && look == ThemeInUse.look
            && timing == ThemeInUse.timing.widget
            && material == ThemeInUse.look.widgetMaterial.drawn
            && style.scale == self.style.scale
    }

    /// Shows a new set of models, rebuilding only the rows that differ.
    ///
    /// Answers whether anything changed. The widget lays out either way; the tests read it.
    ///
    /// The rows that stay are the same objects they were, which is the point: the pointer
    /// keeps the row it was resting on, the hover card that was counting down survives, and the
    /// scroll position is never touched because the scroll view itself is never replaced.
    @discardableResult
    func apply(models newModels: [HUDRowModel], usageLimits: [AgentUsageLimits]? = nil, now: Date) -> Bool {
        guard let rowStack = scrollView?.documentView as? NSStackView else {
            return false
        }
        let update = rowListUpdate(from: models, to: newModels)
        // Before anything else, and whether or not the diff finds a change: a row that stays
        // reads its age from this moment, and the tick that would keep it current stops as
        // soon as no session claims work. Every event used to rebuild every row with a fresh
        // clock; a kept row is told the time instead. The same `now` is what a rebuilt row is
        // born with.
        self.now = now
        refreshTimers(now: now)
        if let usageLimits, usageLimits != self.usageLimits {
            self.usageLimits = usageLimits
            writeLimits()
        }
        refreshShortLimits(now: now)
        strip?.refreshColors()
        guard !update.changesNothing else {
            return false
        }

        let rebuilt = Set(update.rebuilt)
        var rowsByID = Dictionary(
            rowStack.arrangedSubviews.compactMap { $0 as? HUDSessionRowView }.map { ($0.snapshot.id, $0) },
            uniquingKeysWith: { first, _ in first }
        )
        for id in update.removed + update.rebuilt {
            guard let row = rowsByID.removeValue(forKey: id) else {
                continue
            }
            rowStack.removeArrangedSubview(row)
            row.removeFromSuperview()
        }

        var built: [HUDSessionRowView] = []
        let toBuild = newModels.filter { rebuilt.contains($0.id) || rowsByID[$0.id] == nil }
        let elapsed = timers(of: toBuild)
        let figures = figures(of: toBuild)
        let rows = newModels.map { model -> HUDSessionRowView in
            if !rebuilt.contains(model.id), let existing = rowsByID[model.id] {
                return existing
            }
            let row = makeRow(for: model, elapsed: elapsed[model.id], figure: figures[model.id] ?? nil)
            built.append(row)
            return row
        }
        HUDSessionRowView.fit(built, toWidth: contentWidth, style: style)
        NSLayoutConstraint.activate(built.map(widthConstraint(for:)))

        // Placed one by one rather than emptied and refilled: `insertArrangedSubview` moves a
        // view that is already arranged, and a row that keeps its place is never touched at
        // all. Emptying the stack first would take every surviving row out of the window and
        // put it back, which is exactly the disturbance this method exists to avoid.
        for (index, row) in rows.enumerated()
        where rowStack.arrangedSubviews.indices.contains(index)
            ? rowStack.arrangedSubviews[index] !== row : true
        {
            rowStack.insertArrangedSubview(row, at: index)
        }

        models = newModels
        needingYou = Self.needingPerson(newModels)
        return true
    }

    /// Leave a fixed lane for the overlay scroller, including while it is hidden.
    /// This keeps buttons out of its hit area without moving rows when it appears.
    /// See the note in `buildContent` for what a
    /// constraint against the clip view did instead.
    private func widthConstraint(for row: HUDSessionRowView) -> NSLayoutConstraint {
        row.widthAnchor.constraint(
            equalToConstant: max(contentWidth, row.fittingSize.width))
    }

    /// Every row on screen, in the order they are shown.
    var rows: [HUDSessionRowView] {
        guard let rowStack = scrollView?.documentView as? NSStackView else {
            return []
        }
        return rowStack.arrangedSubviews.compactMap { $0 as? HUDSessionRowView }
    }

    /// The row currently showing this session, if it is on screen at all.
    func row(for sessionID: String) -> HUDSessionRowView? {
        guard let rowStack = scrollView?.documentView as? NSStackView else {
            return nil
        }
        return rowStack.arrangedSubviews
            .compactMap { $0 as? HUDSessionRowView }
            .first { $0.snapshot.id == sessionID }
    }

    /// Advances the elapsed time without rebuilding anything, and answers how many rows
    /// actually read differently.
    ///
    /// The list used to be rebuilt from scratch twice a second, which destroyed whatever the
    /// pointer was resting on and cancelled the hover card that was about to open. Only the
    /// timer changes between events, and a row can restate its own.
    ///
    /// The count is what makes the guard inside `HUDSessionRowView.refreshTimer` observable:
    /// a tick that changes nothing returns zero and draws nothing.
    @discardableResult
    func refreshTimers(now: Date) -> Int {
        guard let rowStack = scrollView?.documentView as? NSStackView else {
            return 0
        }
        let rows = rowStack.arrangedSubviews.compactMap { $0 as? HUDSessionRowView }
        // One question to the core for every timer of the tick, not one a row.
        let elapsed = RowCore.elapsed(rows.map { $0.secondsSilent(at: now) })
        return zip(rows.indices, rows).reduce(into: 0) { total, entry in
            let (index, row) = entry
            let text = elapsed.flatMap { $0.count == rows.count ? $0[index] : nil }
            total += row.refreshTimer(now: now, elapsed: text) ? 1 : 0
        }
    }

    /// Restates the limits drawn in the short form once their moment has come: the full form
    /// writes its times out and stays true by itself. The widget's own tick stops when no session
    /// is at work, so the controller wakes for `limitsChangeAt`.
    private func refreshShortLimits(now: Date) {
        guard let limitsChangeAt, now >= limitsChangeAt else {
            return
        }
        self.limitsChangeAt = CardCore.shortUsageChange(shortLimits.map(\.limits), after: now)
        for (line, text) in zip(shortLimits, widgetUsageTexts(for: shortLimits.map(\.limits), compactAt: now))
        where line.label.stringValue != text {
            line.label.stringValue = text
        }
    }

    /// Restates every row's memory and CPU from the latest reading, rebuilding nothing, and
    /// answers how many rows read differently.
    @discardableResult
    func refreshResources() -> Int {
        // One question to the core for every row of a style, not one a row.
        let drawing = rows.filter { $0.resourceStyle != nil }
        var total = 0
        for style in Set(drawing.compactMap(\.resourceStyle)) {
            let rows = drawing.filter { $0.resourceStyle == style }
            let figures = resourceFigures(rows.map(\.snapshot))
            let texts = RowDecisions.resourceTexts(style, figures: figures)
            for (index, row) in rows.enumerated() {
                total += row.refreshResources(figures[index], texts: texts[index]) ? 1 : 0
            }
        }
        return total
    }

    @objc private func rowsResized() {
        restoreScrollOffsetIfNeeded()
    }

    override func layout() {
        super.layout()
        // A fallback, not the way it happens: the rows' frame change is what restores the
        // place, and measured it always arrives first. Kept because it costs nothing — the
        // height guard turns this into a return until there are rows — and because the order
        // AppKit sizes a stack view in is not ours to promise.
        restoreScrollOffsetIfNeeded()
        updateOverflowIndicator()
    }

    /// The count is taken once the rows have their final frames, which is after the subtree
    /// has been laid out — a count taken in `layout()` reads the previous size, because a
    /// parent lays out before its children do.
    ///
    /// Nothing here starts a layout pass of its own any more, and nothing here touches a
    /// constraint: the strip that holds the counters is placed by frames.
    override func layoutSubtreeIfNeeded() {
        super.layoutSubtreeIfNeeded()
        updateOverflowIndicator()
    }

    /// Puts a rebuilt list back where the one before it was left, once there are rows to be
    /// scrolled within.
    ///
    /// Driven by the rows' frame rather than by `layout()`, and that is the fix: a parent
    /// lays out before its children, so at `layout()` time the rows are still zero-high and
    /// the clip view clamps the offset away to nothing. Measured on macOS 15.3.1 — asked for
    /// 46 points, the clip view took it while the document stood at 0, and the pass that
    /// followed sized the rows to 180 and put the offset back to zero, by which time the one
    /// shot was spent. So every rebuild of the list — a width drag, a new size, a change of theme,
    /// the usage block arriving — dropped a scrolled list to the top. The rows' frame change is
    /// the moment they get their height, and it arrives inside that same pass, so nothing is
    /// drawn at the top first.
    ///
    /// Still one shot, and it is spent on a restore that could happen: a list with no rows
    /// yet has nothing to scroll and nothing to report, and waits.
    ///
    /// The offset is held to what the rows can reach, by the clip view's own
    /// `constrainBoundsRect`. Measured on macOS 15.3.1, because the obvious assumption is wrong:
    /// `NSClipView.scroll(to:)` does not clamp. Asked for 4000 points of a list 65 points
    /// long it went to 4000, leaving the widget showing nothing at all. A list that has grown
    /// shorter since it was left — the sessions that made it that long have ended — lands as
    /// far down as it now goes, rather than refusing and staying at the top.
    ///
    /// The observer that reports scrolling back is attached only afterwards, and for the same
    /// reason: attached first, the restore's own bounds change would be reported as a scroll
    /// by the person and would overwrite the very offset being restored.
    private func restoreScrollOffsetIfNeeded() {
        guard
            !hasRestoredScrollOffset,
            let scrollView,
            let rows = scrollView.documentView,
            rows.frame.height > 0
        else {
            return
        }
        hasRestoredScrollOffset = true
        NotificationCenter.default.removeObserver(
            self,
            name: NSView.frameDidChangeNotification,
            object: rows
        )

        if let restoredScrollOffset {
            let clip = scrollView.contentView
            let wanted = NSRect(origin: restoredScrollOffset, size: clip.bounds.size)
            clip.scroll(to: clip.constrainBoundsRect(wanted).origin)
            scrollView.reflectScrolledClipView(clip)
        }
        NotificationCenter.default.addObserver(
            self,
            selector: #selector(scrollOffsetChanged(_:)),
            name: NSView.boundsDidChangeNotification,
            object: scrollView.contentView
        )
    }

    private func makeRows() -> [HUDSessionRowView] {
        let elapsed = timers(of: models)
        let figures = figures(of: models)
        let rows = models.map { makeRow(for: $0, elapsed: elapsed[$0.id], figure: figures[$0.id] ?? nil) }
        HUDSessionRowView.fit(rows, toWidth: contentWidth, style: style)
        return rows
    }

    /// What the timer of each of these rows reads now, in one question to the core: built rows
    /// are born with it rather than asking one by one. Empty when the core does not answer.
    private func timers(of models: [HUDRowModel]) -> [String: String] {
        guard let texts = RowCore.elapsed(models.map { now.timeIntervalSince($0.snapshot.lastObservedAt) }),
            texts.count == models.count
        else {
            return [:]
        }
        return Dictionary(zip(models.map(\.id), texts), uniquingKeysWith: { first, _ in first })
    }

    /// The memory and CPU of each of these rows that draws them, in one question like the timers.
    private func figures(of models: [HUDRowModel]) -> [String: ResourceFigure?] {
        let drawing = models.filter(\.showsResources)
        return Dictionary(
            zip(drawing.map(\.id), resourceFigures(drawing.map(\.snapshot))), uniquingKeysWith: { first, _ in first })
    }

    private static func needingPerson(_ models: [HUDRowModel]) -> Set<String> {
        Set(zip(models, models.map(\.snapshot).facts).filter { $1.attention == .needsPerson }.map(\.0.id))
    }

    /// One row, built to show exactly what its model says.
    ///
    /// Every question the row used to answer from the clock — whether it offers a `×`, what
    /// name it carries — is already settled in the model, so two rows built from models with
    /// the same fingerprint are the same row and the diff is allowed to keep the one already on
    /// screen.
    private func makeRow(for model: HUDRowModel, elapsed: String?, figure: ResourceFigure?) -> HUDSessionRowView {
        let snapshot = model.snapshot
        return HUDSessionRowView(
            snapshot: snapshot,
            now: now,
            background: background,
            lampScheme: lampScheme,
            layout: model.layout,
            style: style,
            showsResources: model.showsResources,
            resourceFigure: figure,
            onFocus: { [focus] in focus(snapshot) },
            dismissal: model.dismissal,
            onRemove: { [remove] in remove(snapshot) },
            onHoverChanged: onHoverChanged,
            texts: model.texts,
            elapsed: elapsed
        )
    }

    /// What a row has between the list's margins, the scroller's lane taken off.
    private var contentWidth: CGFloat {
        availableWidth - 2 * horizontalInset - WidgetScroller.rowClearance
    }

    private func makeScrollView(documentView: NSView) -> NSScrollView {
        let scrollView = WidgetScrollView()
        scrollView.documentView = documentView
        scrollView.verticalScroller = WidgetScroller(frame: NSRect(x: 0, y: 0, width: 6, height: 100))
        scrollView.hasVerticalScroller = true
        scrollView.hasHorizontalScroller = true
        scrollView.autohidesScrollers = true
        // A six-point overlay, with a separate eight-point lane in the row budget.
        // Overlay even when the system is set to show scroll bars always. Measured: a legacy
        // scroller takes 15 points out of a 300-point widget and gives them to a bar, and the
        // width budget for the session name is computed against the full width — names would
        // be sized for room they do not have. The accessibility reason for that setting is
        // "make it visible that there is more", and this widget answers it better than a bar
        // does: a counter in the strip below says how many sessions lie each way.
        scrollView.scrollerStyle = .overlay
        scrollView.drawsBackground = false
        scrollView.borderType = .noBorder
        // A scroll view in a window with a title bar inserts a top content inset of its own
        // so content does not slide under the bar. This widget hides that bar and draws
        // through it, so the inset is pure empty space — measured at 22 points, which was
        // more padding than the whole design allows for.
        scrollView.automaticallyAdjustsContentInsets = false
        scrollView.contentInsets = NSEdgeInsets()
        scrollView.translatesAutoresizingMaskIntoConstraints = false
        scrollView.contentView.postsBoundsChangedNotifications = true
        return scrollView
    }

    @objc private func scrollOffsetChanged(_ notification: Notification) {
        guard let clipView = notification.object as? NSClipView else {
            return
        }
        onScroll(clipView.bounds.origin)
        updateOverflowIndicator()
    }

    /// Auto-hiding scrollers vanish when the pointer is elsewhere, which is exactly when
    /// a hidden session most needs announcing. This says how many are out of sight each way.
    ///
    /// Counted from the rows' real frames rather than an assumed row height: an estimate
    /// that runs high would report nothing hidden while sessions were in fact cut off,
    /// which is the one failure this indicator exists to prevent.
    private func updateOverflowIndicator() {
        guard
            let scrollView,
            let rowStack = scrollView.documentView as? NSStackView
        else {
            return
        }

        let visible = scrollView.documentVisibleRect
        let rows = rowStack.arrangedSubviews
        let hidden = hiddenRows(rowFrames: rows.map(\.frame), visibleRect: visible)
        let urgent = hiddenRows(
            rowFrames: rows.filter {
                ($0 as? HUDSessionRowView).map { needingYou.contains($0.snapshot.id) } ?? false
            }.map(\.frame),
            visibleRect: visible
        )
        // Nothing is touched when nothing changed, and the widget lays out on every event.
        guard hidden != hiddenSessions || urgent != hiddenNeedingYou else {
            return
        }
        strip?.show(hidden, needingYou: urgent)
        hiddenSessions = hidden
        hiddenNeedingYou = urgent
    }

    private func makeUsageStack() -> NSStackView? {
        guard let (stack, lines) = Self.makeUsageStack(for: usageLimits, background: background, style: style) else {
            return nil
        }
        limitLines = lines
        writeLimits()
        return stack
    }

    /// Each account's limits in full, or in the menu's short form where that is wider than the
    /// widget.
    private func writeLimits() {
        let shown = Self.shownLimits(of: usageLimits)
        let room = availableWidth - 2 * horizontalInset
        var long: [(label: NSTextField, limits: AgentUsageLimits)] = []
        for (label, (limits, text)) in zip(limitLines, zip(shown, widgetUsageTexts(for: shown))) {
            // What is heard is not measured in points. Said to the cell: that is the element
            // assistive technology is handed, and it does not ask the label.
            label.cell?.setAccessibilityValue(text)
            if labelWidth(of: text, font: style.usageFont) > room {
                long.append((label, limits))
            } else if label.stringValue != text {
                label.stringValue = text
            }
        }
        for (line, text) in zip(long, widgetUsageTexts(for: long.map(\.limits), compactAt: now))
        where line.label.stringValue != text {
            line.label.stringValue = text
        }
        shortLimits = long
        limitsChangeAt = CardCore.shortUsageChange(long.map(\.limits), after: now)
    }

    /// The accounts that have a line, in the order of the lines. Without an answer every one has.
    private static func shownLimits(of usageLimits: [AgentUsageLimits]) -> [AgentUsageLimits] {
        CardCore.widgetUsage(of: usageLimits.map(\.source))?.filter(usageLimits.indices.contains)
            .map { usageLimits[$0] } ?? usageLimits
    }

    /// How tall the widget should be for this many sessions.
    ///
    /// Lives here, beside the layout it measures. The controller used to re-derive it from
    /// three of this view's constants, which meant the window height and the content it
    /// framed could drift apart whenever either was touched.
    static func selfSizedHeight(
        sessionCount: Int,
        usageLimits: [AgentUsageLimits],
        background: WidgetBackground,
        style: WidgetStyle = .standard,
        navigation: Bool = false
    ) -> CGFloat {
        guard sessionCount > 0 else {
            return 0
        }
        // The Projects and Settings strip sits under the list, inside the same view.
        let strip = navigation ? style.navigationHeight : 0
        // No trailing gap after the last row: the stack puts spacing between rows, not after
        // the final one, so counting a full row height per row would leave a blank strip.
        let rows =
            CGFloat(sessionCount) * (style.rowHeight + style.rowSpacing) - style.rowSpacing
        return 2 * style.listVerticalPadding + rows
            + usageHeight(for: usageLimits, background: background, style: style) + strip
    }

    /// How much height the usage block needs, including the divider and the gaps around it.
    ///
    /// Built and measured rather than added up. The font and the spacing are
    /// all decided in `makeUsageStack`, and a second copy of those numbers in the sizing
    /// code went stale the moment any of them changed.
    static func usageHeight(
        for usageLimits: [AgentUsageLimits],
        background: WidgetBackground,
        style: WidgetStyle = .standard
    ) -> CGFloat {
        guard let (stack, _) = makeUsageStack(for: usageLimits, background: background, style: style) else {
            return 0
        }
        stack.layoutSubtreeIfNeeded()
        return stack.fittingSize.height + style.usageDividerHeight
    }

    private static func makeUsageStack(
        for usageLimits: [AgentUsageLimits],
        background: WidgetBackground,
        style: WidgetStyle
    ) -> (stack: NSStackView, lines: [NSTextField])? {
        let usageRows =
            widgetUsageTexts(for: shownLimits(of: usageLimits))
            .map { text -> NSTextField in
                let label = NSTextField(labelWithString: text)
                label.font = style.usageFont
                label.textColor = background.secondaryForegroundColor
                label.lineBreakMode = .byTruncatingTail
                return label
            }
        guard !usageRows.isEmpty else {
            return nil
        }

        let usageStack = NSStackView(views: usageRows)
        usageStack.orientation = .vertical
        usageStack.alignment = .leading
        usageStack.spacing = style.points(2)
        usageStack.translatesAutoresizingMaskIntoConstraints = false
        return (usageStack, usageRows)
    }
}

/// The order rows appear in when nobody has chosen another: the order sessions arrived in,
/// closed ones last.
///
/// Live sessions keep the order they arrived in and never move. Sorting by the most recent
/// event instead kept lifting whichever session spoke last to the top, so a row moved out
/// from under the pointer every few seconds — that is `SessionOrder.recentActivity` now, for a
/// person who asks for it. Only a closed session changes place, sinking below the live ones:
/// it is finished, and retention is about to remove it anyway.
///
/// A disconnected session deliberately stays put. `no signal` is reversible — one event
/// brings it back — and sinking it would make it jump twice for nothing.
func orderedForDisplay(_ sessions: [SessionSnapshot]) -> [SessionSnapshot] {
    var arrival = SessionOrdering()
    return arrival.order(sessions, mode: .arrival, blocks: SessionBlock.defaultOrder, now: .distantPast)
}

/// A stack whose first row sits at the top.
///
/// An `NSView` is not flipped by default, so a document view shorter than its scroll view
/// sinks to the bottom and leaves the slack above it. For a widget sized to its content
/// that read as a large and growing gap over the first session.
@MainActor
final class FlippedStackView: NSStackView {
    override var isFlipped: Bool { true }
}

/// Two numbers rather than one, because each of the two counters promises something
/// different: what scrolling on will reach, and what scrolling back will. One number counting
/// both ways stood at the bottom of a long list announcing five sessions that had already
/// been read, under an arrow pointing at nothing — so the counts were split rather than the
/// rows above simply dropped, and each counter now reports only what lies its way.
struct HiddenRows: Equatable {
    var above: Int
    var below: Int

    static let none = HiddenRows(above: 0, below: 0)
}

/// How many rows are out of sight each way, counted vertically by the core
/// (`WindowCore.hiddenRows`); none when it does not answer.
///
/// A row counts as hidden once three tenths of it lie past an edge. Any overhang at all used to
/// be enough, and that read as a false alarm: a last row clipped by a point or two is a row you
/// can still read, while the counter over it said there was something further down — which there
/// was not. Nearly a third of a line gone is the point where a row stops being a row you have
/// read and starts being one you have to scroll to. The fraction also covers the half-point a
/// frame can land off by, which a separate tolerance used to guard.
///
/// Measured against each edge on its own, so a row hanging off the bottom is counted below
/// and nowhere else. A row cut at both ends at once therefore counts as neither — that needs
/// a clip view shorter than a single row, and at that size the widget has nothing to report
/// about anyway.
///
/// Only the vertical axis matters. A row wider than the clip view is reached by scrolling
/// sideways, not hidden — counting it made the indicator claim sessions were missing while
/// every one of them was on screen, and made widening the widget change a number that is
/// about vertical space.
///
/// Counted from the rows' real frames rather than an assumed row height: an estimate that
/// ran high would report nothing hidden while sessions were in fact cut off, which is the
/// one failure this count exists to prevent.
func hiddenRows(rowFrames: [NSRect], visibleRect: NSRect) -> HiddenRows {
    guard let hidden = WindowCore.hiddenRows(rowFrames: rowFrames, visible: visibleRect) else {
        return .none
    }
    return HiddenRows(above: hidden.above, below: hidden.below)
}
