import AgentWatchCore
import AgentWatchCoreBridge
import AppKit

/// One session, laid out from a `RowLayout`: which parts, in what order, and which one of
/// them gives way when the widget is too narrow. `[timer] [lamp] [icon] [name] [counts]` is
/// what a template nobody has changed says, and what this row was before it took one.
///
/// The row is itself the way back to the session: a click anywhere on it brings the session
/// forward. It used to carry a `↗` button for that at its start, and the button was the one
/// thing on the row a person had to aim at; the row is the larger target and was already the
/// thing being read. The dismiss button stays at the far end as a button: it exists only for
/// a session that has stopped, and a click that both removes a row and brings its session
/// forward would be two actions on one press.
///
/// The timer holds a fixed width wherever it is put, so the parts beside it line up into
/// columns down the list.
///
/// One part is cut, and every other is drawn whole or not at all, so a narrow widget never
/// turns a count or a timer into something ambiguous. ADR-0011 says why only one part
/// is cut, and ADR-0065 in what order the others go when that is not enough.
///
/// Nothing in the row carries a tooltip of its own. The hover card explains the whole row in
/// words — every counter, the fault marker, how far a click will reach — which is one place to
/// look instead of a dozen small targets to find, and the one thing that names a shortened
/// name in full.
@MainActor
final class HUDSessionRowView: NSStackView {
    /// How far a press may travel and still be a click. Beyond it the press is a drag of the
    /// widget and is handed back to the window. Four points is about what a hand does on its
    /// own between pressing and releasing.
    ///
    /// The one measurement here that the widget's scale leaves alone: it is about the hand,
    /// not about the drawing, and a hand does not become steadier because the row got bigger.
    static let dragThreshold: CGFloat = 4

    /// Every size this row is drawn at. The rest of what used to be listed here — the row's
    /// height, its spacing, the width it reserves for the timer — moved onto it when those
    /// numbers stopped being constants; `WidgetStyle` says why they could not stay `static`.
    let style: WidgetStyle

    /// Kept so the row can refresh its own timer without being rebuilt. Rebuilding the list
    /// on every tick destroyed the view under the pointer twice a second, and the hover card
    /// needs half a second of hovering over a view that is still there to appear at all.
    let snapshot: SessionSnapshot
    /// Which background this row was drawn against. A row is given its colours once, at
    /// construction, so anything showing a row has to rebuild it when the background changes —
    /// and this is how a caller can tell whether it did.
    let background: WidgetBackground
    /// Kept because the timer's colour follows it, not only the lamp's — see `timerColor`.
    private let lampScheme: LampScheme
    private let timerLabel: NSTextField
    /// The memory and CPU numbers, when the row draws its resources part. Kept so a reading every
    /// five seconds restates them without a rebuild, the way the timer restates its age.
    private var memoryLabel: NSTextField?
    private var processorLabel: NSTextField?
    /// What the timer currently reads, so a tick that changes nothing writes nothing.
    private var shownElapsed: String
    private var shownColor: NSColor?
    /// When the timer changes tone, as the core answered with the row's words; `nil` leaves the
    /// tone to the Swift rule.
    private let timerMoments: RowCore.TimerMoments?

    private let onFocus: () -> Void
    /// What assistive technology hears the row called: the session's name, whatever length the
    /// row itself could show of it.
    private var accessibleName: String?
    /// Where the press landed, in the row's coordinates, while it is still a click in the
    /// making. Cleared by the release and by a drag; a release the row never saw pressed is
    /// not a click.
    private var pressStart: NSPoint?
    /// Hands a press that travelled to the window as a drag, and says whether the window took
    /// it. It does not when the widget's position is locked, or when there is no window — and
    /// then the press is still a click: the lock exists to stop a stray drag, not the click.
    /// A closure so a test can state the answer without a window to drag.
    var beginWindowDrag: (NSEvent) -> Bool = { _ in false }

    private let onHoverChanged: (HUDSessionRowView, Bool) -> Void
    private var hoverTracking: NSTrackingArea?
    /// What holds the row's slack. `RowPart.gap` says why a row needs exactly one.
    private let spacer = HUDSessionRowView.makeSpacer()
    /// The parts this row put on screen, in order. Not the same list as `layout.parts`: a part the
    /// session cannot fill draws nothing, and a narrow row leaves some out.
    var drawnParts: [RowPart] {
        pieces.map(\.part).reduce(into: []) { parts, part in
            if parts.last != part { parts.append(part) }
        }
    }
    /// Whether the core's answer decided which parts this row drew: they came from it, and each
    /// one with something to say became a view.
    private(set) var partsDecidedByCore = false
    /// What the row draws between its margins, in order, the `×` apart.
    private var pieces: [Piece] = []
    /// What stands where the `×` goes.
    private(set) var dismissColumn: RowCore.DismissColumn = .none
    /// The part the template lets be cut.
    private let givesWay: RowPart?

    /// One thing the row draws. A counter is one of its own, because a narrow row gives them up
    /// one by one.
    private struct Piece {
        let part: RowPart
        let view: NSView
        /// What a counter counts.
        var counts: ActivityKind?
        /// A counter's number, which a narrow row leaves out before the counter itself.
        var number: NSTextField?
    }

