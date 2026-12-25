import AgentWatchCore
import AgentWatchCoreBridge
import AppKit

@MainActor
final class HUDPanelController: NSWindowController, NSWindowDelegate {
    /// Everything the widget is currently showing. Replaced whole, by `render`, and by
    /// nothing else — see `WidgetState`.
    var openSetup: () -> Void = {}
    var openProjects: () -> Void = {}
    var openSettings: () -> Void = {}
    private var navigation: HUDNavigation {
        HUDNavigation(
            projects: { [weak self] in self?.openProjects() }, settings: { [weak self] in self?.openSettings() })
    }

    private var state = WidgetState()
    private var freshnessTimer: Timer?
    private(set) var thresholdTimer: Timer?
    /// A single deadline, including while all sessions wait or rest. No idle polling.
    private(set) var nextThresholdAt: Date?
    private let reach: (SessionSnapshot) -> SessionReach
    private let focus: (SessionSnapshot) -> SessionClick
    private let remove: (SessionSnapshot) -> Void
    /// The yes to the question a broken session's click puts, by session.
    private let endAgent: (String) -> Void
    private var background: WidgetBackground
    private var lampScheme: LampScheme
    private var backgroundOpacity: CGFloat
    /// Every size the widget is drawn at. Replaced whole by `setScale`, the way the
    /// background is: a new size is a new set of views rather than a number pushed into the
    /// ones on screen.
    private var style: WidgetStyle
    private let frameStore: HUDFrameStore
    private let settings: WidgetSettingsStore
    private let rowLayouts: RowLayoutStore
    /// The core's answer about the rows last rendered, asked again only when it can differ.
    private var rowAnswers = RowAnswers()
    /// The core's answer about every session's `×`, for the timer that wakes the widget when one
    /// starts working; asked again only when it can differ.
    private var dismissalAnswers = ClockedAnswer<[SessionSnapshot], [RowDismissal?]>()
    /// Survives the wholesale rebuild of the content view controller on every refresh,
    /// so a scrolled list does not jump back to the top twice a second.
    private var savedScrollOffset: NSPoint?
    private let container = HUDContentContainer()
    private let hoverCard = SessionHoverCard()
    /// When the card appears, stays and closes. The rule lives beside the card, free of any
    /// view; what is left here is carrying it out.
    private var hover = HoverCardState()
    private var hoverTimer: Timer?
    /// True while a drag on the border is under way. The widget performs that resize itself,
    /// so `inLiveResize` — which only knows about the window server's own drag — is false
    /// throughout, and without this the self-sizing would fight the drag frame by frame.
    private var isUserResizing = false
    /// The size a press on an edge began with: a press that moves nothing chooses no size.
    private var sizeBeforeResize: NSSize?
    /// Where the widget reads the time. One place, so a test can move it: a row gains its `×`
    /// by the clock alone, and only a clock the test holds can stage that crossing.
    var clock: () -> Date = { .now }
    /// How the rows are ordered, at a moment. The arrival order unless the app hands over the
    /// one it shares with the menu; a test that is not about order keeps the default.
    var order: ([SessionSnapshot], Date) -> [SessionSnapshot] = { sessions, _ in orderedForDisplay(sessions) }
    /// The sessions on screen, top to bottom, as last laid out.
    private(set) var shownOrder: [String] = []
    /// What the widget knows about memory and CPU, read at every rebuild. `resourcesChanged`
    /// says a new reading or a switch arrived.
    var resources: () -> WidgetResources = { WidgetResources() }
    /// Asked when a card opens, so its figures are a fresh reading rather than up to five
    /// seconds old.
    var wantsFreshResources: () -> Void = {}
    /// Whether the question to end an agent still holds, as the supervisor asks the core.
    var questionHolds: (SessionSnapshot?) -> Bool = { _ in false }

