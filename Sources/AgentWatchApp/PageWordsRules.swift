import AgentWatchCore
import AgentWatchCoreBridge
import Foundation

/// The words of the Resources page and the Usage by profile page, asked of the core once and kept
/// (`PageWordsCore`).
enum PageWordsRules {
    static let resources = PageWordsCore.resourcesWords()
    static let usage = PageWordsCore.usageWords()
}

extension EndAgentReason {
    /// As the core spells it.
    var spelling: String {
        switch self {
        case .closedTerminal: "closedTerminal"
        case .headlessRun: "headlessRun"
        }
    }

    /// The question before an agent is ended for this reason, naming the session. The name comes
    /// from outside: a question the core refuses with it is asked without it.
    func words(naming name: String?) -> PageWordsCore.EndAgentWords {
        name.flatMap { PageWordsCore.endAgent(reason: spelling, name: $0) } ?? PageWordsCore.endAgent(reason: spelling)
    }
}
