import AgentWatchCore
import AgentWatchCoreBridge
import AgentWatchLookup
import Foundation

/// `Trust in Codex…` on the Tooling and Git Protection pages (ADR-0067): Codex lists Agent Watch's
/// hooks in one of its folders, the person sees them in a question over the window, and after a
/// yes Codex is asked to trust exactly those.
///
/// Codex is started only by a press, never by opening a page: it writes databases into the folder
/// it is started with.
@MainActor
final class CodexTrust: ObservableObject {
    enum Offer: String, Sendable { case ask, asking, trusted, unavailable }

    /// Which of our hooks a row is about: the raw value is the core's `purpose`. Codex is asked
    /// about both at once, and a row claims trust only for its own.
    enum Purpose: String, Sendable { case reporting, gitProtection }

    /// A question on the screen: what Codex was asked about, and the hooks shown.
    struct Shown {
        fileprivate let question: CodexTrustQuestion
        fileprivate let hooks: [CodexTrustCore.Hook]
        /// Everything of ours Codex listed, the hooks it trusts already included: after the yes it
        /// is checked again as a whole.
        fileprivate let listed: [CodexTrustCore.Hook]
        let text: String
    }

    @Published private(set) var shown: Shown?
    /// The folder Codex is being asked about now; one at a time.
    @Published private var asking: String?
    /// The hooks were written again while Codex was being asked: what it answers is about others.
    private var answerIsOld = false
    /// The window closed while Codex was being asked: a question that comes now would open over
    /// whatever page is there next.
    private var nobodyWaits = false
    /// What Codex said it trusts in this run, by folder. Kept nowhere: once an event arrives the
    /// row says so by itself, and before that asking again costs a press.
    @Published private var trusted: [String: Set<String>] = [:]
    /// What went wrong the last time, with the folder it was about.
    @Published private(set) var problem: (folder: String, text: String)?

    /// What to ask about a folder, or `nil` when no Codex was found that can be asked.
    private let question: @MainActor (URL) -> CodexTrustQuestion?
    private let findProgram: () -> Bool
    /// Whether there is a Codex to ask, looked for when a page with the press opens.
    @Published private var hasProgram: Bool
    var onLog: (String) -> Void = { _ in }
    /// A row or the question has something else to say.
    var onChange: () -> Void = {}

    init(hasProgram: @escaping () -> Bool, question: @escaping @MainActor (URL) -> CodexTrustQuestion?) {
        findProgram = hasProgram
        self.hasProgram = hasProgram()
        self.question = question
    }

    /// Where no Codex can be asked: the rows keep their words about trusting by hand.
    static func unavailable() -> CodexTrust {
        CodexTrust(hasProgram: { false }, question: { _ in nil })
    }

    /// The Codex of this Mac that can be asked. Never the one inside an application bundle:
    /// launching that is what raises Gatekeeper's "damaged" warning on the person's screen.
    nonisolated static func program(home: URL = AgentWatchPaths.homeDirectory()) -> String? {
        AgentInstallationLookup.executable(for: .codex, home: home)
            .flatMap { AgentInstallationLookup.isInsideApplication($0) ? nil : $0 }
    }

    func offer(for folder: URL, _ purpose: Purpose) -> Offer {
        if trusted[folder.path]?.contains(purpose.rawValue) == true { return .trusted }
        guard hasProgram else { return .unavailable }
        return asking == nil ? .ask : .asking
    }

    func problem(in folder: URL) -> String? {
        problem?.folder == folder.path ? problem?.text : nil
    }

    /// The settings window closed: nobody is there to answer.
    func windowClosed() {
        shown = nil
        nobodyWaits = true
    }

    /// A page with the press came on screen: an earlier visit's failure is forgotten, and so is a
    /// question left behind.
    func pageOpened() {
        problem = nil
        shown = nil
        hasProgram = findProgram()
    }

    /// The hooks in `folder` were written again or taken out, so what Codex said of them is over.
    func hooksChanged(in folder: URL) {
        trusted[folder.path] = nil
        problem = nil
        if asking == folder.path { answerIsOld = true }
        if shown?.question.folder.path == folder.path { shown = nil }
    }

    /// The press in a row about `purpose`: Codex is asked which of our hooks it has in `folder`.
    func press(_ folder: URL, _ purpose: Purpose) {
        guard asking == nil else { return }
        shown = nil
        guard let question = question(folder) else {
            fail(folder, CodexTrustCore.problem(.noProgram))
            return
        }
        ask(folder, { question.look() }) { [weak self] in
            self?.looked(question, purpose, $0)
        }
    }

    /// The yes: Codex is asked to trust the hooks that were shown.
    ///
    /// The question is handed in, because the window takes it down before or after the press.
    func confirm(_ shown: Shown) {
        guard asking == nil else { return }
        self.shown = nil
        ask(shown.question.folder, { shown.question.trust(shown.hooks) }) { [weak self] outcome in
            let folder = shown.question.folder
            switch outcome {
            case .success:
                if self?.answerIsOld == false { self?.trust(shown.listed, in: folder) }
                self?.onLog("Codex trusts \(shown.hooks.count) of Agent Watch's hooks in \(folder.path)")
            case let .failure(problem):
                self?.fail(folder, problem)
            }
        }
    }

    func cancel() {
        shown = nil
    }

    private func looked(
        _ question: CodexTrustQuestion, _ purpose: Purpose,
        _ listed: Result<[CodexTrustCore.Hook], CodexTrustCore.Problem>
    ) {
        guard !answerIsOld, !nobodyWaits else { return }
        let folder = question.folder
        switch listed {
        case let .failure(problem): fail(folder, problem)
        case let .success(hooks):
            // The row's own hooks may be another copy's while Git protection's are this one's.
            guard hooks.contains(where: { $0.purpose == purpose.rawValue }) else {
                fail(folder, CodexTrustCore.problem(.noneListed))
                return
            }
            guard let waiting = CodexTrustCore.waiting(hooks) else {
                fail(folder, CodexTrustCore.problem(.noAnswer))
                return
            }
            guard !waiting.isEmpty else {
                if let problem = CodexTrustCore.problemLeft(in: hooks) ?? CodexTrustCore.problem(.noAnswer) {
                    fail(folder, problem)
                    return
                }
                trust(hooks, in: folder)
                onLog("Codex already trusts Agent Watch's hooks in \(folder.path)")
                return
            }
            guard let text = question.questionText(waiting) else {
                fail(folder, CodexTrustCore.problem(.noAnswer))
                return
            }
            shown = Shown(question: question, hooks: waiting, listed: hooks, text: text)
        }
    }

    private func trust(_ hooks: [CodexTrustCore.Hook], in folder: URL) {
        trusted[folder.path, default: []].formUnion(hooks.map(\.purpose))
    }

    /// Runs `work` away from the main thread, which it blocks for as long as Codex takes.
    private func ask<Value: Sendable>(
        _ folder: URL, _ work: @escaping @Sendable () -> Value, then finish: @escaping @MainActor (Value) -> Void
    ) {
        problem = nil
        asking = folder.path
        answerIsOld = false
        nobodyWaits = false
        onChange()
        Task { [weak self] in
            let value = await Task.detached(priority: .userInitiated, operation: work).value
            guard let self else { return }
            asking = nil
            finish(value)
            onChange()
        }
    }

    private func fail(_ folder: URL, _ problem: CodexTrustCore.Problem) {
        self.problem = (folder.path, problem.text)
        onLog("Trusting hooks in \(folder.path) failed: \(problem.text)")
        onChange()
    }
}
