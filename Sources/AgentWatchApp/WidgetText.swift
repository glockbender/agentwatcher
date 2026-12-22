import AgentWatchCore
import AgentWatchCoreBridge
import AppKit

// The words of a row — each part's text, the counters, the context, the timer, a session's name
// and its work — are kept by the Rust core (`widget_text`) and asked through `RowCore`; the
// functions here say what each answers and why. A row asks for a whole list at once
// (`RowLayout.rows(of:now:watchesResources:)`), and the hover card and the line of limits are
// written whole by the core (`CardCore`). These answer for one session: `compactElapsed` for the
// row's timer, and the rest for the tests that check the words against what the Swift app printed
// (`Fixtures/WidgetText`).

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

/// The number beside a counter's symbol, or none when the number can only ever be one.
///
/// A session compacts one context at a time and consults one advisor at a time, so a `1`
/// there is a digit that never varies — it takes room in every row and answers nothing.
func counterText(for kind: ActivityKind, count: Int) -> String? {
    RowCore.counterTexts([(kind: kind.rawValue, count: count)])?.first ?? nil
}

/// What the session is waiting on, as one line: `waiting on 1 subagent · 2 shell commands`.
///
/// "Waiting on", not "running", and said once rather than before every count. What is listed
/// is a call the agent has issued and not had a result for. A command sent to the background
/// returns its result at once and keeps running afterwards, so it is not here — calling the
/// number "running" made the widget look wrong to anyone who could see three background
/// shells and a count of one.
///
/// Background work is left out here and given a line of its own below. Found by drawing the
/// card: it read `waiting on 1 background task` and `still running in the background: 1 shell
/// command`, one after the other — the same work twice, and the first line saying the
/// opposite of what was true of a turn that had ended. The row's counter still shows it;
/// the card is where the two can be told apart in words.
func activitiesText(for snapshot: SessionSnapshot) -> String {
    RowCore.session(snapshot)?.activities ?? ""
}

/// What the last turn left running, as one line: `still running in the background: 1 shell
/// command · 1 monitor`.
///
/// The row beside it has room for a number and a symbol; this is where that number is given
/// its meaning. Said in the session's own terms — the kinds Claude Code listed — because the
/// difference between a command and a monitor is the difference between "it will finish" and
/// "it is watching for something".
///
/// "Still running", not "waiting on": the turn is not waiting for any of this. It ended, and
/// this work carried on past it.
func backgroundWorkText(for snapshot: SessionSnapshot) -> String {
    RowCore.session(snapshot)?.backgroundWork ?? ""
}

/// How much of the context window the session has used, when the provider reported it.
///
/// The phase is not here: it is the lamp, because `⚙ working` and `✓ completed` spent a
/// fixed slice of every row on a fact a coloured dot states faster. Neither is staleness —
/// the row's timer already shows how long the session has been quiet, in less space than
/// `⚠ no fresh activity` took. The source and the client are not here either: they are
/// images placed before this text.
/// - Parameter style: which of the two numbers to draw. The share alone is what every row
///   drew before the template existed, and it is what a fresh template asks for, for the
///   reason above. The other two are offered because the argument against the count is about
///   the room it takes in a row somebody else laid out — and this is the row they laid out
///   themselves. No default here, for the reason `hoverCardText` gives: a caller that forgot
///   it would quietly draw the share in a row that asked for the count.
func widgetContextText(
    for snapshot: SessionSnapshot,
    style: RowLayout.ContextStyle
) -> String? {
    RowLayout.standard.changing(contextStyle: style).words(of: snapshot).context
}