    init(
        snapshot: SessionSnapshot,
        now: Date,
        background: WidgetBackground,
        lampScheme: LampScheme,
        /// No default: this is the person's template, and a caller that forgot it would draw
        /// a row from the app's own — the one mistake nothing downstream could notice, since
        /// the app's own is what most rows look like anyway.
        layout: RowLayout,
        style: WidgetStyle = .standard,
        /// Whether the template's resources part is drawn — `HUDRowModel.showsResources`.
        showsResources: Bool = false,
        /// The figures it starts with; a reading later restates them in place.
        resourceFigure: ResourceFigure? = nil,
        onFocus: @escaping () -> Void,
        dismissal: RowDismissal,
        onRemove: @escaping () -> Void,
        onHoverChanged: @escaping (HUDSessionRowView, Bool) -> Void = { _, _ in },
        /// What the row says in words — `HUDRowModel.texts`, asked of the core for a whole
        /// list at once. Without it the row asks for its own: a preview or a test has one row.
        texts: RowCore.Row? = nil,
        /// What its timer reads at `now`, asked for every row being built at once. Without it
        /// the row asks for its own.
        elapsed: String? = nil
    ) {
        let lamp = SessionLamp.appearance(for: snapshot, scheme: lampScheme)
        let texts = texts ?? layout.rows(of: [snapshot], now: now, watchesResources: false)[0]
        self.snapshot = snapshot
        self.background = background
        self.lampScheme = lampScheme
        self.style = style
        self.onFocus = onFocus
        self.onHoverChanged = onHoverChanged
        givesWay = layout.flexible
        timerMoments = texts.timer
        timerLabel = Self.makeTimer(
            for: snapshot, now: now, elapsed: elapsed, moments: texts.timer, background: background,
            lampScheme: lampScheme, style: style)
        shownElapsed = timerLabel.stringValue
        shownColor = timerLabel.textColor
        // The session's own name, whatever the template does with it and whatever the width
        // leaves room for. It used to be taken from the part that gives way, which is the
        // same string until somebody moves that job elsewhere — and then the row announced
        // itself as `feature/probe` with the name drawn right beside it.
        accessibleName = RowDecisions.accessibleName(texts)
        super.init(frame: .zero)

        // A part the session has nothing to put in draws nothing rather than an empty box.
        // Most rows have no fault to show, and a reserved gap for one would spend width on the
        // absence of news. Which parts those are is the core's answer (`RowDecisions`).
        let toDraw = RowDecisions.drawnParts(
            texts, snapshot: snapshot, layout: layout, showsResources: showsResources)
        partsDecidedByCore = toDraw.fromCore
        for part in toDraw.parts {
            let made = makePieces(
                part,
                snapshot: snapshot,
                texts: texts,
                lamp: lamp,
                layout: layout,
                background: background,
                style: style,
                showsResources: showsResources,
                resourceFigure: resourceFigure
            )
            // The part that gives way is listed whatever it holds; any other is listed because it
            // has something to draw.
            if made.isEmpty, part != layout.flexible {
                assert(!toDraw.fromCore, "the core listed \(part), which the row cannot draw")
                partsDecidedByCore = false
            }
            pieces += made
        }
        var views = pieces.map(\.view)

        // A row that has stopped keeps its button whether or not it works yet, greyed until
        // it does. Taking the button away instead answered "is there a button?" when the
        // question a person asks is "why can I not close this?" — and the hover card is
        // where that one is answered, in words, with the moment it starts working.
        dismissColumn = RowDecisions.dismissColumn(texts, dismissal: dismissal, layout: layout)
        switch dismissColumn {
        case .none:
            break
        case .heldOpen:
            // Nothing to dismiss: the session is at work, or waiting for a person. The
            // column can still be held open, so that what a row ends with — a counter, a
            // percentage — stands in the same place whether or not the session has stopped.
            // Empty rather than a disabled button: there is no action here to explain, and a
            // button nobody can ever press is a question the hover card would have to answer.
            let heldOpen = NSView()
            heldOpen.translatesAutoresizingMaskIntoConstraints = false
            heldOpen.pinSize(to: style.buttonSize)
            views.append(heldOpen)
        case .button(let enabled):
            let removeButton = RowDismissButton(
                font: style.buttonFont,
                controlSize: style.buttonControlSize,
                hasBezel: style.buttonHasBezel,
                color: background.secondaryForegroundColor,
                perform: onRemove
            )
            removeButton.isEnabled = enabled
            removeButton.pinSize(to: style.buttonSize)
            views.append(removeButton)
        }

        for view in views {
            addArrangedSubview(view)
        }
        orientation = .horizontal
        alignment = .centerY
        spacing = style.elementSpacing
        heightAnchor.constraint(equalToConstant: style.rowHeight).isActive = true
        // Room for the hover wash to sit around the content rather than against it. The
        // list's own inset is reduced by as much, so nothing moves.
        edgeInsets = NSEdgeInsets(
            top: style.rowVerticalInset,
            left: style.hoverPadding,
            bottom: style.rowVerticalInset,
            right: style.hoverPadding
        )
        beginWindowDrag = { [weak self] event in
            guard let window = self?.window, window.isMovableByWindowBackground else {
                return false
            }
            window.performDrag(with: event)
            return true
        }
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        nil
    }

