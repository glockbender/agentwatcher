import AgentWatchCore
import AgentWatchCoreBridge
import Foundation

/// The words of the Resources page, the Usage by profile page and the question before an agent
/// is ended, asked of the core (`PageWordsCore`). What never changes is asked once and kept. If
/// the core does not answer, a release build keeps the words this app wrote before
/// (`unanswered…`), and a debug build stops, as on any refusal of the bridge; `PageWordsRulesTests`
/// holds the two equal.
enum PageWordsRules {
    static let resources = PageWordsCore.resourcesWords() ?? unansweredResources

    static let usage = PageWordsCore.usageWords() ?? unansweredUsage

    // MARK: - Without the core

    static let unansweredResources = PageWordsCore.ResourcesWords(
        watchSwitch: "Watch what agents use",
        watchNote: "Every 5 seconds while a session is open, Agent Watch reads the memory and processor time of "
            + "each agent and of everything it started: MCP servers, commands, and what they left running.",
        showHeader: "Show",
        menuSwitch: "Beside the menu's summary",
        cardSwitch: "In a widget row's card",
        showNoteOn: "A row shows its own figures as a part: add Memory & CPU in Rows.",
        showNoteOff: "Turn on watching above to show the figures.",
        machineHeader: "This Mac now",
        machineNote: "Memory is what Activity Monitor shows for each process, and the parts can add up to more than "
            + "is in use when memory is compressed or swapped. CPU counts one busy core as 100%, as "
            + "Activity Monitor does.",
        titles: [
            "Memory in use", "CPU", "Agents", "Claude and ChatGPT apps", "Agent Watch", "Left by closed sessions",
            "Everything else",
        ])

    static let unansweredUsage = PageWordsCore.UsageWords(
        title: "Usage by profile",
        refresh: "Refresh",
        profileNote: "Each profile is a local agent folder. Its last reading may belong to a previous sign-in.",
        fiveHours: "5 hours",
        sevenDays: "7 days",
        renewalUnknown: "Renewal unknown",
        codexNotes: [
            "transcriptsOff": "Transcript reading is off in General settings.",
            "reading": "Reading this profile’s transcripts…",
            "none": "No dated quota found in observed chats in this profile.",
        ])

    static func unansweredClaudeNote(isDefaultFolder: Bool, hasReading: Bool) -> String? {
        if !isDefaultFolder {
            return "Claude quota is available for the default profile."
        }
        return hasReading ? nil : "No quota recorded for the default profile."
    }

    static func unansweredEndAgent(reason: EndAgentReason, name: String?) -> PageWordsCore.EndAgentWords {
        let heading =
            switch reason {
            case .closedTerminal: "Broken session"
            case .headlessRun: "Headless run"
            }
        let explanation =
            switch reason {
            case .closedTerminal:
                "\(name.map { "“\($0)”" } ?? "This session"): its terminal is gone, but the agent still runs. "
                    + "End it? The conversation is kept."
            case .headlessRun:
                "\(name.map { "“\($0)”" } ?? "This run"): a program started it, and it has no window. "
                    + "End it? Its transcript is kept."
            }
        return PageWordsCore.EndAgentWords(
            heading: heading, explanation: explanation, shortQuestion: "\(heading). End it?")
    }
}

extension EndAgentReason {
    /// As the core spells it.
    var spelling: String {
        switch self {
        case .closedTerminal: "closedTerminal"
        case .headlessRun: "headlessRun"
        }
    }

    /// The question before an agent is ended for this reason, naming the session.
    func words(naming name: String?) -> PageWordsCore.EndAgentWords {
        PageWordsCore.endAgent(reason: spelling, name: name)
            ?? PageWordsRules.unansweredEndAgent(reason: self, name: name)
    }
}
