import AgentWatchCore
import AgentWatchCoreBridge
import AgentWatchLookup
import Foundation

/// Whether the app watches what the agents cost, and where it shows it.
///
/// Off until a person turns it on in the Resources pane: it adds a timer that runs as long as
/// any row is open. Each place a figure appears has a switch of its own under the main one.
/// `docs/proposals/resource-usage.md`, «Что решить до начала».
final class ResourceSettings: PreferenceDefaults {
    private enum Key {
        static let enabled = "resources.enabled"
        static let showsInMenu = "resources.showsInMenu"
        static let showsInCard = "resources.showsInCard"
    }

    private let reading: SettingsReading

    init(preferences: PreferenceFile) {
        reading = SettingsReading(preferences: preferences)
    }

    /// Reading and writing are the Rust core's (`WidgetSettingsCore`); a core that does not
    /// answer seeds nothing.
    var defaultValues: [String: JSONValue] {
        WidgetSettingsCore.resourceDefaults() ?? [:]
    }

    var isEnabled: Bool { reading.values.watchesResources }

    /// The agents' figure beside the menu's summary. Read only while `isEnabled` holds.
    var showsInMenu: Bool { reading.values.showsResourcesInMenu }

    /// The session's figures in the widget row's hover card. Read only while `isEnabled` holds.
    /// The row itself carries them as a part of its template, switched in `Rows`.
    var showsInCard: Bool { reading.values.showsResourcesInCard }

    func setEnabled(_ enabled: Bool) {
        reading.apply(.flag(key: Key.enabled, isOn: enabled))
    }

    func setShowsInMenu(_ shows: Bool) {
        reading.apply(.flag(key: Key.showsInMenu, isOn: shows))
    }

    func setShowsInCard(_ shows: Bool) {
        reading.apply(.flag(key: Key.showsInCard, isOn: shows))
    }
}

/// Samples what the agents cost, every five seconds while it is on and a row is open.
///
/// When to sample, which pass to take in and what to log is the Rust core's schedule
/// (`ResourceMonitorSchedule`); this class keeps what the schedule asks it to: the timer, the
/// sampler and the thread a pass runs on. A pass runs off the main thread: the first one reads
/// the environment of every process of the person's that lost its parent, and that is tens of
/// milliseconds. The sampler is a value handed to the pass and back, so one pass runs at a time
/// and nothing is shared between threads. The report is kept here and never written into a row:
/// a figure that changes every five seconds would make every row look changed, and the widget
/// redraws a row only when it changed.
@MainActor
final class ResourceMonitor {
    static let defaultInterval: TimeInterval = 5

    private(set) var report: ResourceReport?
    var onReport: ((ResourceReport) -> Void)?
    /// The report was dropped because no row is open any more: what showed it shows nothing now.
    var onCleared: (() -> Void)?
    var onLog: ((String) -> Void)?

    /// Whether a timer is kept: the one cost the monitor has while nothing is shown.
    private(set) var isSampling = false
    /// Whether a pass is running off the main thread now.
    private(set) var isPassUnderWay = false

    private var isEnabled: Bool
    private var sessions: [SessionSnapshot] = []
    /// `nil` while a pass holds it.
    private var sampler: ProcessResourceSampler? = ProcessResourceSampler()
    private var timer: Timer?
    private let schedule: ResourceMonitorSchedule
    private let now: () -> Date
    private let interval: TimeInterval

    init(isEnabled: Bool, interval: TimeInterval = defaultInterval, now: @escaping () -> Date = Date.init) {
        self.isEnabled = isEnabled
        self.interval = interval
        self.now = now
        schedule = ResourceMonitorSchedule(isEnabled: isEnabled, interval: interval)
    }

    /// Whether there is anything to sample: the monitor is on and a row is still open. A Codex
    /// thread in ChatGPT.app counts without a process of its own — its commands are found under
    /// the application's shared host.
    static func shouldSample(isEnabled: Bool, sessions: [SessionSnapshot]) -> Bool {
        ResourceMonitorSchedule.shouldSample(isEnabled: isEnabled, sessions: sessions)
    }

    func setEnabled(_ enabled: Bool) {
        isEnabled = enabled
        let moment = now()
        if enabled {
            // The rows are not handed over while the monitor is off; the schedule hears them
            // before it hears that it is on, and takes nothing from them until then.
            apply(schedule.sessionsChanged(sessions, now: moment), at: moment)
        }
        apply(schedule.setEnabled(enabled, now: moment), at: moment)
    }

