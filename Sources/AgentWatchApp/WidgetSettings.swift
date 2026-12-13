import AgentWatchCore
import AgentWatchCoreBridge
import Foundation

enum WaitingBeaconScope: String {
    case fullScreenOnly
    case allModes
}

/// What happens to a session once the app knows it is over.
enum ClosedSessionRetention: Equatable {
    /// Keep it until the person dismisses it with `×`.
    case manual
    case after(TimeInterval)

    var seconds: TimeInterval {
        switch self {
        case .manual: 0
        case let .after(seconds): seconds
        }
    }

    init(seconds: TimeInterval) {
        self = seconds > 0 ? .after(seconds) : .manual
    }
}

/// Which setting changed, for the one place that knows what to do about it.
///
/// One vocabulary across both preference stores, so `AppDelegate` has one function that
/// knows the follow-up for every setting rather than one per store.
enum WidgetSetting: String {
    case interactionLocks
    case closedSessionRetention
    case transcriptPollInterval
    case theme
    case scale
    case toggleShortcut
    case rowLayout
    case menuBarIcon
    case menuSessions
    case sessionOrder
    case headlessRuns
    case agentFolders
}

/// Widget preferences that are not about colour.
///
/// The locks exist because the widget sits under the cursor all day: one stray drag
/// on the background moves it, and once it is resizable one stray drag on an edge
/// reshapes it. Locking is the only way to make those gestures impossible.
final class WidgetSettingsStore: PreferenceDefaults {
    static let defaultClosedSessionRetention: TimeInterval = 120
    static let offeredClosedSessionRetentions: [ClosedSessionRetention] = [
        .after(120),
        .after(600),
        .manual,
    ]

    /// Five seconds. The gap between a call ending and the row saying so, for the endings
    /// only the transcript reports — chosen because it is the slowest that still reads as
    /// the widget keeping up, and every tick costs a scan of a growing file.
    static let defaultTranscriptPollInterval: TimeInterval = 5
    /// `nil` is off. Offered rather than free-form because the honest range is narrow: below
    /// three seconds the reading costs more than the delay it saves, above ten the widget
    /// stops feeling live.
    static let offeredTranscriptPollIntervals: [TimeInterval?] = [3, 5, 10, nil]

    /// How much larger or smaller than its tuned size the widget may be drawn.
    ///
    /// Both ways round 1, in equal steps. The range started at 1 and went up, on the
    /// reasoning that every number in `WidgetStyle` was chosen at 1 and drawing below it only
    /// makes the widget worse; the owner asked for the other half, and a widget that is
    /// glanced at rather than read is a fair thing to want smaller. So the tuned size is the
    /// middle of the range now, not its floor.
    static let minimumScale: CGFloat = 0.5
    static let maximumScale: CGFloat = 2
    /// What a widget nobody has touched is drawn at. Its own constant, not the floor: while
    /// the range only went up, the two were the same number, and turning the range downwards
    /// silently made a fresh install open at half size.
    static let defaultScale: CGFloat = 1
    /// How far apart the stops the slider snaps to are, in percent.
    ///
    /// The range was offered in quarter steps first, which moves a quarter of the widget in
    /// one step: the owner asked for something finer, five percent at the coarsest. Still
    /// stops rather than a free slider — a slider with hundreds of positions offers sizes
    /// nobody can tell apart — but close enough together that a person settles on a size
    /// instead of choosing between the two either side of the one they wanted.
    static let scaleStepPercent = 5
    /// Every size on offer, the floor to the ceiling in `scaleStepPercent` steps.
    ///
    /// Counted in whole percents rather than by adding 0.05 repeatedly, because 0.05 is not a
    /// number a `Double` holds exactly and the last stop has to be `maximumScale` itself: it
    /// is where the slider ends, and a stop a hair short of it would be a size the widget can
    /// be set to and the list does not name.
    ///
    /// The quarter steps carried a second argument — that a quarter of a tuned number is
    /// still a whole point. It was never load-bearing: `WidgetStyle.points` rounds every
    /// scaled number anyway, which is what actually keeps a label off a half point.
    static let offeredScales: [CGFloat] = stride(
        from: Int((minimumScale * 100).rounded()),
        through: Int((maximumScale * 100).rounded()),
        by: scaleStepPercent
    ).map { CGFloat($0) / 100 }