    /// The views of one part: none when the session has nothing to put in it, and one for each
    /// kind of work in the counters, which are chosen and moved together but given up one by one.
    private func makePieces(
        _ part: RowPart,
        snapshot: SessionSnapshot,
        texts: RowCore.Row,
        lamp: SessionLampAppearance,
        layout: RowLayout,
        background: WidgetBackground,
        style: WidgetStyle,
        showsResources: Bool,
        resourceFigure: ResourceFigure?
    ) -> [Piece] {
        let view: NSView?
        switch part {
        case .timer:
            view = timerLabel
        case .lamp:
            view = Self.makeLamp(lamp, style: style)
        case .agent:
            view = Self.makeSourceIcon(for: snapshot, style: style)
        case .fault:
            view = Self.makeFaultMarker(for: snapshot, background: background, style: style)
        case .gap:
            view = spacer
        case .name, .project, .branch, .model, .host, .thread:
            view = texts.parts[part.rawValue]?.nonEmpty
                .map { Self.makeWord($0, part: part, background: background, style: style) }
        case .counters:
            // The core has already kept only the kinds the template counts.
            return texts.counters.compactMap { counter in
                ActivityKind(rawValue: counter.kind).map { kind in
                    let made = Self.makeCounter(
                        image: ActivityIcon.image(for: kind), text: counter.text, background: background, style: style)
                    return Piece(part: part, view: made.view, counts: kind, number: made.number)
                }
            }
        case .context:
            view = texts.context.map {
                Self.makeCounter(image: Self.contextImage, text: $0, background: background, style: style).view
            }
        case .resources:
            view =
                showsResources
                ? makeResources(layout.resourceStyle, figure: resourceFigure, background: background, style: style)
                : nil
        }
        return view.map { [Piece(part: part, view: $0)] } ?? []
    }

    // MARK: - The width the row is given

    /// Holds each row to `width`, margins and `×` included, by the core's one order (ADR-0065).
    /// One question for the whole list. A row is held once, right after it is built: what it gave
    /// up is gone from it, so a row of another width is another row.
    static func fit(_ rows: [HUDSessionRowView], toWidth width: CGFloat, style: WidgetStyle) {
        let measured = rows.map { $0.measured(for: width) }
        let fits = RowCore.fits(
            measured, spacing: style.elementSpacing, comfortable: style.comfortableTitleWidth,
            least: style.minimumTitleWidth)
        for (index, row) in rows.enumerated() {
            let answer = fits.flatMap { $0.count == rows.count ? $0[index] : nil }
            row.apply(
                answer.flatMap { $0.count == row.pieces.count ? $0 : nil } ?? unansweredFits(measured[index], style))
        }
    }

    /// The row's pieces as it draws them, and the room between its margins and its `×`.
    ///
    /// Measured by asking the views rather than by adding up what they were asked to be. That was
    /// wrong twice over — an application icon draws at its own size rather than the one asked
    /// for, and a label is wider than its glyphs — and both mistakes made the room for the name
    /// larger than the one the row really had. By their alignment rectangles, which are what the
    /// row sets side by side: a label's frame is two points wider at each end.
    func measured(for width: CGFloat) -> RowCore.MeasuredRow {
        let end = dismissColumn == .none ? 0 : style.buttonSize.width + style.elementSpacing
        return RowCore.MeasuredRow(
            pieces: pieces.map { piece in
                RowCore.Piece(
                    part: piece.part.rawValue,
                    counts: piece.counts?.rawValue,
                    width: piece.part == .gap ? 0 : piece.view.alignedWidth,
                    bare: piece.number == nil ? nil : style.activityIconSize.width,
                    isSingle: piece.number?.stringValue == "1"
                )
            },
            givesWay: givesWay?.rawValue,
            width: width - edgeInsets.left - edgeInsets.right - end
        )
    }

    /// Without the core's answer only the name, or the part chosen instead, is cut to what the
    /// others leave.
    static func unansweredFits(_ row: RowCore.MeasuredRow, _ style: WidgetStyle) -> [RowCore.PieceFit] {
        let cut =
            row.pieces.firstIndex { $0.part == row.givesWay }
            ?? row.pieces.firstIndex { $0.part == RowPart.name.rawValue }
        let gaps = style.elementSpacing * CGFloat(max(row.pieces.count - 1, 0))
        let taken = row.pieces.indices.filter { $0 != cut }.map { row.pieces[$0].width }.reduce(0, +)
        let left = max(row.width - gaps - taken, 0)
        return row.pieces.indices.map { $0 == cut && row.pieces[$0].width > left ? .cut(left) : .whole }
    }