    init(
        reach: @escaping (SessionSnapshot) -> SessionReach,
        focus: @escaping (SessionSnapshot) -> SessionClick,
        remove: @escaping (SessionSnapshot) -> Void,
        endAgent: @escaping (String) -> Void = { _ in },
        background: WidgetBackground,
        lampScheme: LampScheme,
        backgroundOpacity: CGFloat,
        style: WidgetStyle = .standard,
        frameStore: HUDFrameStore,
        settings: WidgetSettingsStore,
        rowLayouts: RowLayoutStore
    ) {
        self.reach = reach
        self.focus = focus
        self.remove = remove
        self.endAgent = endAgent
        self.background = background
        self.lampScheme = lampScheme
        self.backgroundOpacity = backgroundOpacity
        self.style = style
        self.frameStore = frameStore
        self.settings = settings
        self.rowLayouts = rowLayouts
        // The floor before the size is read, not at the first refresh: the panel below is
        // created from what the store gives back, and a store still holding the tuned size's
        // floor rounds a smaller saved size up. The widget then opens larger than it was left
        // and stays there — a size a person chose is never recomputed.
        frameStore.minimumSize = style.minimumWindowSize
        // `.resizable` is kept although the widget performs its own resize: it is what macOS
        // derives the window's `AXResizable` trait from, and a window manager that lays out
        // other windows reads that trait. Not measured against a particular one.
        let panel = HUDPanel(
            contentRect: NSRect(origin: .zero, size: frameStore.size),
            styleMask: [.titled, .fullSizeContentView, .nonactivatingPanel, .resizable],
            backing: .buffered,
            defer: false
        )
        super.init(window: panel)

        panel.contentView = container
        container.onPointerLeft = { [weak self] in
            guard let self else {
                return
            }
            apply(hover.pointerLeftWidget())
            // The order held while the pointer was here gives way to the real one now, and
            // not at the next event, which may be minutes away.
            if let panel = window as? HUDPanel, !state.sessions.isEmpty {
                showRows(in: panel)
            }
        }
        container.onResizeBegan = { [weak self] in
            self?.isUserResizing = true
            self?.sizeBeforeResize = self?.window?.frame.size
        }
        container.onResizeEnded = { [weak self] in
            guard let self, let panel = window as? HUDPanel else {
                return
            }
            isUserResizing = false
            resizeEnded(of: panel)
        }
        container.setBody(
            HUDEmptyStateView(
                background: background,
                backgroundOpacity: backgroundOpacity,
                style: style,
                complaint: state.complaint,
                navigation: navigation,
                openSetup: { [weak self] in self?.openSetup() }
            )
        )
        hoverCard.style = style
        panel.titleVisibility = .hidden
        panel.titlebarAppearsTransparent = true
        panel.isFloatingPanel = true
        panel.isOpaque = false
        panel.backgroundColor = .clear
        panel.minSize = style.minimumWindowSize
        panel.hidesOnDeactivate = false
        // “Hide Others” of another app reaches this one while it is in the Dock (`DockPresence`).
        panel.canHide = false
        // Without this a panel that never becomes key sees no pointer movement, and the
        // hover card is a reaction to pointer movement.
        panel.acceptsMouseMovedEvents = true
        panel.level = .floating
        panel.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary]
        panel.hideStandardButtons()
        panel.delegate = self
        applyInteractionLocks(to: panel)
        position(panel)
        NSWorkspace.shared.notificationCenter.addObserver(
            self, selector: #selector(systemDidWake), name: NSWorkspace.didWakeNotification, object: nil)
    }

    /// A timer does not count the time the Mac was asleep, so after it a moment the widget waits
    /// for may have passed with nobody told, and the rest would come late by as much.
    @objc private func systemDidWake() {
        cancelThresholdTimer()
        refreshTimers(now: clock())
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        nil
    }

    func show() {
        window?.orderFrontRegardless()
        if !state.sessions.isEmpty {
            refreshContent()
        }
    }

    func toggle() {
        guard let window else {
            return
        }

        if window.isVisible {
            window.orderOut(nil)
            container.hideDialog(animated: false)
            endHover()
            freshnessTimer?.invalidate()
            freshnessTimer = nil
            cancelThresholdTimer()
        } else {
            show()
        }
    }

    /// The widget's one input: everything it shows, whole, every time.
    func render(_ state: WidgetState) {
        // A sweep that changed nothing still reports the whole set, and rebuilding for it
        // would throw away the row under the pointer for no reason.
        guard state != self.state else {
            return
        }
        self.state = state
        // Before anything is drawn: a theme can give a state the colour of the lamp most of its
        // sessions have. The menu bar icon is drawn after the widget and reads the same.
        ThemeInUse.phases = state.sessions.reduce(into: [:]) { $0[$1.phase, default: 0] += 1 }
        refreshContent()
        closeDialogIfMoot()
    }

    func highlight() {
        show()
        (window as? HUDPanel)?.highlight()
    }

