import AgentWatchCore
import AgentWatchCoreBridge
import AppKit

// The words of a row — each part's text, the counters, the context, the timer, a session's name
// and its work — are kept by the Rust core (`widget_text`) and asked through `RowCore`: a whole
// list at once by `RowLayout.rows(of:now:watchesResources:)`. The hover card and the line of
// limits are written whole by the core (`CardCore`).

/// The activity counters a row shows, in a fixed order so they never swap places between
/// two refreshes.
///
/// Returned as counts rather than as one string: each counter carries its own symbol, and
/// a single label could explain none of them.
func activityCounts(for snapshot: SessionSnapshot) -> [(kind: ActivityKind, count: Int)] {
    (RowCore.session(snapshot)?.activityCounts ?? []).compactMap { counted in
        ActivityKind(rawValue: counted.kind).map { (kind: $0, count: counted.count) }
    }
}

/// The interval a person picks, said the way it now works.
///
/// The number used to be a cadence — a read every N seconds, whatever was happening. Reads
/// follow hooks now, and N caps how often they may happen rather than setting when they do.
func transcriptIntervalTitle(interval: TimeInterval?) -> String {
    guard let interval else {
        return "Off"
    }
    return "At most every \(Int(interval)) seconds"
}

/// The user asked for failures to be visible rather than absorbed, and a setting that only
/// shows its interval cannot answer "is it working". This line does: off, idle, reading, or
/// reading with something to report.
func transcriptReadingSummary(interval: TimeInterval?, isReading: Bool, faultedSessionCount: Int) -> String {
    guard interval != nil else {
        // What it costs, not just that it is off. No hook reports a tool call finishing —
        // `PostToolUse` is not registered, because it charges a process launch per call — so
        // with the reading off the row keeps a finished call until the turn ends.
        return "Not reading — a finished call stays until the turn ends"
    }
    guard isReading else {
        // Not a fault. Nothing is working, so there is nothing a transcript could add — see
        // the core's `silence`.
        return "Nothing to read — no session is working"
    }
    guard faultedSessionCount > 0 else {
        return "Reading"
    }
    return "Reading · \(faultedSessionCount) session\(faultedSessionCount == 1 ? "" : "s") with a problem"
}

/// The same fault in three words, for the debug log where one line is one event.
func monitoringFaultSummary(for fault: MonitoringFault) -> String {
    switch fault {
    case .transcriptNotFound: "transcript not found"
    case .transcriptUnreadable: "transcript unreadable"
    case .transcriptResynchronized: "transcript re-synced"
    case .unexplainedSilence: "unexplained silence"
    }
}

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
    func formatter(_ template: String) -> DateFormatter {
        let formatter = DateFormatter()
        formatter.locale = locale
        formatter.timeZone = timeZone
        formatter.setLocalizedDateFormatFromTemplate(template)
        return formatter
    }
    let timeOfDay = formatter("jmm")
    let weekday = formatter("EEE")
    let answer = CardCore.usageLines(limits, compactAt: compactAt)
    let lines = answer?.count == limits.count ? answer : nil
    return limits.indices.map { index in
        guard let pieces = lines?[index] else {
            // The account alone, as the line says when it has no figures: limits the core cannot
            // read are not limits anyone can act on.
            return limits[index].source == .claude ? "Claude" : "Codex"
        }
        return pieces.map { piece in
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

/// How the settings window talks about a phase.
///
/// Two strings rather than one, and neither is the row's own wording: a row says
/// `approval needed`, `choice needed` or `input needed` depending on what the session is
/// waiting for, while the window configures the phase itself and has only one row for it. Both switches are
/// exhaustive, so a new phase cannot be added without being named and explained.
///
/// The explanations are the `Значение` column of the phase table in `docs/widget.md`,
/// «Лампочка фазы», in English. They are not written twice: if that table changes, so do these.
extension SessionPhase {
    /// The phase's own name, for a place that sets the phase up rather than showing a session.
    var settingsName: String {
        switch self {
        case .idle: "Idle"
        case .planning: "Planning"
        case .executing: "Working"
        case .waitingForChildren: "Waiting for subtasks"
        case .waitingForUser: "Waiting for you"
        case .completed: "Completed"
        case .rateLimited: "Limit reached"
        case .failed: "Failed"
        case .terminalClosed: "Terminal closed"
        case .disconnected: "No signal"
        case .sessionClosed: "Session closed"
        }
    }

    /// When the phase happens and what it means, for the lamp's row in the settings window.
    var explanation: String {
        switch self {
        case .idle:
            "The session has started and no turn has begun yet."
        case .planning:
            "The session is in plan mode: it is working out what to do rather than doing it."
        case .executing:
            "The main agent is running a turn."
        case .waitingForChildren:
            "The turn has finished, and a subagent it started is still running."
        case .waitingForUser:
            "The turn has stopped until you answer — a permission request, a choice, or an MCP server's question."
        case .completed:
            "The last turn finished, and the session is waiting for what you say next."
        case .rateLimited:
            "The provider stopped the turn at a usage or rate limit. The session is inactive until work resumes."
        case .failed:
            "A tool or the agent itself ended with an error."
        case .terminalClosed:
            "The terminal the session ran in was closed, and the agent did not exit. A click on the row asks whether to end it."
        case .disconnected:
            """
            Nothing has arrived for a long time and nothing can confirm what the session is \
            doing. Reversible: the next event brings the session back.
            """
        case .sessionClosed:
            """
            The end is confirmed: the session was ended, its process exited, or the \
            application it ran in quit.
            """
        }
    }
}
