import AgentWatchCore
import Foundation

/// An agent's hooks, asked of the core (`agent_install`): which ones the app asks for, what it
/// writes into the agent's files, what it reads back out of them and what a change says of
/// itself (`tooling_changes`). Reading, copying, locking and writing the files stay with the app,
/// which without an answer writes nothing (ADR-0071).
public enum AgentInstallCore {
    private struct Words: Decodable {
        let pluginFolder, pluginManifest, pluginHooks: [String]
        let codexHooks: String
    }

    private static let words = RustCore.require(Question(rule: Rule(rule: "words")), answering: Words.self)

    /// The plugin Claude Code gets, in one of Claude's folders.
    public static func pluginFolder(in folder: URL) -> URL {
        words.pluginFolder.reduce(folder) { $0.appendingPathComponent($1, isDirectory: true) }
    }

    public static func pluginManifest(in folder: URL) -> URL {
        file(words.pluginManifest, in: pluginFolder(in: folder))
    }

    public static func pluginHooks(in folder: URL) -> URL {
        file(words.pluginHooks, in: pluginFolder(in: folder))
    }

    /// Codex's hooks, in one of Codex's folders.
    public static func codexHooks(in folder: URL) -> URL {
        file([words.codexHooks], in: folder)
    }

    private static func file(_ names: [String], in folder: URL) -> URL {
        names.dropLast().reduce(folder) { $0.appendingPathComponent($1, isDirectory: true) }
            .appendingPathComponent(names.last ?? "", isDirectory: false)
    }

    // MARK: - What a file says

    /// The sender each event is registered against in an agent's file.
    public enum Senders: Equatable, Sendable {
        case found([String: String])
        /// The file is there and holds what the app cannot read; nothing is written over it.
        case unreadable
    }

    /// `data` is `nil` when there is no file. `nil` is no answer.
    public static func senders(in data: Data?, of source: AgentSource) -> Senders? {
        let question = FileQuestion(
            reading: Reading(rule: "senders", agent: source.rawValue, exists: data != nil))
        guard let answer = RustCore.ask(question, about: data ?? Data(), answering: SendersAnswer.self) else {
            return nil
        }
        return answer.senders.map(Senders.found) ?? .unreadable
    }

    /// How far the installation got: from the senders in the file, those of them gone from the
    /// disk, and whether anything has arrived.
    public static func state(
        of source: AgentSource, senders: [String: String], gone: Set<String>, delivery: HookDelivery
    ) -> ToolingInstallationState? {
        ask(
            Rule(
                rule: "state", agent: source.rawValue, senders: senders, gone: gone.sorted(),
                delivery: "\(delivery)"),
            ToolingCore.StateForm.self)?.state
    }

    /// Whether a manifest is the one the app writes, which is what lets it take the plugin away.
    /// `nil` is no answer.
    public static func isOurManifest(_ data: Data) -> Bool? {
        RustCore.ask(FileQuestion(reading: Reading(rule: "isOurManifest")), about: data, answering: Bool.self)
    }

    // MARK: - What is written

    /// The two files of the plugin Claude Code gets.
    public struct ClaudePlugin: Decodable, Sendable {
        public let manifest: String
        public let hooks: String
    }

    public static func claudePlugin(sender: String) -> ClaudePlugin? {
        ask(Rule(rule: "claudePlugin", sender: sender), ClaudePlugin.self)
    }

    public enum CodexChange: Equatable, Sendable {
        case unchanged
        /// The file's new bytes; `backUp` says it was there and is saved first, being Codex's own.
        case write(Data, backUp: Bool)
        case unreadable
    }

    /// What Codex's `hooks.json` becomes with the app's hooks for `sender` in it, or without them
    /// when `sender` is `nil`. `data` is `nil` when there is no file. `nil` is no answer.
    public static func codexChange(of data: Data?, sender: String?) -> CodexChange? {
        let question = FileQuestion(reading: Reading(rule: "codexChange", exists: data != nil, sender: sender))
        guard let answer = RustCore.ask(question, about: data ?? Data(), answering: ChangeAnswer.self) else {
            return nil
        }
        if let text = answer.write, let backUp = answer.backUp { return .write(Data(text.utf8), backUp: backUp) }
        if answer.unchanged == true { return .unchanged }
        return answer.unreadable == true ? .unreadable : nil
    }

