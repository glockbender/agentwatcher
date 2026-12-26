import AgentWatchCore
import AgentWatchCoreBridge
import AgentWatchLookup
import Foundation

/// Claude's plan limits come from Claude Code's own snapshot, and a rare run
/// of Claude Code when the snapshot is old (ADR-0026).
///
/// Ticked by the supervisor's maintenance sweep, which exists only while some session claims
/// work, so nothing here runs while the app is at rest. The file is read only when it changed,
/// and both the read and the run happen off the main thread.
///
/// Only the default folder's `.claude.json` is read: the widget has one line for Claude, and
/// which account's limits a second folder's line would be is a question nobody has asked yet.
@MainActor
final class ClaudeUsageFeed {
    /// A Claude Code to start. One that was updated in place is another one.
    struct Program: Equatable, Sendable {
        let path: String
        var written: Date?
    }

    /// The program to start, from the one a person chose, as the settings hold it.
    typealias Find = @Sendable (_ chosen: String?) -> Program?
    /// One run: what Claude Code replied, or `nil` when nothing usable came back in time.
    typealias Ask = @Sendable (Program) -> ClaudeUsageReply?

    private let configFile: URL
    private let modificationDate: @Sendable (URL) -> Date?
    private let readFile: @Sendable (URL) -> Data?
    private let chosenProgram: @MainActor () -> String?
    private let find: Find
    private let ask: Ask
    private let now: () -> Date
    private var policy = ClaudeUsageProbePolicy()
    /// The program whose answer stopped the runs.
    private var refused: Program?
    private var readModificationDate: Date?
    private(set) var reading = false
    private(set) var probing = false

    init(
        configFile: URL,
        chosenProgram: @escaping @MainActor () -> String? = { nil },
        find: @escaping Find,
        ask: @escaping Ask,
        now: @escaping () -> Date = Date.init,
        modificationDate: @escaping @Sendable (URL) -> Date? = { url in
            (try? FileManager.default.attributesOfItem(atPath: url.path))?[.modificationDate] as? Date
        },
        readFile: @escaping @Sendable (URL) -> Data? = { try? Data(contentsOf: $0) }
    ) {
        self.configFile = configFile
        self.chosenProgram = chosenProgram
        self.find = find
        self.ask = ask
        self.now = now
        self.modificationDate = modificationDate
        self.readFile = readFile
    }

    /// The feed for this Mac: `home/.claude.json`, and the Claude Code to start (ADR-0074), with
    /// `home` as its own.
    static func live(home: URL, chosenProgram: @escaping @MainActor () -> String?) -> ClaudeUsageFeed {
        ClaudeUsageFeed(
            configFile: home.appendingPathComponent(".claude.json"), chosenProgram: chosenProgram,
            // Looked for before each run, so Claude Code installed after the app is found.
            find: {
                AgentInstallationLookup.startable(.claude, chosen: $0, home: home).map { path in
                    let file = URL(fileURLWithPath: path).resolvingSymlinksInPath().path
                    let about = try? FileManager.default.attributesOfItem(atPath: file)
                    return Program(path: path, written: about?[.modificationDate] as? Date)
                }
            },
            ask: { ClaudeUsageProbe.ask(executable: $0.path, home: home) })
    }

    /// One sweep: reads the snapshot if the file changed, then starts a run if the policy says so.
    ///
    /// The run is decided after the read has landed: a snapshot two minutes old, from `/usage`
    /// or another tool, is fresher than anything a run would bring, and on the first sweep
    /// after a launch the app knows of no limits at all until it has read one.
    ///
    /// - Parameters:
    ///   - knownLimitsObservedAt: when the freshest known Claude limits were observed,
    ///     checked after reading the snapshot.
    ///   - claudeIsWorking: a person's Claude session claims work — a headless run, the app's
    ///     own included, does not count.
    ///   - deliver: called on the main actor with each set of limits found.
    func tick(
        knownLimitsObservedAt: @escaping @MainActor () -> Date?,
        claudeIsWorking: Bool,
        deliver: @escaping @MainActor (AgentUsageLimits) -> Void
    ) {
        guard !reading else {
            return
        }
        let file = configFile
        let modificationDate = modificationDate
        let readFile = readFile
        let moment = now()
        let lastRead = readModificationDate
        let find = find
        let chosen = chosenProgram()
        let refused = refused
        reading = true
        DispatchQueue.global(qos: .utility).async {
            let modified = modificationDate(file)
            var limits: AgentUsageLimits?
            var settled = modified
            if let modified, modified != lastRead {
                let read = readFile(file).flatMap { ClaudeUsageCore.configFile($0, now: moment) }
                limits = read?.limits
                // Read again on the next sweep, though the file may not change by then.
                if read?.isWhole != true {
                    settled = lastRead
                }
            }
            // The refusal was one program's: another one chosen, or an update, is asked in its turn.
            let isAnother = refused.map { find(chosen) != $0 } ?? false
            Task { @MainActor in
                self.reading = false
                if isAnother, self.refused == refused {
                    self.refused = nil
                    self.policy.resume()
                }
                self.readModificationDate = settled
                if let limits {
                    deliver(limits)
                }
                self.probeIfDue(
                    knownLimitsObservedAt: knownLimitsObservedAt(), claudeIsWorking: claudeIsWorking,
                    deliver: deliver)
            }
        }
    }

    private func probeIfDue(
        knownLimitsObservedAt: Date?,
        claudeIsWorking: Bool,
        deliver: @escaping @MainActor (AgentUsageLimits) -> Void
    ) {
        let moment = now()
        guard
            !probing,
            Self.shouldProbe(
                policy, now: moment, knownLimitsObservedAt: knownLimitsObservedAt, claudeIsWorking: claudeIsWorking)
        else {
            return
        }
        policy.recordAttempt(at: moment)
        probing = true
        let find = find
        let ask = ask
        let chosen = chosenProgram()
        // A dispatch queue, not a task: the run blocks for up to fourteen seconds, and a task
        // would hold one of the few threads Swift's concurrency shares out for that long.
        DispatchQueue.global(qos: .utility).async {
            let program = find(chosen)
            let reply = program.flatMap(ask)
            Task { @MainActor in
                self.probing = false
                switch reply {
                case let .limits(limits)?:
                    deliver(limits)
                case .endsAsking?:
                    self.policy.stop()
                    self.refused = program
                case .notThisTime?, .unrecognised?, nil: break
                }
            }
        }
    }

    // MARK: - Rules

    /// Whether to start Claude Code now, as the core decides; no run without its answer.
    static func shouldProbe(
        _ policy: ClaudeUsageProbePolicy, now: Date, knownLimitsObservedAt: Date?, claudeIsWorking: Bool
    ) -> Bool {
        ClaudeUsageCore.shouldProbe(
            policy, now: now, knownLimitsObservedAt: knownLimitsObservedAt, claudeIsWorking: claudeIsWorking) ?? false
    }
}