    private func apply(_ fits: [RowCore.PieceFit]) {
        // The words that give way do so whatever they were given: a figure that grows past the
        // widest expected one takes its room from them, and is never cut.
        let words = pieces.first { $0.part == givesWay } ?? pieces.first { $0.part == .name }
        (words?.view as? NSTextField).map(letGiveWay)
        for (piece, fit) in zip(pieces, fits) {
            switch fit {
            case .whole:
                break
            case .bare:
                piece.number?.removeFromSuperview()
            case .cut(let width):
                (piece.view as? NSTextField).map { cut($0, to: width) }
            case .leftOut:
                piece.view.removeFromSuperview()
                if piece.part == .resources {
                    (resourceStyle, memoryLabel, processorLabel) = (nil, nil, nil)
                }
            }
        }
        pieces = zip(pieces, fits).filter { $0.1 != .leftOut }.map(\.0)
    }

    /// Cuts a word to `width`: in the middle, which keeps both ends readable, or at its end where
    /// there is no room for two. What was cut is spelled out in full by the hover card, never by
    /// a tooltip.
    private func cut(_ label: NSTextField, to width: CGFloat) {
        let first = "\(label.stringValue.prefix(1))…"
        let whole = label.stringValue
        label.stringValue = first
        guard width >= label.alignedWidth else {
            // The first letter stays whatever the room: it is something to hover, and it tells
            // two neighbouring rows apart.
            return
        }
        label.stringValue = whole
        letGiveWay(label)
        if width < style.minimumTitleWidth {
            label.lineBreakMode = .byTruncatingTail
        }
        // An upper bound rather than an equality, so that a short name still takes only the room
        // it needs.
        label.widthAnchor.constraint(lessThanOrEqualToConstant: width).isActive = true
    }

    /// A label truncates only against a width it has been given, and only when its own compression
    /// resistance is lower than what presses on it.
    private func letGiveWay(_ label: NSTextField) {
        label.lineBreakMode = .byTruncatingMiddle
        label.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
    }

    /// The memory number, the CPU number, or both, each beside its symbol and each in a label
    /// as wide as the widest value it can show. A fixed width is what lets the numbers change in
    /// place: the row's name budget was measured once, when it was built, and a label that grew
    /// with its value would push past it.
    private func makeResources(
        _ resourceStyle: RowLayout.ResourceStyle,
        figure: ResourceFigure?,
        background: WidgetBackground,
        style: WidgetStyle
    ) -> NSView {
        var pairs: [NSView] = []
        if resourceStyle != .processor {
            let label = Self.makeFigureLabel(
                widest: RowDecisions.widestFigures.memory, background: background, style: style)
            memoryLabel = label
            pairs.append(Self.makePair(Self.makeSymbol(Self.memoryImage, background: background, style: style), label))
        }
        if resourceStyle != .memory {
            let label = Self.makeFigureLabel(
                widest: [RowDecisions.widestFigures.load], background: background, style: style)
            processorLabel = label
            pairs.append(
                Self.makePair(Self.makeSymbol(Self.processorImage, background: background, style: style), label))
        }
        self.resourceStyle = resourceStyle
        refreshResources(figure)
        let block = NSStackView(views: pairs)
        block.orientation = .horizontal
        block.alignment = .centerY
        block.spacing = style.elementSpacing
        return block
    }

    /// The style the resources part was drawn in; `nil` when the row draws none.
    private(set) var resourceStyle: RowLayout.ResourceStyle?

    /// Restates the memory and CPU numbers, and only where they read differently. Answers
    /// whether it wrote anything. `texts` is what the list asked the core for every row at
    /// once (`RowDecisions.resourceTexts`); without it the row asks for its own.
    @discardableResult
    func refreshResources(_ figure: ResourceFigure?, texts: [String]? = nil) -> Bool {
        guard let resourceStyle else {
            return false
        }
        let texts = texts ?? RowDecisions.resourceTexts(resourceStyle, figures: [figure])[0]
        let labels = [memoryLabel, processorLabel].compactMap { $0 }
        guard labels.count == texts.count else {
            assertionFailure("\(texts.count) figures for \(labels.count) labels")
            return false
        }
        return zip(labels, texts).reduce(false) { wrote, pair in Self.write(pair.1, to: pair.0) || wrote }
    }

    /// The colour the timer is drawn in now, for a test.
    var timerColor: NSColor? { timerLabel.textColor }

    /// What the row's resources part reads now, for a test: memory, then CPU.
    var shownResources: [String] {
        [memoryLabel, processorLabel].compactMap { $0?.stringValue }
    }

    private static func write(_ text: String, to label: NSTextField) -> Bool {
        guard label.stringValue != text else {
            return false
        }
        label.stringValue = text
        return true
    }

    private static let memoryImage = symbol("memorychip", described: "Memory")
    private static let processorImage = symbol("cpu", described: "CPU")

    private static func symbol(_ name: String, described description: String) -> NSImage? {
        let image = NSImage(systemSymbolName: name, accessibilityDescription: description)
        image?.isTemplate = true
        return image
    }