    /// The name of a copy of a file made at `date`; `attempt` counts from one.
    public static func backupName(of file: String, at date: Date, attempt: Int) -> String? {
        ask(
            Rule(rule: "backupName", file: file, at: date.timeIntervalSinceReferenceDate, attempt: attempt),
            String.self)
    }

    // MARK: - A change, and what is said of it

    /// Why a change was not made.
    public enum Failure: String, Decodable, Sendable {
        case notOurs, unreadable, linkIsLost, missingFolder, changedMeanwhile, busy
    }

    public enum Step: Equatable, Sendable {
        case install, remove, nothing
        case refuse(Failure)
    }

    /// What a press on a folder's hooks does. `isListed` is a folder a person added, `exists`
    /// whether it is on the disk; the setup guide's press removes nothing.
    public static func step(
        in state: ToolingInstallationState, isListed: Bool, exists: Bool, allowsRemoval: Bool
    ) -> Step? {
        let rule = Rule(
            rule: "step", state: .init(state), isListed: isListed, exists: exists, allowsRemoval: allowsRemoval)
        switch ask(rule, String.self) {
        case "install": return .install
        case "remove": return .remove
        case "nothing": return .nothing
        case let name?: return Failure(rawValue: name).map(Step.refuse)
        case nil: return nil
        }
    }

    /// One folder of an agent, links resolved: the folder, what installing puts in it, and the
    /// profile Git protection's hook is in. A volume of macOS takes a "й" written as one character
    /// and as two for one name, and the core compares bytes, so every path goes over in one spelling.
    public struct Place: Encodable, Equatable, Sendable {
        public let folder, hooks, profile: String

        public init(folder: String, hooks: String, profile: String) {
            self.folder = folder.precomposedStringWithCanonicalMapping
            self.hooks = hooks.precomposedStringWithCanonicalMapping
            self.profile = profile.precomposedStringWithCanonicalMapping
        }
    }

    /// Whether a folder is one of the agent's already. All are canonical paths.
    public static func isListed(_ folder: String, known: [String]) -> Bool? {
        ask(
            Rule(
                rule: "isListed", known: .paths(known.map(\.precomposedStringWithCanonicalMapping)),
                folder: folder.precomposedStringWithCanonicalMapping),
            Bool.self)
    }

    /// What becomes of a file in a folder that leaves the list. `sharedWith` is the place, among
    /// the known folders, of one that uses the file too, when the log says so.
    public struct Leaving: Decodable, Equatable, Sendable {
        public let takeOut: Bool
        public let sharedWith: Int?

        public init(takeOut: Bool, sharedWith: Int?) {
            (self.takeOut, self.sharedWith) = (takeOut, sharedWith)
        }
    }

    public enum Forgetting: Equatable, Sendable {
        /// The default folder is never forgotten.
        case nothing
        /// `kept` are the places of the listed folders that stay listed.
        case forget(hooks: Leaving, profile: Leaving, kept: [Int])
    }

    /// What taking `place` off the list comes to. `known` holds every folder of the agent, the
    /// default one first; `listed` the canonical path of every entry of the list.
    public static func forgetting(_ place: Place, known: [Place], listed: [String]) -> Forgetting? {
        let rule = Rule(
            rule: "forgetting", known: .places(known), place: place,
            listed: listed.map(\.precomposedStringWithCanonicalMapping))
        guard let answer = ask(rule, ForgettingAnswer.self) else { return nil }
        guard let kept = answer.kept else { return .nothing }
        guard let hooks = answer.hooks, let profile = answer.profile else { return nil }
        return .forget(hooks: hooks, profile: profile, kept: kept)
    }

    /// What is done with the app's hooks in a folder that leaves the list.
    public enum HooksLeaving: String, Decodable, Sendable {
        case remove
        /// None are there, but a removal that stopped halfway may have left the plugin's folder.
        case clearRemains
        case nothing
        /// Never written over: the file stays, and the log says so.
        case leaveUnread
    }