extension RowLayout {
    /// What one session's row says under this template, for a caller that wants the words
    /// alone: the decisions in the answer are the ones at the moment the session last spoke.
    fileprivate func words(of snapshot: SessionSnapshot) -> RowCore.Row {
        rows(of: [snapshot], now: snapshot.lastObservedAt, watchesResources: false)[0]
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

/// What a monitoring fault means, in a sentence.
///
/// Says what is not known rather than naming the mechanism that failed. "No transcript
/// found" is something a person can act on — the session moved, or the agent changed where
/// it writes; `transcriptNotFound` is a symbol from the source code.
func monitoringFaultText(for fault: MonitoringFault) -> String {
    switch fault {
    case .transcriptNotFound:
        "No transcript found for this session — endings hooks miss will not show"
    case .transcriptUnreadable:
        "This session's transcript could not be read"
    case .transcriptResynchronized:
        "Skipped ahead in the transcript — some endings were missed"
    case .unexplainedSilence:
        "Says it is working, nothing is running, and nothing has been heard"
    }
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

/// What a row calls the session it shows.
///
/// The agent's own name for it, wherever the agent has given one, and the directory it is
/// working in wherever it has not. A row with neither is a lamp and a clock, which says less
/// than nothing.
///
/// The directory is marked as the stand-in it is. A bare project name sits in the same place
/// and the same type as a real one and reads as a name the agent chose, so a person looking
/// down the list cannot tell which rows are still waiting to be named — and two sessions in
/// one repository become two rows with the same name and no way to tell them apart.
///
/// Every row falls back, not only one built from a live process: a session started and left
/// at its prompt has a hook, a project and a process number, and no name until the person
/// asks it something — which may be never. Observed sitting in the widget as an empty row
/// for minutes.
///
/// The card does not do the same: a card has room for a line naming the project, and a name
/// line repeating it would say the same word twice.
///
/// All of the above describes `NameStyle.fallback`, which is what every row does unless it is
/// told otherwise. `NameStyle.title` turns the stand-in off and accepts the empty row it
/// brings back: the control says `Name only`, and a person who wants the project in the row
/// has a part for it. See ADR-0011.
///
/// - Parameter marked: whether the stand-in ends in its mark, `ⓘ`. Off for what VoiceOver
///   reads, which would otherwise spell out the glyph.
func rowName(for snapshot: SessionSnapshot, layout: RowLayout, marked: Bool = true) -> String? {
    let texts = layout.words(of: snapshot)
    return marked ? texts.parts[RowPart.name.rawValue] : texts.unmarkedName
}

/// What one text part of a row says, or nothing when the session has nothing to say there.
///
/// One place for all of them, so a part that draws nothing and a part left out of the
/// template cannot be told apart by accident: both are `nil`, and the row skips both.
///
/// Every string here already had a reader — the hover card — and this is deliberately the
/// same wording. A row and its card disagreeing about the branch would make one of them
/// wrong, and there is no way for a reader to tell which.
func rowPartText(_ part: RowPart, for snapshot: SessionSnapshot, layout: RowLayout) -> String? {
    layout.words(of: snapshot).parts[part.rawValue]
}

/// Stands where a name would be, and is not one. In brackets because nothing an agent
/// writes arrives in brackets, so the row needs no second reading.
let noNameYet = "[still no name]"

/// The first line of the card when the session has no name to put there.
///
/// Claude's rule is Claude Code's own and moves when it does: a name is asked of a model only
/// after a prompt of at least ten characters, and a shorter one waits for the next.
/// Measured on Claude Code 2.1.284; the rows in `docs/measurements.md` are what gets
/// re-checked when Claude Code updates. Codex has no rule anybody here has found, so its line
/// claims none.
func noNameText(for snapshot: SessionSnapshot) -> String {
    RowCore.session(snapshot)?.noName ?? noNameYet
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

/// Whose thread a row is, when it is not a person's.
///
/// Silent for a person's own thread, which is what a row is unless something says otherwise,
/// and silent for Claude, which never says: a Claude subagent's work counts as its parent's
/// and never becomes a row of its own. Saying "user thread" on every other row would spend a
/// line on the absence of news.
func threadText(for snapshot: SessionSnapshot) -> String? {
    RowCore.session(snapshot)?.thread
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

/// The line under the divider: an account's windows, when they start again, and when the
/// figures were taken.
///
/// Times are written out, never counted down: the list is rebuilt whenever this text changes,
/// and "12m ago" would change it on every sweep. So the reset is "till 22:30", a reset more
/// than a day after the figure was taken is its weekday, and the figure's own age is the time
/// it was taken, "as of 14:05" — old figures are the honest cost of not asking the server
/// often (ADR-0026), and the reader needs to see that they are old.
func widgetUsageText(
    for limits: AgentUsageLimits,
    timeZone: TimeZone = .current,
    locale: Locale = .current,
    compactAt: Date? = nil
) -> String {
    widgetUsageTexts(for: [limits], timeZone: timeZone, locale: locale, compactAt: compactAt)[0]
}

/// When an account's line in the short form next says something else with no new figure: a window
/// starts again, or its figure is as old as the window is long. The words are the core's
/// (`usage_text`); this only says when to ask for them again.
func shortUsageChange(of limits: AgentUsageLimits, after now: Date) -> Date? {
    [(limits.fiveHour, 5 * 3_600), (limits.sevenDay, 7 * 86_400)]
        .compactMap { window, length -> Date? in
            guard let window else {
                return nil
            }
            // A reset that is not after the figure says nothing about the window now.
            let reset = window.resetsAt.flatMap { $0 > limits.observedAt ? $0 : nil }
            return reset ?? limits.observedAt + TimeInterval(length)
        }
        .filter { $0 > now }
        .min()
}

/// `widgetUsageText` of each account, in the order given, in one question to the core
/// (`usage_text`). The core decides every word and which clock each reset gets; the clocks
/// are written here, in the person's language and time zone.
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

/// How the settings window talks about one part of a row, as this app wrote it before the core
/// did (`SettingsWords`).
///
/// Every switch here is exhaustive, so a part cannot be added without being named and without
/// saying when it appears — which is the question the window exists to answer for somebody
/// placing a part they have never seen in a row.
extension RowPart {
    var unansweredSettingsName: String {
        switch self {
        case .timer: "Elapsed"
        case .lamp: "Lamp"
        case .agent: "Agent"
        case .fault: "Problem"
        case .name: "Name"
        case .project: "Project"
        case .branch: "Branch"
        case .model: "Model"
        case .host: "Runs in"
        case .thread: "Thread"
        case .counters: "Counters"
        case .context: "Context"
        case .resources: "Memory & CPU"
        case .gap: "Gap"
        }
    }

    /// When a row has anything to draw here.
    ///
    /// Some parts are in every row and some are in almost none, and the name alone does not
    /// say which. Without this the fault marker is the trap: placed from a sample row it
    /// looks like an ordinary part, and then never appears again.
    var unansweredAppearsWhen: String {
        switch self {
        case .timer, .lamp, .agent:
            "In every row."
        case .gap:
            """
            In every row. Everything after it sits at the right edge, and a row has exactly \
            one.
            """
        case .fault:
            """
            Only when this app has lost track of the session — rare, and the mark that says \
            the row may be out of date.
            """
        case .name:
            """
            Whenever the agent has named the session. Until it does, the row falls back to \
            the project, unless you choose Name only.
            """
        case .project:
            "Whenever the session is working in a directory."
        case .branch:
            "Only in a git repository."
        case .model:
            "Once the session's transcript names the model."
        case .host:
            """
            Once the session says where it runs — a terminal, the desktop app, or the \
            background.
            """
        case .thread:
            "Only a Codex subagent or a review thread. A person's own session says nothing here."
        case .counters:
            "Only while the session has work to count."
        case .context:
            "Only when the agent reports how much of its context is used."
        case .resources:
            """
            Only while Agent Watch watches what agents use (Resources), and only while the \
            session's process runs. Counts the agent and everything it started.
            """
        }
    }

    /// The same answer in a few words, for the column beside the checkbox.
    ///
    /// Two lengths rather than one, and found by drawing the window: given the sentence, the
    /// column squeezed it to `Ir` and `C` — a column whose whole job is to warn that a part
    /// is rare, saying nothing at all. The sentence stays, one hover away.
    var unansweredAppearsWhenBriefly: String {
        switch self {
        case .timer, .lamp, .agent, .gap: "always"
        case .fault: "only with a problem"
        case .name: "once it is named"
        case .project: "almost always"
        case .branch: "only in a git repo"
        case .model: "once it is known"
        case .host: "almost always"
        case .thread: "only a subagent"
        case .counters: "only while at work"
        case .context: "when reported"
        case .resources: "while its process runs"
        }
    }

    /// What this part can be asked to show, and what each choice is called. Empty where there
    /// is nothing to choose — the counter block is the exception with a list of its own, in
    /// `ActivityKind.settingsName`.
    var unansweredVariantTitles: [String] {
        switch self {
        case .name: ["Name, else project", "Name only"]
        case .model: ["Name", "Name · effort"]
        case .context: ["Percent", "Tokens", "Percent · tokens"]
        case .resources: ["Memory", "CPU", "Memory · CPU"]
        case .timer, .lamp, .agent, .fault, .project, .branch, .host, .thread, .counters, .gap: []
        }
    }
}

/// How the settings window names one kind of work the counter block counts.
///
/// The same nouns the hover card uses, in the plural and without a number: a person choosing
/// what to count is choosing a kind, not looking at one session. Two spellings of one kind —
/// `tool calls` here and `tool call` there — would read as two different things counted.
extension ActivityKind {
    var unansweredSettingsName: String {
        switch self {
        case .shell: "Shell commands"
        case .subagent: "Subagents"
        case .backgroundTask: "Background tasks"
        case .compaction: "Compacting context"
        case .advisor: "Asking the advisor"
        case .elicitation: "MCP server questions"
        case .tool: "Tool calls"
        }
    }
}
