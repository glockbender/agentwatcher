import AgentWatchCoreBridge
import AgentWatchLookup
import Foundation

/// A click on a session's row, asked of the core first (`docs/rust-core-decisions.md`, «Что даёт
/// щелчок по строке»; `SessionSupervisor.focus`). If the core refuses before the app took a step,
/// a release build falls back on the Swift rules; a debug build stops, as on any refusal of the
/// bridge.
enum ClickRules {
    /// The rules the fixture is recorded with (`ClickFixtureTests`).
    @TaskLocal static var usesSwiftRules = false
    /// More steps than any rule takes over the bridge — the longest, the yes to hang up a closed
    /// tab, takes nine — so a core that keeps asking cannot keep the app going.
    static let mostSteps = 32
}

extension ClickCore.TerminalState {
    init(_ state: AgentProcessLocator.TerminalState) {
        switch state {
        case .attached: self = .attached
        case .lost: self = .lost
        case .neverHad: self = .neverHad
        }
    }
}

extension SessionClick {
    init(_ click: ClickCore.Click) {
        switch click {
        case .raised: self = .raised
        case .nothingRaised: self = .nothingRaised
        case .asksToEndAgent(let ending): self = .asksToEndAgent(AgentEnding(ending))
        }
    }
}

extension AgentEnding {
    init(_ ending: ClickCore.Ending) {
        switch ending {
        case .discardOutput(let devicePath): self = .discardOutput(devicePath: devicePath)
        case .hangUp(let processIDs): self = .hangUp(processIDs: processIDs)
        case .terminate(let processID): self = .terminate(processID: processID)
        }
    }
}

extension SessionReach {
    init(_ reach: ClickCore.Reach) {
        switch reach {
        case .anApplication: self = .anApplication
        case .nowhere: self = .nowhere
        case .closedTerminal(let ending): self = .closedTerminal(ending.map(AgentEnding.init))
        case .headlessRun(let ending): self = .headlessRun(ending.map(AgentEnding.init))
        }
    }
}