    private static func makeFigureLabel(
        widest: [String],
        background: WidgetBackground,
        style: WidgetStyle
    ) -> NSTextField {
        let label = NSTextField(labelWithString: RowDecisions.Swift.noFigure)
        label.font = style.figuresFont
        label.textColor = background.foregroundColor
        label.alignment = .right
        // A value wider than the widest expected one widens the label into the gap, and then into
        // the words that give way. Below required, so that it cannot break the row's width.
        label.setContentCompressionResistancePriority(.defaultHigh, for: .horizontal)
        label.setContentHuggingPriority(.required, for: .horizontal)
        let insets = label.alignmentRectInsets
        let width = widest.map { labelWidth(of: $0, font: style.figuresFont) }.max() ?? 0
        label.widthAnchor.constraint(greaterThanOrEqualToConstant: max(0, width - insets.left - insets.right))
            .isActive = true
        return label
    }

    private static let contextImage: NSImage? = {
        let image = NSImage(systemSymbolName: "brain", accessibilityDescription: "Context window")
        image?.isTemplate = true
        return image
    }()

    /// A view with no content that gives up its width last and takes any surplus first.
    ///
    /// `greaterThanOrEqualToConstant: 0` rather than no constraint at all: a stack view needs
    /// something to solve for, and zero is the right minimum — in a row too narrow to hold
    /// its own contents there is no surplus to give.
    static func makeSpacer() -> NSView {
        let spacer = NSView()
        spacer.translatesAutoresizingMaskIntoConstraints = false
        NSLayoutConstraint.activate([spacer.widthAnchor.constraint(greaterThanOrEqualToConstant: 0)])
        spacer.setContentHuggingPriority(NSLayoutConstraint.Priority(1), for: .horizontal)
        spacer.setContentCompressionResistancePriority(NSLayoutConstraint.Priority(1), for: .horizontal)
        return spacer
    }