    /// Everything a theme decides about the widget at once, so a new theme rebuilds the list
    /// once rather than once for each of them. The lamps are rebuilt rather than repainted,
    /// because a `SessionLampView` reads its look once at construction.
    func setAppearance(background: WidgetBackground, lampScheme: LampScheme, opacity: CGFloat) {
        self.background = background
        self.lampScheme = lampScheme
        backgroundOpacity = opacity
        refreshContent()
    }

    /// Draws the widget at a new size, now.
    ///
    /// Everything on screen is rebuilt, an open question included: a row reads its fonts and
    /// its height once, when it is built, so a scale that only changed the next row to arrive
    /// would leave a person choosing a size and watching nothing happen.
    ///
    /// The window's floor moves with it and is enforced here rather than left to the next
    /// resize. A widget already at the old minimum is below the new one the moment the scale
    /// grows, and macOS does not grow a window to meet a minimum it has just been given — so
    /// the rows would be laid out inside a window too short to show them.
    func setScale(_ scale: CGFloat) {
        guard scale != style.scale else {
            return
        }
        style = WidgetStyle(scale: scale)
        redrawAtScale()
        // And say which window just changed. A person choosing a size is looking at the
        // settings window, while the thing that changes is a small window elsewhere on the
        // screen — behind something, or one they have lost track of. The same outline showing
        // the widget draws, rather than a second mark invented for this.
        //
        // Here rather than beside the menu action, because the guard above is what makes it
        // honest: the controller is born with the size already saved, so nothing is lit at
        // launch and nothing is lit by a write that changes nothing.
        highlight()
    }

    private func redrawAtScale() {
        hoverCard.style = style
        refreshContent()
        if let asking = container.dialog?.sessionID {
            askToEndAgent(ofSessionWithID: asking)
        }
    }

    /// Puts the widget where the settings file says, at the size it says, as a launch does: the
    /// file has just been opened, and the widget stood somewhere else until then.
    func returnToSavedFrame(scale: CGFloat) {
        moveToSavedFrame(scale: scale) { _ in (self.frameStore.savedOrigin, self.frameStore.size) }
    }

    /// Follows an edit of the settings file made by hand, in what was edited alone. A height that
    /// follows the sessions stays, and so does the top edge of a widget whose place was not edited:
    /// the file holds the lower corner.
    func followEditedFrame(placeEdited: Bool, sizeEdited: Bool, scale: CGFloat) {
        guard placeEdited || sizeEdited || WidgetStyle(scale: scale).scale != style.scale else {
            return
        }
        let edited = frameStore.savedOrigin
        moveToSavedFrame(scale: scale) { frame in
            var size = sizeEdited ? self.frameStore.size : frame.size
            if self.frameStore.sizeFollowsSessions {
                size.height = frame.height
            }
            let origin = placeEdited ? edited : NSPoint(x: frame.minX, y: frame.maxY - size.height)
            return (origin, size)
        }
        // A new scale has made the widget grow downwards from there.
        if placeEdited, let panel = window as? NSPanel, let edited {
            position(panel, preferredOrigin: edited)
        }
    }

    private func moveToSavedFrame(scale: CGFloat, to place: (NSRect) -> (origin: NSPoint?, size: NSSize)) {
        guard let panel = window as? HUDPanel else {
            return
        }
        // The scale and its floor before the size, and the place read before the window changes:
        // each change of the window writes the frame it then has.
        style = WidgetStyle(scale: scale)
        frameStore.minimumSize = style.minimumWindowSize
        panel.minSize = style.minimumWindowSize
        let (origin, size) = place(panel.frame)
        panel.setContentSize(size)
        position(panel, preferredOrigin: origin)
        redrawAtScale()
    }

    /// Keeps the window at least as large as the current size needs.
    ///
    /// Here rather than in `setScale`, so it covers the two other ways a widget can find
    /// itself under its own floor: a launch reading a scale already saved, and
    /// `Reset Size`, which writes the size a fresh install has whatever scale is in
    /// force. `minSize` alone does not do it — macOS does not grow a window to meet a minimum
    /// it has just been handed — so the rows would be laid out inside a window too short to
    /// show them.
    ///
    /// Deliberately without `frameStore.save`: growing to meet a floor is the app's doing,
    /// and a saved size is by definition one a person chose — saving it would end the widget
    /// sizing itself to its sessions, which is how a fresh install behaves. `windowDidResize`
    /// remembers the size when the size really is the person's.
    private func enforceMinimumSize(of panel: HUDPanel) {
        panel.minSize = style.minimumWindowSize
        // The same floor on the way into the file. The window and the store both clamp, and a
        // size legal for one and rounded up by the other springs back on the next launch.
        frameStore.minimumSize = style.minimumWindowSize
        let grown = NSSize(
            width: max(panel.frame.width, style.minimumWindowSize.width),
            height: max(panel.frame.height, style.minimumWindowSize.height)
        )
        guard grown != panel.frame.size else {
            return
        }
        panel.setContentSize(grown)
    }