    /// What a fresh install hides and shows the widget with — `⌥⌘W`.
    ///
    /// Kept as the text that goes into the file rather than built from a key code, because
    /// building one is failable: a default that might be nothing would need a fallback no test
    /// could ever reach. That these four characters really mean `⌥⌘W` is a test's job instead.
    static let defaultToggleShortcut = "opt+cmd+13"
    /// What the file holds when a person has cleared the shortcut.
    ///
    /// A state of its own rather than a missing key, because a missing key is what a fresh
    /// install looks like — and that one is given `⌥⌘W`.
    static let noToggleShortcut = ""

    /// The switches, by their keys in the settings file: the core writes them as one kind of
    /// change and needs to be told which.
    private enum Flag {
        static let locksPosition = "lockWidgetPosition"
        static let locksSize = "lockWidgetSize"
        static let showsWidget = "showsWidget"
        static let showsFullScreenDot = "showsFullScreenDot"
        static let showsHeadlessRuns = "showsHeadlessRuns"
        static let showsUsageLimitsInMenu = "showsUsageLimitsInMenu"
        static let showsMachineResourcesInMenu = "showsMachineResourcesInMenu"
        static let listsSessionsInMenu = "listsSessionsInMenu"
    }

    /// Something waiting for the person, and something finished for them to look at: the two
    /// states where a switch to the session has a next move behind it.
    static let defaultMenuSessionAttentions: Set<SessionAttention> = [.needsPerson, .done]

    /// Eight: the most lines the menu showed before its list could scroll.
    static let defaultMenuSessionsBeforeScrolling = 8
    /// Three is the fewest that still reads as a list under the trackpad. Twenty lines are
    /// 440 points, which a laptop's screen holds together with the rest of the menu; a menu
    /// taller than its screen scrolls as a whole, and the list inside it would scroll twice.
    static let menuSessionsBeforeScrollingRange = 3...20

    private let reading: SettingsReading

    /// Every key this store owns at the value a file without it should get. Reading and writing
    /// are the Rust core's (`WidgetSettingsCore`); a core that does not answer seeds nothing.
    var defaultValues: [String: JSONValue] {
        WidgetSettingsCore.defaults(
            toggleShortcut: AgentWatchPaths.isDevelopmentBuild ? Self.noToggleShortcut : Self.defaultToggleShortcut)
            ?? [:]
    }

    /// Told after every write, so the follow-up for each setting is written once.
    ///
    /// Three collaborators read this store lazily and nothing tells them a value has moved,
    /// so every setting needs a poke afterwards — and each needs a different one. Which one a
    /// write calls for is the core's to say (`announces`), so a writer cannot forget it.
    var onChange: ((WidgetSetting) -> Void)?

    init(preferences: PreferenceFile) {
        reading = SettingsReading(preferences: preferences)
    }

    private var values: WidgetSettingsCore.Values { reading.values }

    /// Writes what the core says `change` writes, and announces the setting it names.
    private func apply(_ change: WidgetSettingsCore.Change) {
        if let setting = reading.apply(change).announces {
            onChange?(setting)
        }
    }

    var locksPosition: Bool { values.locksPosition }

    var locksSize: Bool { values.locksSize }

    var closedSessionRetention: ClosedSessionRetention {
        ClosedSessionRetention(seconds: values.closedSessionRetention)
    }

    /// How often each working session's transcript is read, or `nil` when it is not read.
    ///
    /// Turning it off leaves the hooks running: the widget keeps working and loses only the
    /// endings hooks never report — a call stopped by a person, and the real end of a
    /// background command. A stored value out of range reads as off rather than clamped: only
    /// an edited file holds one, and reading a file every tenth of a second because a number
    /// was mistyped is worse than not reading it.
    var transcriptPollInterval: TimeInterval? { values.transcriptPollInterval }

    /// How much larger than its tuned size the widget draws itself: clamped and snapped to the
    /// nearest stop, unlike the poll interval — a scale out of range still means larger or
    /// smaller.
    var scale: CGFloat { CGFloat(values.scale) }