    /// `.activeAlways` is the whole point: the widget is hovered while another application
    /// is in front, and a tracking area that only worked in the key window would report
    /// nothing exactly when the card is wanted.
    ///
    /// The area covers the row up to its dismiss button, not the button itself. Aiming at a
    /// button is aiming at a button — a card opening under the pointer there would be in the
    /// way of the very click it interrupted.
    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        if let hoverTracking {
            removeTrackingArea(hoverTracking)
        }
        let area = NSTrackingArea(
            rect: Self.hoverRect(in: bounds, before: dismissButtonFrame()),
            options: [.mouseEnteredAndExited, .activeAlways],
            owner: self
        )
        addTrackingArea(area)
        hoverTracking = area
    }

    /// Present only on a row that can be dismissed; the one part of a row that is not the row.
    private var dismissButton: RowDismissButton? {
        arrangedSubviews.lazy.compactMap { $0 as? RowDismissButton }.first
    }

    private func dismissButtonFrame() -> NSRect? {
        dismissButton?.frame
    }

    /// What is left of a row once its dismiss button is taken out of it.
    ///
    /// The button sits at the trailing end, so the answer is everything before it. Kept free
    /// of any view so the arithmetic can be checked without building a window.
    static func hoverRect(in bounds: NSRect, before buttonFrame: NSRect?) -> NSRect {
        guard let buttonFrame else {
            return bounds
        }
        guard buttonFrame.minX > bounds.minX else {
            return .zero
        }
        return NSRect(x: bounds.minX, y: bounds.minY, width: buttonFrame.minX - bounds.minX, height: bounds.height)
    }

    /// The widget's panel never becomes key, so every click on it is a "first" click, and a
    /// view that declined those would never see one.
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool {
        true
    }

    /// Every part of the row is the row, for a click. Left to AppKit, a label or an image
    /// view takes the press for itself — measured: the name, the timer, the lamp and both
    /// icons all did — and a click over the name would go nowhere. The dismiss button is the
    /// one part that keeps its own click.
    override func hitTest(_ point: NSPoint) -> NSView? {
        guard let hit = super.hitTest(point) else {
            return nil
        }
        if let dismissButton, hit.isDescendant(of: dismissButton) {
            return hit
        }
        return self
    }

    /// The widget moves when its background is dragged, and a see-through view agrees to
    /// that by default. One press then does two things at once: the row hears it, and the
    /// window starts a drag with it. Measured in the running app with the default: a click
    /// that did not travel at all still shifted the widget while it brought the session
    /// forward. Refusing here keeps a click a click; `mouseDragged` hands a press that does
    /// travel back to the window, so the widget still moves when it is meant to.
    override var mouseDownCanMoveWindow: Bool {
        false
    }

    /// A click is a press and a release inside the same row. Fired on the release, the way a
    /// button fires, so a press that changes its mind and leaves the row does nothing.
    ///
    /// The second press of a double-click is not a second click. The first is still being
    /// carried out — for a background session that is a terminal tab being opened, and the
    /// rule that stops a second tab looks for the first tab's process, which takes longer to
    /// appear than the gap between two presses.
    override func mouseDown(with event: NSEvent) {
        guard event.clickCount <= 1 else {
            pressStart = nil
            return
        }
        pressStart = convert(event.locationInWindow, from: nil)
    }

    /// A press that travels is a move of the widget, as a press anywhere else on it would
    /// have been, and from then on it is not a click. Only when the widget can actually move:
    /// with the position locked nothing is dragged, and the press stays a click — a button
    /// fires on release inside its bounds however far the finger wandered, and so does this.
    override func mouseDragged(with event: NSEvent) {
        guard let pressStart else {
            return
        }
        let point = convert(event.locationInWindow, from: nil)
        guard hypot(point.x - pressStart.x, point.y - pressStart.y) > Self.dragThreshold else {
            return
        }
        guard beginWindowDrag(event) else {
            return
        }
        self.pressStart = nil
    }

    override func mouseUp(with event: NSEvent) {
        guard pressStart != nil else {
            return
        }
        pressStart = nil
        guard bounds.contains(convert(event.locationInWindow, from: nil)) else {
            return
        }
        onFocus()
    }

    // MARK: - Accessibility

    /// One element, and a button: the `↗` was one, and a row that took over its click takes
    /// over being something assistive technology can name and press. Its parts are read
    /// through the hover card, not one by one.
    override func isAccessibilityElement() -> Bool {
        true
    }

    override func accessibilityRole() -> NSAccessibility.Role? {
        .button
    }

    /// Nothing but the `×`, and only where there is one. Left to AppKit a row that calls
    /// itself one element still hands out a child per label and per picture — measured, five
    /// of them on a row that has stopped — so the row would be a button with the parts of a
    /// button inside it. The dismiss button is the exception for the same reason it keeps its
    /// own click: it is a second action, and an action reachable only by pointing at it is an
    /// action some people do not have.
    override func accessibilityChildren() -> [Any]? {
        dismissButton.map { [$0] } ?? []
    }

    /// The session's name in full, or the bare fact of a session when the template leaves the
    /// name out or the agent has not written one yet. Not narrowed by the width: what is
    /// spoken is not measured in points.
    override func accessibilityLabel() -> String? {
        accessibleName ?? "Session"
    }

    /// The lamp says this by its colour alone.
    override func accessibilityValue() -> Any? {
        snapshot.phase.settingsName
    }

    override func accessibilityPerformPress() -> Bool {
        onFocus()
        return true
    }

    override func mouseEntered(with event: NSEvent) {
        setHighlighted(true)
        onHoverChanged(self, true)
    }

    override func mouseExited(with event: NSEvent) {
        setHighlighted(false)
        onHoverChanged(self, false)
    }

    /// The card takes half a second to appear, and a row that showed nothing until then left
    /// the pointer with no sign it was over anything at all.
    func setHighlighted(_ isHighlighted: Bool) {
        wantsLayer = true
        layer?.cornerRadius = WidgetStyle.rowCornerRadius
        layer?.backgroundColor = isHighlighted ? background.hoverColor.cgColor : NSColor.clear.cgColor
    }

    /// Where this row sits on screen, for a card that has to be placed beside it.
    var frameOnScreen: NSRect? {
        window?.convertToScreen(convert(bounds, to: nil))
    }

    /// What the timer counts: the seconds since the session last spoke.
    func secondsSilent(at now: Date) -> TimeInterval {
        now.timeIntervalSince(snapshot.lastObservedAt)
    }

    /// Restates the elapsed time on the existing label, and only when it reads differently.
    /// Answers whether it wrote anything. Everything else in a row changes only when an event
    /// arrives, and an event rebuilds the list anyway.
    ///
    /// Writing the same string to a label is not free: it marks the label for redraw, and a
    /// redraw here means re-blurring the translucent panel behind it. The label's width is
    /// fixed at three characters, so this costs no layout — only drawing, which is why the
    /// guard is worth having and why the saving is not visible in a layout counter.
    ///
    /// Measured over five simulated minutes of eight rows: 96 of 2400 ticks read
    /// differently. The other 2304 would have redrawn the same three characters.
    @discardableResult
    ///
    /// The list asks the core for every row's timer in one question and hands each its own.
    /// `nil` — the core did not answer — keeps the text already shown: a timer a second stale
    /// says more than an empty one.
    func refreshTimer(now: Date, elapsed: String?) -> Bool {
        var wrote = false

        if let elapsed, elapsed != shownElapsed {
            shownElapsed = elapsed
            timerLabel.stringValue = elapsed
            wrote = true
        }

        let color = Self.timerColor(
            for: snapshot, now: now, moments: timerMoments, background: background, lampScheme: lampScheme)
        if color != shownColor {
            shownColor = color
            timerLabel.textColor = color
            wrote = true
        }

        return wrote
    }

    /// How long the session has been silent, in the colour of what that silence means.
    ///
    /// This is what replaced the `⚠ no fresh activity` suffix: the same judgement, in three
    /// characters instead of twenty, and with the number a reader wanted anyway.
    ///
    /// It holds three characters whatever it prints, and the value sits at the right of them,
    /// the way a clock reads. The alternative — a box the width of its own value — left the
    /// lamps and icons of neighbouring rows at different places, which is worse than the one
    /// character of slack a two-character value leaves behind.
    private static func makeTimer(
        for snapshot: SessionSnapshot,
        now: Date,
        elapsed: String?,
        moments: RowCore.TimerMoments?,
        background: WidgetBackground,
        lampScheme: LampScheme,
        style: WidgetStyle
    ) -> NSTextField {
        let elapsed = elapsed ?? compactElapsed(now.timeIntervalSince(snapshot.lastObservedAt))
        let label = NSTextField(labelWithString: elapsed)
        label.font = style.timerFont
        label.alignment = .right
        label.textColor = timerColor(
            for: snapshot, now: now, moments: moments, background: background, lampScheme: lampScheme)
        label.setContentCompressionResistancePriority(.required, for: .horizontal)
        label.setContentHuggingPriority(.required, for: .horizontal)
        let insets = label.alignmentRectInsets
        label.widthAnchor.constraint(
            equalToConstant: max(0, style.timerWidth - insets.left - insets.right)
        ).isActive = true
        return label
    }

    /// Freshness only tracks the phases where silence is a question — a session in one of
    /// the others is silent for a reason the lamp already gives, and its timer stays plain.
    ///
    /// `no signal` is the exception, and an explicit one. That phase *is* a statement about
    /// how long nothing has been heard, yet freshness stops tracking it the moment it is
    /// reached, so inheriting the colour from freshness would have printed the age of a
    /// session nobody can vouch for in the same grey as one that answered a second ago.
    private static func timerColor(
        for snapshot: SessionSnapshot,
        now: Date,
        moments: RowCore.TimerMoments?,
        background: WidgetBackground,
        lampScheme: LampScheme
    ) -> NSColor {
        switch RowDecisions.timerTone(moments, snapshot: snapshot, now: now) {
        // The lamp's own colour, from the scheme a person can change. `no signal` is a phase,
        // and the lamp two points to the right is already drawing it; a second colour for the
        // same fact meant recolouring that lamp left this number the colour it used to be.
        case .noSignal: lampScheme.style(for: .disconnected).color
        case .current: background.secondaryForegroundColor
        case .quiet: ThemeInUse.look.color(.timerQuiet)
        case .stale: ThemeInUse.look.color(.timerStale)
        }
    }

    private static func makeLamp(_ appearance: SessionLampAppearance, style: WidgetStyle) -> NSView {
        SessionLampView(appearance: appearance, diameter: style.lampDiameter)
    }

    /// Which agent, and nothing else. Where the session runs used to stand beside this as a
    /// second symbol. Folding the two into one glyph — the agent's icon inside a terminal or a
    /// window frame — was drawn into real rows at 18, 20 and 22 points: it reads only from 20,
    /// which costs every row three points of height. Shown that, the owner turned down both the
    /// taller row and the combined glyph, and chose to drop the client from the row altogether.
    /// So no row carries it unless somebody asks for it: it is `RowPart.host`, off by default,
    /// and the hover card names it either way.
    private static func makeSourceIcon(for snapshot: SessionSnapshot, style: WidgetStyle) -> NSView {
        let icon = NSImageView()
        icon.image = AgentIcon.image(for: snapshot.source, size: style.agentIconSize)
        icon.imageScaling = .scaleProportionallyDown
        icon.pinSize(to: style.agentIconSize)
        return icon
    }

    /// The one mark that is about the widget rather than about the session: it says this row
    /// may be out of date. Spelled out in the hover card, like everything else in the row.
    static func makeFaultMarker(
        for snapshot: SessionSnapshot,
        background: WidgetBackground,
        style: WidgetStyle = .standard
    ) -> NSView? {
        guard let fault = snapshot.monitoringFault else {
            return nil
        }
        let icon = NSImageView()
        icon.image = NSImage(
            systemSymbolName: "exclamationmark.triangle.fill",
            accessibilityDescription: monitoringFaultSummary(for: fault)
        )
        icon.image?.isTemplate = true
        icon.contentTintColor = background.warningColor
        icon.symbolConfiguration = .init(pointSize: style.rowGlyphPointSize, weight: .regular)
        // Without this the box below is not obeyed. An `NSImageView` adds size constraints of
        // its own from the image it holds, and a symbol brings two — measured here as a
        // required 3.5 and 6 fighting the required 7 this asks for, which Auto Layout settled
        // at 9.5, half again the size, inside a row with no room for it. Told to scale down,
        // the view gives way instead. It went unseen while the row was 19 points tall and
        // anything that overran still fitted; at half that it is the row's tallest thing.
        icon.imageScaling = .scaleProportionallyDown
        icon.image?.size = style.rowGlyph
        icon.pinSize(to: style.rowGlyph)
        return icon
    }

    /// A symbol and its number. Neither carries a tooltip: the row's hover card names every
    /// counter in words, which is one place to look instead of four small targets to find.
    private static func makeCounter(
        image: NSImage?,
        text: String?,
        background: WidgetBackground,
        style: WidgetStyle
    ) -> (view: NSView, number: NSTextField?) {
        let symbol = makeSymbol(image, background: background, style: style)
        guard let text else {
            return (symbol, nil)
        }

        let label = NSTextField(labelWithString: text)
        label.font = style.countsFont
        label.textColor = background.foregroundColor
        label.setContentCompressionResistancePriority(.required, for: .horizontal)
        label.setContentHuggingPriority(.required, for: .horizontal)
        return (makePair(symbol, label), label)
    }

    private static func makeSymbol(_ image: NSImage?, background: WidgetBackground, style: WidgetStyle) -> NSImageView {
        let symbol = NSImageView()
        symbol.image = image
        symbol.contentTintColor = background.secondaryForegroundColor
        symbol.symbolConfiguration = .init(pointSize: style.activityIconPointSize, weight: .regular)
        // For the reason the fault marker gives: a symbol's own constraints outvote the box
        // unless the view is told it may scale down.
        symbol.imageScaling = .scaleProportionallyDown
        symbol.image?.size = style.activityIconSize
        symbol.pinSize(to: style.activityIconSize)
        return symbol
    }

    private static func makePair(_ symbol: NSView, _ label: NSTextField) -> NSView {
        let pair = NSStackView(views: [symbol, label])
        pair.orientation = .horizontal
        pair.alignment = .centerY
        pair.spacing = 2
        pair.setContentCompressionResistancePriority(.required, for: .horizontal)
        pair.setContentHuggingPriority(.required, for: .horizontal)
        return pair
    }

    /// How a word of text is drawn, by which part it is.
    ///
    /// The name is the row's own subject and takes the foreground colour and its own type;
    /// everything else here — the project, the branch, the model, where it runs, whose thread
    /// it is — qualifies it, and is drawn the way the counters are so that a glance finds the
    /// name first. That is the same rule the hover card follows, one line down.
    private static func makeWord(
        _ text: String,
        part: RowPart,
        background: WidgetBackground,
        style: WidgetStyle
    ) -> NSView {
        let label = NSTextField(labelWithString: text)
        label.font = part == .name ? style.titleFont : style.countsFont
        label.textColor = part == .name ? background.foregroundColor : background.secondaryForegroundColor
        label.setContentCompressionResistancePriority(.required, for: .horizontal)
        label.setContentHuggingPriority(.required, for: .horizontal)
        return label
    }
}