    func shutdown() {
        container.hideDialog(animated: false)
        endHover()
        freshnessTimer?.invalidate()
        freshnessTimer = nil
        cancelThresholdTimer()
        NSWorkspace.shared.notificationCenter.removeObserver(self)
        close()
    }

    private func refreshContent() {
        guard let panel = window as? HUDPanel else {
            return
        }

        // The body is swapped inside a container that stays put, rather than replacing the
        // window's content view. Two reasons: the cursor overlay has to outlive a refresh,
        // and assigning a content view *controller* would resize the window to the new
        // view's fitting size — which for a scroll view with no intrinsic height is the
        // window minimum, and collapsed the widget on every refresh.
        enforceMinimumSize(of: panel)
        if state.sessions.isEmpty {
            container.setBody(
                HUDEmptyStateView(
                    background: background,
                    backgroundOpacity: backgroundOpacity,
                    style: style,
                    complaint: state.complaint,
                    navigation: navigation,
                    openSetup: { [weak self] in self?.openSetup() }
                )
            )
        } else {
            showRows(in: panel)
        }

        resizeIfSelfSizing(panel)
        // The shadow of a window that is not opaque is cut from what it shows, and new content
        // at the same size does not cut a new one: measured on macOS 15.7.7, the first empty
        // state stayed readable through the backdrop under the row that replaced it.
        panel.invalidateShadow()
        panel.updateHighlightOverlay()
        updateFreshnessTimer()
        updateThresholdTimer(now: clock())
        refreshHoverCard()
    }

    /// Hands the list what every row should show, and lets it rebuild only the rows that
    /// differ.
    ///
    /// A list already on screen is kept unless something it cannot change by itself has
    /// moved: the width decides how much of each name fits, and the usage block under the
    /// divider is not made of rows. Either of those is rare — a resize, the first limits of an
    /// account — and rebuilding the list for them costs nothing anybody sees. New figures of the
    /// same accounts are not: a working Codex session can bring them at every read of its chat.
    private func showRows(in panel: HUDPanel, now: Date? = nil) {
        let width = panel.contentLayoutRect.width
        // One moment for the models and for the rows built from them: two readings of the
        // clock would let a row's age disagree with the thresholds decided beside it.
        let moment = now ?? clock()
        // Held while the pointer is over the widget: a row that moved then would move out from
        // under the pointer, onto the next row's click. The real order waits for the pointer
        // to leave.
        let ordered = order(state.sessions, moment)
        let shown =
            container.isPointerInside ? SessionOrdering.holdingPlaces(of: shownOrder, in: ordered) : ordered
        shownOrder = shown.map(\.id)
        let watchesResources = resources().isWatching
        // Read once a render rather than once a row: the core reads it from the file's values.
        let layout = rowLayouts.layout
        let models = HUDRowModel.models(
            of: shown, now: moment, layout: layout, watchesResources: watchesResources, answers: &rowAnswers)

        if let listView = container.body as? HUDSessionListView,
            listView.canShow(
                usageLimits: state.usageLimits,
                atWidth: width,
                background: background,
                lampScheme: lampScheme,
                backgroundOpacity: backgroundOpacity,
                style: style
            )
        {
            listView.apply(models: models, usageLimits: state.usageLimits, now: moment)
            return
        }

        container.setBody(
            HUDSessionListView(
                models: models,
                usageLimits: state.usageLimits,
                now: moment,
                availableWidth: width,
                focus: { [weak self] snapshot in self?.rowClicked(snapshot) },
                remove: remove,
                background: background,
                lampScheme: lampScheme,
                backgroundOpacity: backgroundOpacity,
                style: style,
                navigation: navigation,
                restoredScrollOffset: savedScrollOffset,
                onScroll: { [weak self] offset in
                    self?.savedScrollOffset = offset
                },
                onHoverChanged: { [weak self] row, isInside in
                    self?.hoverChanged(row, isInside: isInside)
                },
                resourceFigures: { [weak self] snapshots in
                    self?.resources().figures(for: snapshots) ?? snapshots.map { _ in nil }
                }
            )
        )
    }

