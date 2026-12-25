/// Where the setup guide stands; how it moves is the core's rule (`SetupJourney` in
/// `agent_install`). Navigation only: installation and delivery remain facts supplied by their owners.
public struct SetupJourney: Equatable, Sendable {
    public enum Step: Int, CaseIterable, Sendable {
        case choose, connect, verify, ready
    }

    public private(set) var step: Step = .choose
    public private(set) var source: AgentSource?

    public init() {}

    /// A guide where the core left it (`ToolingCore.guide`).
    public init(step: Step, source: AgentSource?) {
        self.step = step
        self.source = source
    }
}