    /// Writes nothing when the value has not moved: this one is behind a slider that fires on
    /// every frame of a drag, and each write rebuilds every row in the widget.
    func setScale(_ scale: CGFloat) {
        // The question to the core is JSON, which has no infinity: one past either end is that
        // end, as the core would clamp it, and a number that is no number writes nothing.
        guard !scale.isNaN else { return }
        apply(.scale(Double(min(max(scale, Self.minimumScale), Self.maximumScale))))
    }

    /// The combination that hides and shows the widget from anywhere, or nothing.
    var toggleShortcut: WidgetShortcut? {
        guard !AgentWatchPaths.isDevelopmentBuild else { return nil }
        return WidgetShortcut(stored: values.toggleShortcut ?? Self.defaultToggleShortcut)
    }

    /// What the status item draws: the sphere until a person picks the grid — including a copy
    /// updating into this version and one that stored a style this version no longer has.
    var menuBarIconStyle: MenuBarIconStyle {
        MenuBarIconStyle(rawValue: values.menuBarIconStyle) ?? .sphere
    }

    func setMenuBarIconStyle(_ style: MenuBarIconStyle) {
        apply(.menuBarIconStyle(style.rawValue))
    }

    /// Whether the widget was on screen when it was last shown or hidden, so the next launch
    /// opens it the same way. Shown on a fresh install: the empty widget is where the first
    /// launch offers `Connect Agent →`.
    var showsWidget: Bool { values.showsWidget }

    func setShowsWidget(_ isShown: Bool) {
        apply(.flag(key: Flag.showsWidget, isOn: isShown))
    }

    /// Retain the original enable switch when upgrading from the full-screen dot.
    var showsFullScreenDot: Bool { values.showsFullScreenDot }

    func setShowsFullScreenDot(_ isShown: Bool) {
        apply(.flag(key: Flag.showsFullScreenDot, isOn: isShown))
    }

    var waitingBeaconScope: WaitingBeaconScope {
        WaitingBeaconScope(rawValue: values.waitingBeaconScope) ?? .fullScreenOnly
    }

    func setWaitingBeaconScope(_ scope: WaitingBeaconScope) {
        apply(.waitingBeaconScope(scope.rawValue))
    }

    /// Whether `claude -p`, Agent SDK runs and `codex exec` get rows, in the widget, the menu
    /// and the icon's counts alike. Off until asked: a program starts them, and the session
    /// that started one usually has a row of its own already (ADR-0021).
    var showsHeadlessRuns: Bool { values.showsHeadlessRuns }

    func setShowsHeadlessRuns(_ isShown: Bool) {
        apply(.flag(key: Flag.showsHeadlessRuns, isOn: isShown))
    }

    /// The states the icon counts, in either of its drawn styles. All four until a person
    /// takes some away, and never none: an icon with nothing to count has nothing to draw.
    var menuBarIconAttentions: Set<SessionAttention> {
        Set(values.menuBarIconAttentions.compactMap(SessionAttention.init(rawValue:)))
    }

    /// Taking away the last state is refused here as well as in the menu, which greys it:
    /// the menu is not the only writer.
    func setMenuBarIconShows(_ attention: SessionAttention, _ isShown: Bool) {
        apply(.menuBarIconShows(attention: attention.rawValue, isShown: isShown))
    }

    // Menu details are read on opening, so these preferences need no live redraw.
    var showsUsageLimitsInMenu: Bool { values.showsUsageLimitsInMenu }

    func setShowsUsageLimitsInMenu(_ isShown: Bool) {
        apply(.flag(key: Flag.showsUsageLimitsInMenu, isOn: isShown))
    }

    var showsMachineResourcesInMenu: Bool { values.showsMachineResourcesInMenu }

    func setShowsMachineResourcesInMenu(_ isShown: Bool) {
        apply(.flag(key: Flag.showsMachineResourcesInMenu, isOn: isShown))
    }

    /// Whether the menu opens with a line for each session it is set to list. On for the
    /// reason the counts are: a feature that exists to be seen is not served by a switch
    /// nobody would find, and this one is two levels down.
    var listsSessionsInMenu: Bool { values.listsSessionsInMenu }

    func setListsSessionsInMenu(_ isListed: Bool) {
        apply(.flag(key: Flag.listsSessionsInMenu, isOn: isListed))
    }

    /// The states whose sessions the menu lists, kept when the list itself is off. Only the
    /// counted states: a closed session is over, and nothing lists it (ADR-0002).
    var menuSessionAttentions: Set<SessionAttention> {
        Set(values.menuSessionAttentions.compactMap(SessionAttention.init(rawValue:)))
    }