    /// A new reading, or watching switched. A row that gains or loses its resources part is
    /// rebuilt, once; every other row restates its numbers in place, and an open card is
    /// rewritten. A rebuild every five seconds would take the row from under the pointer and
    /// cancel a card that was about to open.
    func resourcesChanged() {
        if let panel = window as? HUDPanel, !state.sessions.isEmpty {
            showRows(in: panel)
            (container.body as? HUDSessionListView)?.refreshResources()
        }
        refreshHoverCardText(now: clock())
    }

    /// A click on a row, which a broken session and a headless run answer with a question
    /// instead of a window.
    func rowClicked(_ snapshot: SessionSnapshot) {
        if case .asksToEndAgent = focus(snapshot) {
            askToEndAgent(ofSessionWithID: snapshot.id)
        }
    }

    private func askToEndAgent(ofSessionWithID id: String) {
        // Read from what is on screen now: the click has just marked the row, and the widget
        // was redrawn for it before the answer came back.
        guard let session = state.sessions.first(where: { $0.id == id }),
            let question = SupervisorRules.endAgentQuestion(for: session)
        else {
            return
        }
        endHover()
        container.showDialog(
            EndAgentDialog(
                sessionID: id,
                sessionName: question.name,
                reason: question.reason,
                style: style,
                onCancel: { [weak self] in
                    self?.container.hideDialog()
                },
                onEnd: { [weak self] in
                    self?.container.hideDialog()
                    self?.endAgent(id)
                }
            )
        )
    }

    /// The open dialog, for a test: its question and its two buttons.
    var visibleDialog: EndAgentDialog? {
        container.dialog
    }

    /// A question that no longer holds closes without an answer (`questionHolds`).
    private func closeDialogIfMoot() {
        guard let dialog = container.dialog else {
            return
        }
        let session = state.sessions.first { $0.id == dialog.sessionID }
        if !questionHolds(session) {
            container.hideDialog()
        }
    }

    /// Every row the widget is showing, in order. The one way a test can see what the list
    /// did with a report rather than what it was told.
    var visibleRows: [HUDSessionRowView] {
        (container.body as? HUDSessionListView)?.rows ?? []
    }

    /// Keyed by session, not by row view: an event rebuilds the list, and a card tied to the
    /// view it was opened from would vanish mid-read on exactly the busy session a reader is
    /// most likely to be inspecting.
    func hoverChanged(_ row: HUDSessionRowView, isInside: Bool) {
        // The rows' own tracking goes on under an open dialog, and a card over it would read
        // as part of the question.
        guard container.dialog == nil else {
            return
        }
        let sessionID = row.snapshot.id
        apply(isInside ? hover.pointerEntered(sessionID: sessionID) : hover.pointerLeft(sessionID: sessionID))
    }

    /// Carries out what `HoverCardState` decided. Everything that needs a window is here and
    /// nothing that needs a decision is.
    private func apply(_ action: HoverCardAction) {
        switch action {
        case .none:
            break
        case let .arm(sessionID):
            armHoverCard(for: sessionID)
        case let .present(sessionID):
            presentHoverCard(for: sessionID)
        case let .reattach(sessionID):
            // The replacement row gets no arrival of its own if the pointer has not moved, so
            // the highlight has to be put back by hand.
            currentRow(for: sessionID)?.setHighlighted(true)
            refreshHoverCardText(now: clock())
        case .dismiss:
            endHover()
        }
    }

    private func armHoverCard(for sessionID: String) {
        hoverTimer?.invalidate()
        hoverTimer = Timer.scheduledTimer(
            withTimeInterval: SessionHoverCard.appearanceDelay,
            repeats: false
        ) { [weak self] _ in
            Task { @MainActor [weak self] in
                guard let self else {
                    return
                }
                self.hoverTimer = nil
                self.showHoverCard(for: sessionID)
            }
        }
    }

    /// The countdown for this session has finished. Shows the card if the pointer is still
    /// where it was; a test uses this to arrive at the same place without waiting half a
    /// second for a timer.
    func showHoverCard(for sessionID: String) {
        apply(hover.countdownFinished(for: sessionID))
    }

