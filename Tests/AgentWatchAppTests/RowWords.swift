import AgentWatchCore
import AgentWatchCoreBridge
import Foundation

@testable import AgentWatchApp

// One word of a row or a card at a time, for the tests that check the words one by one. The app
// asks for a whole list or a whole card at once.

/// The number beside a counter's symbol, or none when the number can only ever be one.
func counterText(for kind: ActivityKind, count: Int) -> String? {
    RowCore.counterTexts([(kind: kind.rawValue, count: count)])?.first ?? nil
}

/// What the session is waiting on, as one line.
func activitiesText(for snapshot: SessionSnapshot) -> String {
    RowCore.session(snapshot)?.activities ?? ""
}

/// What the last turn left running, as one line.
func backgroundWorkText(for snapshot: SessionSnapshot) -> String {
    RowCore.session(snapshot)?.backgroundWork ?? ""
}

/// How much of the context window the session has used.
func widgetContextText(
    for snapshot: SessionSnapshot,
    style: RowLayout.ContextStyle
) -> String? {
    RowLayout.standard.changing(contextStyle: style).words(of: snapshot).context
}

/// What a row calls the session; `marked` ends a stand-in for a name in its mark.
func rowName(for snapshot: SessionSnapshot, layout: RowLayout, marked: Bool = true) -> String? {
    let texts = layout.words(of: snapshot)
    return marked ? texts.parts[RowPart.name.rawValue] : texts.unmarkedName
}

/// What one text part of a row says.
func rowPartText(_ part: RowPart, for snapshot: SessionSnapshot, layout: RowLayout) -> String? {
    layout.words(of: snapshot).parts[part.rawValue]
}

/// The first line of the card when the session has no name to put there.
func noNameText(for snapshot: SessionSnapshot) -> String {
    RowCore.session(snapshot)?.noName ?? ""
}

/// Whose thread a row is, when it is not a person's.
func threadText(for snapshot: SessionSnapshot) -> String? {
    RowCore.session(snapshot)?.thread
}

/// One account's line of limits.
func widgetUsageText(
    for limits: AgentUsageLimits,
    timeZone: TimeZone = .current,
    locale: Locale = .current,
    compactAt: Date? = nil
) -> String {
    widgetUsageTexts(for: [limits], timeZone: timeZone, locale: locale, compactAt: compactAt)[0]
}

/// The line a card adds for a fault, told from the same card without it.
func monitoringFaultText(for fault: MonitoringFault) -> String {
    var session = SessionSnapshot(id: "claude:1", source: .claude, arrivalIndex: 0, lastObservedAt: .distantPast)
    let now = session.lastObservedAt
    let calm = Set(hoverCardText(for: session, now: now, layout: .standard).components(separatedBy: "\n"))
    session.monitoringFault = fault
    return hoverCardText(for: session, now: now, layout: .standard).components(separatedBy: "\n")
        .filter { !calm.contains($0) }.joined(separator: "\n")
}

extension RowLayout {
    /// What one session's row says under this template, at the moment the session last spoke.
    fileprivate func words(of snapshot: SessionSnapshot) -> RowCore.Row {
        rows(of: [snapshot], now: snapshot.lastObservedAt, watchesResources: false)[0]
    }
}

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
