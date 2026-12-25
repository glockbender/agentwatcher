import AgentWatchCore
import AgentWatchCoreBridge
import AppKit

enum HUDPlacement {
    /// Where the widget opens: the place it was left, kept on the screen it stands on, or the
    /// upper-right corner of the primary screen. `nil` when the core gave no answer, and the
    /// widget stays where it is.
    static func origin(
        savedOrigin: NSPoint?,
        size: NSSize,
        visibleFrames: [NSRect],
        primaryVisibleFrame: NSRect,
        margin: CGFloat
    ) -> NSPoint? {
        WindowCore.origin(
            savedOrigin: savedOrigin, size: size, visibleFrames: visibleFrames,
            primaryVisibleFrame: primaryVisibleFrame, margin: margin)
    }

    /// The middle of a screen, where a widget that has been lost is easiest to find again.
    ///
    /// Deliberately not the upper-right corner a first launch uses. That corner is about
    /// staying out of the way of whatever is on screen; a reset is about the opposite — being
    /// impossible to miss — so the two answers differ on purpose.
    ///
    /// A widget larger than the screen it is centred on would hang off both edges at once.
    /// It is pinned to the near edge instead, so at least its leading corner is reachable.
    ///
    /// `nil` when the core gave no answer, and the widget stays where it is.
    static func centeredOrigin(for size: NSSize, in visibleFrame: NSRect) -> NSPoint? {
        WindowCore.centeredOrigin(for: size, in: visibleFrame)
    }
}

/// Remembers where and how large the widget was left, and whether the size is its own choice. Which
/// keys say so and what an older file without one of them means is the core's (`widget_frame`).
///
/// Following the session count is a setting with a value, not a missing size: the file is meant to
/// describe the widget completely, and a person reading it sees both the size and whether it is in
/// force.
final class HUDFrameStore: PreferenceDefaults {
    private let preferences: PreferenceFile
    /// What the file says, kept until the file or the floor changes: the widget asks on every
    /// refresh.
    private var cached: (revision: Int, frame: WidgetSettingsCore.Frame)?

    /// The floor in force, which the scale moves: the empty state needs less room at half
    /// size and more at double, and `WidgetStyle.minimumWindowSize` is where that is decided.
    ///
    /// Kept here as well as on the window because both clamp, and they have to agree: a widget
    /// dragged to 150 points at half size is legal for the window, and a larger floor here made it
    /// spring back to a size nobody chose on the next launch.
    var minimumSize: NSSize {
        didSet { cached = nil }
    }

    /// The size and whether it is in force. The origin is not here: where the widget goes
    /// depends on the screen, so there is no answer to write until it has actually been put
    /// somewhere — the controller writes it at the first placement.
    var defaultValues: [String: JSONValue] {
        WidgetSettingsCore.frameDefaults(settings: preferences.allValues) ?? [:]
    }

    @MainActor
    init(preferences: PreferenceFile, minimumSize: NSSize = WidgetStyle(scale: 1).minimumWindowSize) {
        self.preferences = preferences
        self.minimumSize = minimumSize
    }

    var savedOrigin: NSPoint? {
        frame.origin.map { NSPoint(x: $0.x, y: $0.y) }
    }

    var size: NSSize {
        NSSize(width: frame.size.width, height: frame.size.height)
    }

    /// Whether the height follows the number of sessions. Off the moment a size is chosen by
    /// hand, because a new session must not resize a window someone has just placed.
    var sizeFollowsSessions: Bool { frame.sizeFollowsSessions }

    /// Not over a place a person has just edited in the file: the widget moves when a session comes
    /// or goes, and is about to go where the file says.
    func save(_ origin: NSPoint) {
        preferences.lookAgain()
        guard preferences.editedByHand.isDisjoint(with: Self.placeKeys) else { return }
        write(.origin(x: origin.x, y: origin.y))
    }

    /// A size chosen by hand, which also ends the following: a caller that saved a size without
    /// ending it would have the next refresh undo the drag.
    ///
    /// Not over an edited size, as with the place.
    func save(_ size: NSSize) {
        preferences.lookAgain()
        guard preferences.editedByHand.isDisjoint(with: Self.sizeKeys) else { return }
        write(.size(form(size), minimum: form(minimumSize)))
    }

    /// Returns the widget to sizing itself from the session count, and the size to the one a
    /// fresh install has.
    func resetSize() {
        write(.reset)
    }

    static let placeKeys = Set((WidgetSettingsCore.writes(.origin(x: 0, y: 0)) ?? [:]).keys)
    static let sizeKeys = Set((WidgetSettingsCore.writes(.reset) ?? [:]).keys)

    /// The file's frame, and a fresh file's when the core refuses this one.
    private var frame: WidgetSettingsCore.Frame {
        if let cached, cached.revision == preferences.revision { return cached.frame }
        let frame =
            WidgetSettingsCore.frame(settings: preferences.allValues, minimum: form(minimumSize))
            ?? WidgetSettingsCore.freshFrame(minimum: form(minimumSize))
        cached = (preferences.revision, frame)
        return frame
    }

    private func write(_ change: WidgetSettingsCore.FrameChange) {
        WidgetSettingsCore.writes(change).map(preferences.replace)
    }

    private func form(_ size: NSSize) -> WidgetSettingsCore.Frame.Size {
        WidgetSettingsCore.Frame.Size(width: size.width, height: size.height)
    }
}