    private func presentHoverCard(for sessionID: String) {
        guard let row = currentRow(for: sessionID), let frame = row.frameOnScreen else {
            return
        }
        hoverCard.show(text: cardText(for: row.snapshot, now: clock()), below: frame)
        wantsFreshResources()
    }

    /// What the hover card is showing, or `nil` when none is open. The card is a window of
    /// its own, so this is how a test sees it.
    var visibleHoverCardText: String? {
        hoverCard.isVisible ? hoverCard.text : nil
    }

    /// The pointer arriving over the widget, as its container reports it — for a test.
    func pointerEnteredWidget() {
        container.pointerEntered()
    }

    /// The pointer leaving the widget, as its container reports it — for a test.
    func pointerLeftWidget() {
        container.pointerLeft()
    }

    func currentRow(for sessionID: String) -> HUDSessionRowView? {
        (container.body as? HUDSessionListView)?.row(for: sessionID)
    }

    private func cardText(for snapshot: SessionSnapshot, now: Date) -> String {
        hoverCardText(
            for: snapshot,
            now: now,
            layout: rowLayouts.layout,
            reach: reach(snapshot),
            resources: resources().card(for: snapshot)
        )
    }

    /// Also called directly when the widget goes away, which is a dismissal no pointer
    /// reports.
    private func endHover() {
        hover = HoverCardState()
        hoverTimer?.invalidate()
        hoverTimer = nil
        hoverCard.hide()
    }

    /// Keeps an open card truthful across a rebuild, and closes it when its session leaves.
    private func refreshHoverCard() {
        apply(hover.sessionsChanged(to: state.sessions.lazy.map(\.id)))
    }

    /// The card carries the same age the row's timer does — "Last event 12s ago". Refreshed
    /// only when the list is rebuilt, it stood still above a row whose timer was ticking, so
    /// the two disagreed for as long as the session stayed quiet.
    private func refreshHoverCardText(now: Date) {
        guard
            hoverCard.isVisible,
            let hoveredSessionID = hover.hoveredSessionID,
            let snapshot = state.sessions.first(where: { $0.id == hoveredSessionID })
        else {
            return
        }
        hoverCard.updateText(cardText(for: snapshot, now: now))
    }

    /// Only touches the size while the widget is still sizing itself. Once a size has
    /// been chosen by hand, a new session must not resize the window under the cursor.
    ///
    /// The `inLiveResize` guard is what makes a hand resize possible at all: events arrive
    /// every few seconds, each one refreshes the content, and without the guard this would
    /// snap the height back mid-drag — so the drag could never finish and no size would
    /// ever be saved to stop the self-sizing.
    private func resizeIfSelfSizing(_ panel: HUDPanel) {
        guard frameStore.sizeFollowsSessions, !panel.inLiveResize, !isUserResizing else {
            return
        }

        let topLeftCorner = NSPoint(x: panel.frame.minX, y: panel.frame.maxY)
        // Asked of the view that does the laying out, rather than re-derived from its
        // constants here. Two copies of one geometry drift the moment either is touched.
        let listHeight = HUDSessionListView.selfSizedHeight(
            sessionCount: min(state.sessions.count, WindowConstants.current.mostRowsFollowed),
            usageLimits: state.usageLimits,
            background: background,
            style: style,
            navigation: true
        )
        // Never shorter than the widget's own minimum, which is the height the empty state
        // needs: a one-row list that came out shorter would leave the widget below the size
        // a person is allowed to drag it to.
        let floor = style.minimumWindowSize.height
        let height = state.sessions.isEmpty ? floor : max(floor, listHeight)
        // Only when it actually changes. Resizing and repositioning a window are requests to
        // the window server, and this runs on every event — asking it to make the window the
        // size it already is, twice a second, is work nobody sees.
        guard abs(panel.frame.height - height) > 0.5 else {
            return
        }
        panel.setContentSize(NSSize(width: panel.frame.width, height: height))
        position(
            panel,
            preferredOrigin: NSPoint(
                x: topLeftCorner.x,
                y: topLeftCorner.y - panel.frame.height
            )
        )
    }

