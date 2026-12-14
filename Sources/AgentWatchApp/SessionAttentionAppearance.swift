import AgentWatchCore
import AgentWatchCoreBridge
import AppKit

/// How each attention state is shown, written once.
///
/// The four states used to be spelled out by each surface that showed them — the icon's cells,
/// the summary line — each with its own order and its own words, and nothing checked that
/// they agreed. Everything now walks `SessionAttention.counted` and asks here.
///
/// No `default` in any switch: a state added to `SessionAttention` does not compile until it
/// has a mark, and then every surface shows it. Its words are the core's: one the core does not
/// name stops the debug build and shows its name in the code.
extension SessionAttention {
    var symbolName: String {
        switch self {
        case .needsPerson: "exclamationmark.circle.fill"
        case .working: "play.circle.fill"
        case .done: "checkmark.circle.fill"
        case .quiet: "minus.circle.fill"
        // Shown nowhere today, since nothing lists a closed session (ADR-0002). A real mark
        // rather than an optional, so that no caller has to unwrap a case it never meets.
        case .closed: "xmark.circle.fill"
        }
    }

    /// The accent drawn behind the mark, from the theme in use.
    @MainActor var accent: NSColor {
        ThemeInUse.look.accent(for: self == .closed ? .quiet : self, phases: ThemeInUse.phases)
    }

    /// The state's name where a person chooses it, and what a screen reader says for its mark.
    /// The core's (`attention_name`), asked once: the names never change while the app runs.
    var name: String {
        Self.names[self] ?? rawValue
    }

    private static let names = MenuCore.attentionNames() ?? [:]
}
