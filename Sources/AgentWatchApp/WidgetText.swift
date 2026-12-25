import AgentWatchCore
import AgentWatchCoreBridge
import AppKit

// The words of a row — each part's text, the counters, the context, the timer, a session's name
// and its work — are kept by the Rust core (`widget_text`) and asked through `RowCore`: a whole
// list at once by `RowLayout.rows(of:now:watchesResources:)`. The hover card and the line of
// limits are written whole by the core (`CardCore`).

/// Everything known about a session, as the lines of its hover card.
///
/// One card for the whole row replaced a tooltip on each picture. A row is a handful of
/// small targets, and hunting them one at a time to assemble a picture of one session is
/// more work than reading six lines once.
///
/// A line the session cannot answer is left out rather than printed empty.
func hoverCardText(
    for snapshot: SessionSnapshot,
    now: Date,
    /// No default: this is the person's template, and a caller that forgot it would quietly
    /// show a card built from the app's own — naming a session whose rows have stopped
    /// naming it, which is the one thing this argument exists to prevent.
    layout: RowLayout,
    /// Optional, and `nil` is not `.nowhere`: one means nobody asked whether the session can
    /// be reached, the other means somebody asked and the answer was no. Only the second is
    /// worth a line.
    reach: SessionReach? = nil,
    /// `nil` says nothing: watching is off, the card is not to show it, or the session has no
    /// process to measure (`WidgetResources.card(for:)`).
    resources: CardResources? = nil
) -> String {
    // The core writes every line (`hover_card_text`): the name, what the session is, its model
    // and place, its age and work, memory, the fault, where a click leads and the `×`. Only the
    // command that ends an agent by hand is this system's to spell, and it goes in with the reach.
    CardCore.hoverCard(
        of: snapshot, template: layout.spelling, now: now, reach: reach.map(CardCore.Reach.init),
        resources: resources)
        // A session the core cannot read still gets a card that says which it is — by its
        // title only where the person's template still names sessions.
        ?? (layout.shows(.name) ? snapshot.title?.nonEmpty : nil) ?? snapshot.id
}

extension CardCore.Reach {
    init(_ reach: SessionReach) {
        switch reach {
        case .anApplication: self = .anApplication
        case .nowhere: self = .nowhere
        case let .closedTerminal(ending): self = .closedTerminal(ending.map(CardCore.Ending.init))
        case let .headlessRun(ending): self = .headlessRun(ending.map(CardCore.Ending.init))
        }
    }
}

extension CardCore.Ending {
    /// The ending with the command that does the same from a terminal: the card cannot be
    /// selected, so a command a person wants to run somewhere else has to be readable.
    init(_ ending: AgentEnding) {
        switch ending {
        case let .discardOutput(devicePath):
            self.init(
                way: .discardOutput(devicePath: devicePath),
                byHand: ClosedTerminal.releaseCommand(devicePath: devicePath))
        case let .hangUp(processIDs):
            self.init(
                way: .hangUp(processIDs: processIDs), byHand: ClosedTerminal.hangUpCommand(processIDs: processIDs))
        case let .terminate(processID):
            self.init(
                way: .terminate(processID: processID), byHand: HeadlessRun.terminateCommand(processID: processID))
        }
    }
}

/// Time since the session's last event, in three characters: a number and its unit.
///
/// The unit changes rather than the width, so the column never moves: seconds up to a
/// minute, then minutes up to an hour, then hours, then days. A clock that ran backwards —
/// a correction from a time server, typically — reads as `0s` rather than as a negative age.
func compactElapsed(_ interval: TimeInterval) -> String {
    RowCore.elapsed([interval])?.first ?? ""
}

// No actor: nothing here touches AppKit. It was `@MainActor` only because everything in this
// file was, which put three string functions on the main actor and every test around them
// with it. `AgentIcons.swift` already carries the one-word fix (`nonisolated static func`).

/// The line under the divider for each account, in the order given: its windows, when they start
/// again, and when the figures were taken. One question to the core (`usage_text`), which decides
/// every word and which clock each reset gets; the clocks are written here, in the person's
/// language and time zone.
func widgetUsageTexts(
    for limits: [AgentUsageLimits],
    timeZone: TimeZone = .current,
    locale: Locale = .current,
    compactAt: Date? = nil
) -> [String] {
    let clocks = ClockFormatters(timeZone: timeZone, locale: locale)
    let answer = CardCore.usageLines(limits, compactAt: compactAt)
    let lines = answer?.count == limits.count ? answer : nil
    return limits.indices.map { index in
        guard let pieces = lines?[index] else {
            // The account alone, as the line says when it has no figures: limits the core cannot
            // read are not limits anyone can act on.
            return limits[index].source.shortName
        }
        return clocks.text(of: pieces)
    }
}

/// The menu's line for every account's limits and its tooltip; `nil` when there is none.
func menuUsageLine(for limits: [AgentUsageLimits], now: Date) -> (title: String, tooltip: String)? {
    CardCore.menuUsageLine(limits, now: now).map { line in
        let clocks = ClockFormatters(timeZone: .current, locale: .current)
        return (clocks.text(of: line.title), clocks.text(of: line.tooltip))
    }
}

/// The clocks the core leaves in a line, written in the person's language and time zone.
private struct ClockFormatters {
    private let timeOfDay: DateFormatter
    private let weekday: DateFormatter

    init(timeZone: TimeZone, locale: Locale) {
        func formatter(_ template: String) -> DateFormatter {
            let formatter = DateFormatter()
            formatter.locale = locale
            formatter.timeZone = timeZone
            formatter.setLocalizedDateFormatFromTemplate(template)
            return formatter
        }
        timeOfDay = formatter("jmm")
        weekday = formatter("EEE")
    }

    func text(of pieces: [CardCore.Piece]) -> String {
        pieces.map { piece in
            switch piece {
            case let .text(text): text
            case let .clock(at, .timeOfDay): timeOfDay.string(from: at)
            case let .clock(at, .weekday): weekday.string(from: at)
            }
        }
        .joined()
    }
}

extension String {
    /// The string, unless it is blank. Lets an optional name and an empty one be one case.
    var nonEmpty: String? {
        isEmpty ? nil : self
    }
}