    private func updateFreshnessTimer() {
        guard
            window?.isVisible == true,
            state.sessions.contains(where: { $0.phase.tracksFreshness })
        else {
            freshnessTimer?.invalidate()
            freshnessTimer = nil
            return
        }
        guard freshnessTimer == nil else {
            return
        }

        freshnessTimer = Timer.scheduledTimer(withTimeInterval: 1, repeats: true) { [weak self] _ in
            Task { @MainActor [weak self] in
                self?.refreshTimers()
            }
        }
    }

    /// The one-second tick. Takes the moment as a parameter so a test can advance it
    /// instead of waiting for it.
    func refreshTimers(now: Date = .now) {
        if let panel = window as? HUDPanel, !state.sessions.isEmpty {
            showRows(in: panel, now: now)
        }
        refreshHoverCardText(now: now)
        updateThresholdTimer(now: now)
    }

    private func cancelThresholdTimer() {
        thresholdTimer?.invalidate()
        thresholdTimer = nil
        nextThresholdAt = nil
    }

    /// One wakeup for the next moment at which the widget reads differently with nothing having
    /// happened: a `×` starts to work, or a limits line in its short form changes its word.
    private func updateThresholdTimer(now: Date) {
        guard window?.isVisible == true else {
            cancelThresholdTimer()
            return
        }
        // Taken from the core's answer rather than worked out again — see `becomesDismissibleAt`.
        // A session it could not answer for has a working `×` already and nothing to wait for.
        let sessions = state.sessions
        let dismissals = dismissalAnswers.answer(to: sessions, now: now) {
            let answer = RowCore.dismissals(of: sessions, now: now) ?? []
            return (answer, answer.compactMap { $0?.becomesDismissibleAt }.min())
        }
        let limits = (container.body as? HUDSessionListView)?.limitsChangeAt
        let deadline = (dismissals.compactMap { $0?.becomesDismissibleAt } + [limits].compactMap { $0 }).min()
        guard deadline != nextThresholdAt else {
            return
        }
        cancelThresholdTimer()
        guard let deadline else {
            return
        }
        nextThresholdAt = deadline
        thresholdTimer = Timer.scheduledTimer(withTimeInterval: max(0, deadline.timeIntervalSince(now)), repeats: false)
        {
            [weak self] _ in
            Task { @MainActor [weak self] in
                guard let self else { return }
                self.cancelThresholdTimer()
                self.refreshTimers(now: self.clock())
            }
        }
    }

    func windowDidMove(_ notification: Notification) {
        guard let panel = notification.object as? NSPanel, panel === window else {
            return
        }
        frameStore.save(panel.frame.origin)
    }

    func windowDidResize(_ notification: Notification) {
        guard let panel = notification.object as? NSPanel, panel === window else {
            return
        }
        // A drag changes the size on every frame. Persisting and rebuilding the list that
        // often is wasted work, so both wait for the end of the drag — `windowDidEndLiveResize`
        // for the window server's own, `onResizeEnded` for the one the border strip performs.
        // Auto Layout keeps the rows sensible in the meantime. What is left here is a resize
        // the app did not start and the user did not drag — a window manager, typically.
        guard !panel.inLiveResize, !isUserResizing, !frameStore.sizeFollowsSessions else {
            return
        }
        rememberSize(of: panel)
    }

    func windowWillStartLiveResize(_ notification: Notification) {
        guard let panel = notification.object as? NSPanel, panel === window else {
            return
        }
        sizeBeforeResize = panel.frame.size
    }

    func windowDidEndLiveResize(_ notification: Notification) {
        guard let panel = notification.object as? NSPanel, panel === window else {
            return
        }
        resizeEnded(of: panel)
    }

    private func resizeEnded(of panel: NSPanel) {
        defer { sizeBeforeResize = nil }
        guard panel.frame.size != sizeBeforeResize else {
            // What the press held back: the height may have a new session to follow.
            return refreshContent()
        }
        rememberSize(of: panel)
    }

    private func rememberSize(of panel: NSPanel) {
        frameStore.save(panel.frame.size)
        // The width decides how much of each session name fits, so the rows are rebuilt
        // once the new width is final.
        refreshContent()
    }

    /// Applies a settings change that only the content knows about.
    ///
    /// `render(_:)` returns early when nothing about the state changed, which is
    /// what keeps the row under the pointer alive — so a setting toggled between two events
    /// would otherwise sit unapplied until the next one arrived, and the menu item would
    /// look broken and then fix itself minutes later.
    func refreshSettings() {
        refreshContent()
    }

