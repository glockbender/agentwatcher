import Foundation

/// What to do with the hover card, given what just happened to the pointer or to the list.
public enum HoverCardAction: Equatable, Sendable {
    /// Nothing — by far the commonest answer, and the one that keeps a card alive while the
    /// list is rebuilt underneath it.
    case none
    /// Start the countdown. Nothing is shown until it finishes.
    case arm(sessionID: String)
    /// Put the card in front of this session's row, now.
    case present(sessionID: String)
    /// The pointer is still on this session, but the row it was on has been replaced: put the
    /// row's highlight back, and restate whatever the card is showing.
    case reattach(sessionID: String)
    /// Put the card away and stop waiting.
    case dismiss
}

/// When the hover card appears, stays and closes, by the core (`widget_card::HoverCardState`). Its
/// whole state is the session the pointer is on, which goes with each question.
public struct HoverCardState: Equatable, Sendable {
    /// The session the pointer is on, or `nil` when it is on none.
    public private(set) var hoveredSessionID: String?

    public init() {}

    public mutating func pointerEntered(sessionID: String) -> HoverCardAction {
        step(Event(kind: "pointerEntered", sessionId: sessionID))
    }

    /// Reported by a row, which may already have been replaced behind the pointer.
    public mutating func pointerLeft(sessionID: String) -> HoverCardAction {
        step(Event(kind: "pointerLeft", sessionId: sessionID))
    }

    /// Reported by the widget itself, which is the one view that cannot miss the pointer
    /// leaving: a row replaced under a resting pointer never gets to report anything.
    public mutating func pointerLeftWidget() -> HoverCardAction {
        step(Event(kind: "pointerLeftWidget"))
    }

    /// The countdown that `arm` started has finished. The pointer may have left, or moved to
    /// another row, in the meantime.
    public mutating func countdownFinished(for sessionID: String) -> HoverCardAction {
        step(Event(kind: "countdownFinished", sessionId: sessionID))
    }

    /// The list has been rebuilt, which happens on every event.
    public mutating func sessionsChanged(to liveSessionIDs: some Collection<String>) -> HoverCardAction {
        step(Event(kind: "sessionsChanged", live: Array(liveSessionIDs)))
    }

    /// Without the core's answer the card and the pointer stay as they were.
    private mutating func step(_ event: Event) -> HoverCardAction {
        guard let answer = RustCore.ask(Question(hovered: hoveredSessionID, event: event), answering: Answer.self)
        else { return .none }
        hoveredSessionID = answer.hovered
        return switch (answer.action, answer.sessionID) {
        case (.arm, let session?): .arm(sessionID: session)
        case (.present, let session?): .present(sessionID: session)
        case (.reattach, let session?): .reattach(sessionID: session)
        case (.dismiss, _): .dismiss
        case (.none, _), (_, nil): .none
        }
    }

    private struct Event: Encodable {
        let kind: String
        var sessionId: String?
        var live: [String]?
    }

    private struct Question: Encodable {
        let op = "hoverCardStep"
        let hovered: String?
        let event: Event
    }

    private struct Answer: Decodable {
        enum Action: String, Decodable {
            case none, arm, present, reattach, dismiss
        }
        let action: Action
        let sessionID: String?
        let hovered: String?
    }
}
