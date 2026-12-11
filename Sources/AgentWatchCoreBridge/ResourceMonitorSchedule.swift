import AgentWatchCore
import Foundation

/// When the resource monitor samples and what it writes about it, kept by the Rust core
/// (`native/core/src/resource_monitor.rs`). The timer, the sampler and the thread stay with the
/// caller: each call answers with what to do with them, in order.
///
/// A call that fails answers `nil` and changes nothing; the debug build stops on it. Not
/// `Sendable`: a copy of this value asks the same memory as the original.
public struct ResourceMonitorSchedule {
    private let engine = Engine()

    public init(isEnabled: Bool, interval: TimeInterval) {
        _ = engine.ask(Call(call: "new", isEnabled: isEnabled, interval: interval), answering: Answer.self)
    }

    /// Whether there is anything to sample: the monitor is on and a row is still open. A Codex
    /// thread in ChatGPT.app counts without a process of its own.
    public static func shouldSample(isEnabled: Bool, sessions: [SessionSnapshot]) -> Bool {
        RustCore.ask(ShouldSample(isEnabled: isEnabled, sessions: sessions), answering: Bool.self) ?? false
    }

    /// One line for the debug log about `report`. Figures only: no path, no name of a project.
    public static func summary(of report: ResourceReport, milliseconds: Double) -> String {
        guard let basis = report.basis else {
            assertionFailure("A report the core did not build has no line")
            return ""
        }
        return RustCore.ask(Summary(report: basis, milliseconds: milliseconds), answering: String.self) ?? ""
    }

    public func setEnabled(_ enabled: Bool, now: Date) -> Answer? {
        engine.ask(Call(call: "setEnabled", enabled: enabled, now: now), answering: Answer.self)
    }

    public func sessionsChanged(_ sessions: [SessionSnapshot], now: Date) -> Answer? {
        engine.ask(Call(call: "sessionsChanged", sessions: sessions, now: now), answering: Answer.self)
    }

    public func stop() -> Answer? {
        engine.ask(Call(call: "stop"), answering: Answer.self)
    }

    public func sampleSoon(now: Date) -> Answer? {
        engine.ask(Call(call: "sampleSoon", now: now), answering: Answer.self)
    }

    public func tick(now: Date) -> Answer? {
        engine.ask(Call(call: "tick", now: now), answering: Answer.self)
    }

    /// A pass asked for at `at` came back. With no report — it could not build one — the pass
    /// still ends, so a failed pass does not stop the next ones.
    public func finish(
        _ report: ResourceReport?, at: Date, generation: UInt64, milliseconds: Double, now: Date
    ) -> Answer? {
        let call = Call(
            call: "finish", report: report?.basis, at: at, generation: generation, milliseconds: milliseconds,
            now: now)
        return engine.ask(call, answering: Answer.self)
    }

    /// What a call asks of the caller, and what it keeps a copy of.
    public struct Answer: Decodable, Sendable {
        public let steps: [Step]
        public let isSampling: Bool
        public let isPassUnderWay: Bool
        public let hasReport: Bool

        private enum CodingKeys: String, CodingKey {
            case steps, isSampling, isPassUnderWay, hasReport
        }

        public init(from decoder: any Decoder) throws {
            let container = try decoder.container(keyedBy: CodingKeys.self)
            steps = try container.decode([StepForm].self, forKey: .steps).compactMap(\.step)
            isSampling = try container.decode(Bool.self, forKey: .isSampling)
            isPassUnderWay = try container.decode(Bool.self, forKey: .isPassUnderWay)
            hasReport = try container.decode(Bool.self, forKey: .hasReport)
        }
    }

    public enum Step: Equatable, Sendable {
        case startTimer
        case stopTimer
        /// Sample these process trees and count them for these rows, then call `finish`.
        case pass(generation: UInt64, rootProcessIDs: Set<Int32>, openSessionIDs: [String])
        /// The report handed to `finish` is kept: show it.
        case report
        /// The report was dropped because no row is open any more.
        case cleared
        case log(String)
    }
}

// MARK: - Forms, under the labels the core reads

private struct Call: Encodable {
    let op = "monitor"
    let call: String
    var isEnabled: Bool?
    var interval: TimeInterval?
    var enabled: Bool?
    var sessions: [SessionSnapshot]?
    var report: String?
    var at: Date?
    var generation: UInt64?
    var milliseconds: Double?
    var now: Date?
}

private struct ShouldSample: Encodable {
    let op = "shouldSample"
    let isEnabled: Bool
    let sessions: [SessionSnapshot]
}

private struct Summary: Encodable {
    let op = "resourceSummary"
    let report: String
    let milliseconds: Double
}

/// A step this version does not know is left out; the debug build stops on it.
private struct StepForm: Decodable {
    let step: ResourceMonitorSchedule.Step?

    private enum CodingKeys: String, CodingKey {
        case step, generation, rootProcessIDs, openSessionIDs, line
    }

    init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        let name = try container.decode(String.self, forKey: .step)
        switch name {
        case "startTimer": step = .startTimer
        case "stopTimer": step = .stopTimer
        case "pass":
            step = .pass(
                generation: try container.decode(UInt64.self, forKey: .generation),
                rootProcessIDs: try container.decode(Set<Int32>.self, forKey: .rootProcessIDs),
                openSessionIDs: try container.decode([String].self, forKey: .openSessionIDs))
        case "report": step = .report
        case "cleared": step = .cleared
        case "log": step = .log(try container.decode(String.self, forKey: .line))
        default:
            assertionFailure("The core named a monitor step this version does not know: \(name)")
            step = nil
        }
    }
}