    public static func hooksLeaving(_ state: ToolingInstallationState, of source: AgentSource) -> HooksLeaving? {
        ask(Rule(rule: "hooksLeaving", agent: source.rawValue, state: .init(state)), HooksLeaving.self)
    }

    /// The reason in words, naming the file or folder.
    public static func text(of failure: Failure, at path: String) -> String? {
        ask(Rule(rule: "failure", failure: failure.rawValue, path: path), String.self)
    }

    /// What a failed change says on the page and in the event log.
    public struct Failed: Decodable, Sendable {
        public let page: String
        public let log: String
    }

    public static func failed(_ reason: String) -> Failed? {
        ask(Rule(rule: "failed", reason: reason), Failed.self)
    }

    /// A line of the event log about an agent's folders. Files and folders are paths.
    public enum Line: Equatable, Sendable {
        case hooksRemoved(folder: String?)
        case alreadyListed(folder: String)
        case listed(folder: String)
        case noLongerListed(folder: String)
        case folderIsGone(String)
        case sharedWith(file: String, other: String)
        case leftUnread(file: String)
        case leftNotOurs(file: String)
        case remainsRemoved(folder: String)
        case gitHookRemoved(folder: String)
    }

    public static func text(of line: Line, about source: AgentSource) -> String? {
        ask(Rule(rule: "line", agent: source.rawValue, line: LineForm(line)), String.self)
    }

    // MARK: - The question

    private static func ask<Answer: Decodable>(_ rule: Rule, _ answer: Answer.Type) -> Answer? {
        RustCore.ask(Question(rule: rule), answering: answer)
    }

    private struct ForgettingAnswer: Decodable {
        let hooks, profile: Leaving?
        let kept: [Int]?
    }

    private enum Known: Encodable {
        case paths([String])
        case places([Place])

        func encode(to encoder: any Encoder) throws {
            switch self {
            case .paths(let paths): try paths.encode(to: encoder)
            case .places(let places): try places.encode(to: encoder)
            }
        }
    }

    private struct SendersAnswer: Decodable {
        let senders: [String: String]?
    }

    private struct ChangeAnswer: Decodable {
        let unchanged: Bool?
        let write: String?
        let backUp: Bool?
        let unreadable: Bool?
    }

    private struct Question: Encodable {
        let op = "agentInstallRule"
        let rule: Rule
    }

    private struct FileQuestion: Encodable {
        let op = "agentInstallFile"
        let reading: Reading
    }

    private struct Reading: Encodable {
        let rule: String
        var agent: String?
        var exists: Bool?
        var sender: String?
    }

    private struct Rule: Encodable {
        let rule: String
        var agent: String?
        var sender: String?
        var senders: [String: String]?
        var gone: [String]?
        var delivery: String?
        var state: ToolingCore.StateForm?
        var isListed: Bool?
        var exists: Bool?
        var allowsRemoval: Bool?
        var failure: String?
        var path: String?
        var reason: String?
        var line: LineForm?
        var file: String?
        var at: Double?
        var attempt: Int?
        var known: Known?
        var folder: String?
        var place: Place?
        var listed: [String]?
    }

    private struct LineForm: Encodable {
        let kind: String
        var folder: String?
        var file: String?
        var other: String?

        init(_ line: Line) {
            switch line {
            case let .hooksRemoved(folder): (kind, self.folder) = ("hooksRemoved", folder)
            case let .alreadyListed(folder): (kind, self.folder) = ("alreadyListed", folder)
            case let .listed(folder): (kind, self.folder) = ("listed", folder)
            case let .noLongerListed(folder): (kind, self.folder) = ("noLongerListed", folder)
            case let .folderIsGone(folder): (kind, self.folder) = ("folderIsGone", folder)
            case let .sharedWith(file, other): (kind, self.file, self.other) = ("sharedWith", file, other)
            case let .leftUnread(file): (kind, self.file) = ("leftUnread", file)
            case let .leftNotOurs(file): (kind, self.file) = ("leftNotOurs", file)
            case let .remainsRemoved(folder): (kind, self.folder) = ("remainsRemoved", folder)
            case let .gitHookRemoved(folder): (kind, self.folder) = ("gitHookRemoved", folder)
            }
        }
    }
}