    func setMenuLists(_ attention: SessionAttention, _ isListed: Bool) {
        apply(.menuLists(attention: attention.rawValue, isListed: isListed))
    }

    /// How many sessions the menu shows before its list scrolls, clamped into range.
    var menuSessionsBeforeScrolling: Int { values.menuSessionsBeforeScrolling }

    func setMenuSessionsBeforeScrolling(_ count: Int) {
        apply(.menuSessionsBeforeScrolling(count))
    }

    /// How the widget and the menu order their sessions. The order sessions arrived in until a
    /// person picks another: it is the one where no row moves by itself.
    var sessionOrder: SessionOrder {
        SessionOrder(rawValue: values.sessionOrder) ?? .arrival
    }

    func setSessionOrder(_ order: SessionOrder) {
        apply(.sessionOrder(order.rawValue))
    }

    /// The blocks top to bottom, for `SessionOrder.blocks`: every block once, whatever the file
    /// holds.
    var sessionBlockOrder: [SessionBlock] {
        values.sessionBlockOrder.compactMap(SessionBlock.init(rawValue:))
    }

    func setSessionBlockOrder(_ blocks: [SessionBlock]) {
        apply(.sessionBlockOrder(blocks.map(\.rawValue)))
    }

    func setToggleShortcut(_ shortcut: WidgetShortcut?) {
        apply(.toggleShortcut(shortcut?.stored))
    }

    func setTranscriptPollInterval(_ interval: TimeInterval?) {
        apply(.transcriptPollInterval(interval))
    }

    func setLocksPosition(_ isLocked: Bool) {
        apply(.flag(key: Flag.locksPosition, isOn: isLocked))
    }

    func setLocksSize(_ isLocked: Bool) {
        apply(.flag(key: Flag.locksSize, isOn: isLocked))
    }

    func setClosedSessionRetention(_ retention: ClosedSessionRetention) {
        apply(.closedSessionRetention(seconds: retention.seconds))
    }

    /// The folders a person added beside each agent's default one, as paths, in the order they
    /// were added. What they mean — and which of them count — is `AgentFolders`'s to say.
    var extraAgentFolders: [AgentSource: [String]] {
        let values = values
        return [.claude: values.claudeFolders, .codex: values.codexFolders]
    }

    func setExtraFolders(_ paths: [String], for source: AgentSource) {
        apply(.extraFolders(source: source.rawValue, paths: paths))
    }
}

extension WidgetSettingsCore.Values {
    /// A fresh file, for a core that answers nothing at all: what the core reads from an empty
    /// file, which a test holds it to. The update check stays on outside a development build, so
    /// that a broken copy can still be updated by a fixed one.
    static func unanswered(isDevelopmentBuild: Bool) -> Self {
        Self(
            locksPosition: false, locksSize: false,
            closedSessionRetention: WidgetSettingsStore.defaultClosedSessionRetention,
            transcriptPollInterval: WidgetSettingsStore.defaultTranscriptPollInterval,
            scale: Double(WidgetSettingsStore.defaultScale), toggleShortcut: nil,
            menuBarIconStyle: MenuBarIconStyle.sphere.rawValue, showsWidget: true, showsFullScreenDot: false,
            waitingBeaconScope: WaitingBeaconScope.fullScreenOnly.rawValue, showsHeadlessRuns: false,
            menuBarIconAttentions: SessionAttention.counted.map(\.rawValue), showsUsageLimitsInMenu: false,
            showsMachineResourcesInMenu: false, listsSessionsInMenu: true,
            menuSessionAttentions: SessionAttention.counted.filter(
                WidgetSettingsStore.defaultMenuSessionAttentions.contains
            )
            .map(\.rawValue),
            menuSessionsBeforeScrolling: WidgetSettingsStore.defaultMenuSessionsBeforeScrolling,
            sessionOrder: SessionOrder.arrival.rawValue, sessionBlockOrder: SessionBlock.defaultOrder.map(\.rawValue),
            claudeFolders: [], codexFolders: [], watchesResources: false, showsResourcesInMenu: true,
            showsResourcesInCard: true, checksForUpdatesOnLaunch: !isDevelopmentBuild)
    }
}