/// The small bezelled `×` at the end of a row that has stopped.
///
/// The one button left on a row. There used to be two of one type, told apart by a single
/// character; the other, `↗`, became the row itself.
@MainActor
final class RowDismissButton: NSButton {
    private let perform: () -> Void

    /// - Parameters:
    ///   - hasBezel: `false` where the widget is drawn too small for AppKit to draw one —
    ///     `WidgetStyle.buttonHasBezel` decides, and says what goes wrong otherwise. The box,
    ///     the click and the place at the end of the row are the same either way.
    ///   - color: what the bezel-less mark is drawn in; ignored when there is a bezel, which
    ///     takes the system's own control colour.
    init(
        font: NSFont = WidgetStyle.standard.buttonFont,
        controlSize: NSControl.ControlSize = WidgetStyle.standard.buttonControlSize,
        hasBezel: Bool = true,
        color: NSColor? = nil,
        perform: @escaping () -> Void
    ) {
        self.perform = perform
        super.init(frame: .zero)
        bezelStyle = .texturedRounded
        isBordered = hasBezel
        self.controlSize = controlSize
        self.font = font
        if hasBezel {
            title = "×"
        } else {
            Self.markWithASymbol(self, pointSize: font.pointSize, color: color)
        }
        target = self
        action = #selector(run)
    }

