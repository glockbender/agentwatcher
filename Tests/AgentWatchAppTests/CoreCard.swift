import AgentWatchCore
import Foundation

@testable import AgentWatchApp

/// The lines the hover card gains from `resources`, as the core writes them: the card over a
/// session a reading can hold, with them and without them.
func cardResourceLines(_ resources: CardResources) -> [String] {
    var session = SessionSnapshot(
        id: "claude:lines", source: .claude, arrivalIndex: 0,
        lastObservedAt: Date(timeIntervalSinceReferenceDate: 800_000_000))
    session.agentProcessID = 100
    let card = { (resources: CardResources?) in
        hoverCardText(for: session, now: session.lastObservedAt, layout: .standard, resources: resources)
            .components(separatedBy: "\n")
    }
    let with = card(resources)
    let without = card(nil)
    let start = zip(with, without).prefix { $0 == $1 }.count
    return Array(with[start..<(start + with.count - without.count)])
}

/// The card's line about the `×`, as the core writes it: its last line while the `×` waits.
func cardDismissHint(of snapshot: SessionSnapshot, now: Date) -> String? {
    guard case .notYet = coreDismissal(of: snapshot, now: now) else {
        return nil
    }
    return hoverCardText(for: snapshot, now: now, layout: .standard).components(separatedBy: "\n").last
}

/// Whether a reading can hold the session, as the core decides it: whether a row that draws
/// memory draws it for this session while watching is on.
func coreCanMeasure(_ snapshot: SessionSnapshot) -> Bool {
    RowLayout(parts: [.resources], flexible: nil)
        .rows(of: [snapshot], now: snapshot.lastObservedAt, watchesResources: true)[0].showsResources
}
