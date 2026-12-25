import AgentWatchCore
import AgentWatchCoreBridge

/// One session as the status menu lists it.
struct MenuSessionLine: Equatable {
    /// What the click looks up at the moment it is made. The snapshot itself is not kept: a
    /// click is answered from the session as it is then, the rule the widget's rows follow.
    let sessionID: String
    let attention: SessionAttention
    /// Kept for the mark, which a theme may draw as the session's own lamp.
    let phase: SessionPhase
    let title: String
    /// `false` only when a click could do nothing at all — and the title then says why.
    let isEnabled: Bool
    /// A broken session whose click asks whether to end its agent, which the menu asks in
    /// place of its lines.
    var leadsToQuestion = false
}

/// The sessions the menu lists, and what each line says, in the order they are handed over.
///
/// The caller hands them in the widget's order, from the one `SessionOrderBook` both share: a
/// person who knows where a row sits in the widget finds its line in the same place. The
/// core never lists a closed session, whatever the setting names (ADR-0002).
///
/// `reach` is asked only about a session whose terminal was closed and about a headless run:
/// their lines read differently for the answer, and asking about the others walks the process
/// tree — once per line, every time the menu opens, would be a cost with nothing to show for it.
func menuSessionLines(
    for sessions: [SessionSnapshot],
    listing attentions: Set<SessionAttention>,
    reach: (SessionSnapshot) -> SessionReach
) -> [MenuSessionLine] {
    // The core writes every line (`menu_session_lines`) and asks only about the sessions whose
    // line reads whether the agent can be ended. A headless run is ended as a run, a closed
    // terminal by its terminal: the reach has to be the one its line names.
    let lines = MenuCore.sessionLines(of: sessions, listing: attentions) { snapshot in
        switch (snapshot.facts.hostKind == .headless, reach(snapshot)) {
        case (true, .headlessRun(.some)), (false, .closedTerminal(.some)): true
        default: false
        }
    }
    guard let lines else {
        // The sessions as they were handed over, each on a line a click can use: for a person who
        // keeps the widget hidden the menu is the only way to them.
        return sessions.map {
            MenuSessionLine(
                sessionID: $0.id, attention: $0.attention, phase: $0.phase, title: $0.title?.nonEmpty ?? $0.id,
                isEnabled: true)
        }
    }
    return lines.map {
        MenuSessionLine(
            sessionID: $0.sessionID, attention: $0.attention, phase: $0.phase, title: $0.title,
            isEnabled: $0.isEnabled, leadsToQuestion: $0.leadsToQuestion)
    }
}