    /// Reapplies both locks. Style mask and drag behaviour are mutable at runtime, so a
    /// toggle takes effect without rebuilding the window.
    func refreshInteractionLocks() {
        guard let panel = window as? HUDPanel else {
            return
        }
        applyInteractionLocks(to: panel)
    }

    /// Puts the widget back in the middle of the main screen.
    ///
    /// "Main" here is the screen carrying the menu bar — `NSScreen.screens.first`, the same one
    /// a first launch places the widget on. Not `NSScreen.main`, which is the screen of the
    /// active window: this application is seldom the active one, so that would
    /// resolve to wherever some other application happens to be, and the same menu item would
    /// send the widget somewhere different each time.
    ///
    /// Works while the position is locked. The lock exists to stop a stray drag, not the app,
    /// and a widget stranded on a display that has since been unplugged would otherwise have
    /// no way home without turning the lock off first.
    ///
    /// The new place is saved, so it survives a restart the way a dragged one does.
    func resetPosition() {
        guard let panel = window else {
            return
        }
        // Whichever way it goes back, say where it went. Unlike a new size this needs no guard
        // against a move that moves nothing: both resets are a button somebody chose to press,
        // and a person pressing `Reset Position` is asking where the widget is at least as much
        // as they are asking for it to be moved. The middle of the main
        // screen is still a place they have to find.
        defer { highlight() }
        guard let visibleFrame = NSScreen.screens.first?.visibleFrame else {
            panel.center()
            return
        }

        guard let origin = HUDPlacement.centeredOrigin(for: panel.frame.size, in: visibleFrame) else { return }
        panel.setFrameOrigin(origin)
        // Saved from the window rather than from the arithmetic: the window server rounds an
        // origin to whole points, so on an odd-sized widget the two differ by half a point and
        // the store would hold a position the widget never actually had.
        frameStore.save(panel.frame.origin)
    }

    /// Returns the widget to sizing itself from the number of sessions, at the size a fresh
    /// install has.
    func resetSize() {
        frameStore.resetSize()
        guard let panel = window as? HUDPanel else {
            return
        }
        panel.setContentSize(frameStore.size)
        refreshContent()
        // And the same answer a new size gives, for the same reason: the window that
        // changed is somewhere else on the screen while the person is looking at a menu.
        highlight()
    }

    private func applyInteractionLocks(to panel: HUDPanel) {
        let isResizable = !settings.locksSize
        // Both drag surfaces, not just the background: the panel is `.titled` with a
        // transparent bar, so the title strip stays draggable unless `isMovable` is cleared
        // as well.
        panel.isMovable = !settings.locksPosition
        panel.isMovableByWindowBackground = !settings.locksPosition
        // Only on a real change, and the buttons are hidden again straight after. AppKit
        // rebuilds the window's frame view for any assignment to the style mask, and the
        // rebuilt frame arrives with a fresh set of standard buttons — visible ones. Hiding
        // them in `init` alone lasted until the first `Lock Size` toggle, after which a
        // widget with no title bar grew traffic lights.
        if isResizable != panel.styleMask.contains(.resizable) {
            if isResizable {
                panel.styleMask.insert(.resizable)
            } else {
                panel.styleMask.remove(.resizable)
            }
            panel.hideStandardButtons()
        }
        // A resize cursor over an edge that cannot be dragged would be a promise the widget
        // does not keep.
        container.isResizable = isResizable
    }

    private func position(_ panel: NSPanel, preferredOrigin: NSPoint? = nil) {
        let visibleFrames = NSScreen.screens.map(\.visibleFrame)
        guard let primaryVisibleFrame = visibleFrames.first else {
            panel.center()
            return
        }

        let hadSavedOrigin = frameStore.savedOrigin != nil
        guard
            let origin = HUDPlacement.origin(
                savedOrigin: preferredOrigin ?? frameStore.savedOrigin,
                size: panel.frame.size,
                visibleFrames: visibleFrames,
                primaryVisibleFrame: primaryVisibleFrame,
                margin: CGFloat(WindowConstants.current.screenMargin)
            )
        else { return }
        panel.setFrameOrigin(origin)
        // The first placement is the first time there is a real answer to where the widget
        // is: the middle of a screen this code has just been told about. Written down so the
        // settings file describes the widget completely, rather than by an absence that only
        // the source explains.
        if !hadSavedOrigin {
            frameStore.save(panel.frame.origin)
        }
    }
}