    /// The `×` as a symbol rather than as text, for a button with no bezel.
    ///
    /// Not a matter of taste — measured on macOS 15.3.1, on both a dark and a light widget.
    /// A disabled borderless button does not draw its title **at all**: with AppKit's own
    /// colour, with the widget's, at full strength and faded, every one came out as bare
    /// background, so a `×` that did not work yet was not merely faint but absent. The same
    /// button drawn with an image is drawn in both states, and AppKit dims the disabled one
    /// itself — measured against a light widget at 0.49 working and 0.75 not yet, where the
    /// background is 0.97.
    ///
    /// That matters more here than anywhere: a button that cannot work yet has to stay put
    /// and stay visible, because the question a person asks is "why can I not close this?"
    /// and the hover card answers it. A button that vanishes answers a different one.
    ///
    /// It also puts the mark in the same language as the rest of the row, which is symbols
    /// throughout — the counters, the fault marker — and leaves the bezelled `×` of the
    /// ordinary sizes exactly as it was.
    private static func markWithASymbol(_ button: NSButton, pointSize: CGFloat, color: NSColor?) {
        button.image = NSImage(systemSymbolName: "xmark", accessibilityDescription: "Dismiss")
        button.image?.isTemplate = true
        button.imagePosition = .imageOnly
        button.symbolConfiguration = .init(pointSize: pointSize, weight: .regular)
        button.contentTintColor = color
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        nil
    }

    @objc private func run() {
        perform()
    }
}