    /// Every change of every row comes here. While the monitor is off — as it is until a person
    /// turns it on — the rows are only kept, and nothing crosses to the core.
    func sessionsChanged(_ sessions: [SessionSnapshot]) {
        self.sessions = sessions
        guard isEnabled else {
            return
        }
        let moment = now()
        apply(schedule.sessionsChanged(sessions, now: moment), at: moment)
    }

    func stop() {
        apply(schedule.stop(), at: now())
    }

    /// A pass now rather than at the next tick: the menu opening wants a figure that is no
    /// older than the opening. Nothing happens while a pass runs; its report is that fresh.
    func sampleSoon() {
        let moment = now()
        apply(schedule.sampleSoon(now: moment), at: moment)
    }

    private func tick() {
        let moment = now()
        apply(schedule.tick(now: moment), at: moment)
    }

    /// Does what the schedule asked, in order, once the copies of its state are current: a
    /// callback may call back in.
    private func apply(_ answer: ResourceMonitorSchedule.Answer?, at moment: Date, reported: ResourceReport? = nil) {
        guard let answer else {
            return
        }
        isSampling = answer.isSampling
        isPassUnderWay = answer.isPassUnderWay
        if !answer.hasReport {
            report = nil
        } else if answer.steps.contains(.report) {
            // A pass that brought no report leaves the one kept before, or an empty one.
            report = reported ?? report ?? ResourceReport(sampledAt: moment)
        }
        for step in answer.steps {
            switch step {
            case .startTimer:
                startTimer()
            case .stopTimer:
                timer?.invalidate()
                timer = nil
            case .pass(let generation, let roots, let openSessionIDs):
                run(generation: generation, roots: roots, openSessionIDs: openSessionIDs, at: moment)
            case .report:
                if let report {
                    onReport?(report)
                }
            case .cleared:
                onCleared?()
            case .log(let line):
                onLog?(line)
            }
        }
    }

    private func startTimer() {
        timer?.invalidate()
        let timer = Timer(timeInterval: interval, repeats: true) { [weak self] _ in
            Task { @MainActor [weak self] in
                self?.tick()
            }
        }
        // Lets macOS fold this wake-up into others.
        timer.tolerance = min(1, interval / 5)
        // The common modes, so the figure in an open menu keeps moving: a menu tracks the mouse
        // in a mode of its own, and a timer of the default mode waits until it closes.
        RunLoop.main.add(timer, forMode: .common)
        self.timer = timer
    }

    private func run(generation: UInt64, roots: Set<Int32>, openSessionIDs: [String], at moment: Date) {
        guard let sampler else {
            // The schedule runs one pass at a time, so this is a pass it lost count of. Ending it
            // at once keeps the next ones coming.
            assertionFailure("The schedule asked for a pass while one was out")
            apply(
                schedule.finish(nil, at: moment, generation: generation, milliseconds: 0, now: now()), at: now())
            return
        }
        self.sampler = nil
        let byID = Dictionary(sessions.map { ($0.id, $0) }, uniquingKeysWith: { first, _ in first })
        let open = openSessionIDs.compactMap { byID[$0] }
        let previous = report
        Task.detached(priority: .utility) { [sampler] in
            var sampler = sampler
            let started = DispatchTime.now().uptimeNanoseconds
            let table = sampler.sample(rootProcessIDs: roots, at: moment)
            let report = ResourceAttribution.report(table: table, sessions: open, previous: previous)
            let milliseconds = Double(DispatchTime.now().uptimeNanoseconds - started) / 1_000_000
            await MainActor.run { [weak self, sampler] in
                self?.finish(report, sampler: sampler, at: moment, generation: generation, milliseconds: milliseconds)
            }
        }
    }

    private func finish(
        _ report: ResourceReport, sampler: ProcessResourceSampler, at moment: Date, generation: UInt64,
        milliseconds: Double
    ) {
        self.sampler = sampler
        let finishedAt = now()
        // Only a finish ends the core's pass. One that fails with the report is tried once
        // more without it, so the next passes still come.
        guard
            let answer = schedule.finish(
                report, at: moment, generation: generation, milliseconds: milliseconds, now: finishedAt)
        else {
            apply(
                schedule.finish(nil, at: moment, generation: generation, milliseconds: milliseconds, now: finishedAt),
                at: finishedAt)
            return
        }
        apply(answer, at: finishedAt, reported: report)
    }

    /// One line for the debug log. Figures only: no path, no name of a project.
    static func summary(of report: ResourceReport, milliseconds: Double) -> String {
        ResourceMonitorSchedule.summary(of: report, milliseconds: milliseconds)
    }
}
