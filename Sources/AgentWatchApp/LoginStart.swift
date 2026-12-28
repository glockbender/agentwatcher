import AgentWatchCore
import Foundation
import ServiceManagement

/// Whether macOS starts the app when the person logs in. The menu and the settings window both
/// show it and both change it.
///
/// macOS keeps the answer, and System Settings can change it behind the app's back, so there is no
/// copy of it in the settings file: it is asked again whenever somebody is about to look at it.
/// It holds across an update, although a published build carries no certificate and its signature
/// differs each time. Measured on macOS 26.6.2: a build signed ad hoc and then replaced by another
/// one was started at the next login.
///
/// macOS is never asked on the main thread: on a busy Mac it answers late, and the app would stand
/// still each time its menu opens. Measured on macOS 26.6.2: more than a second in a machine with too
/// little processor time. What is shown meanwhile is the last answer.
@MainActor
final class LoginStart: ObservableObject {
    /// What macOS is asked, apart so that a test never touches the real login items.
    struct System: Sendable {
        /// Whether the app starts at login. Before the first time macOS says that it has not
        /// found the app, and after System Settings removed it too; both mean no.
        var isOn: @Sendable () -> Bool
        var turn: @Sendable (_ on: Bool) throws -> Void
        var openSystemSettings: @MainActor () -> Void

        static let live = System(
            isOn: { SMAppService.mainApp.status == .enabled },
            turn: { on in
                if on { try SMAppService.mainApp.register() } else { try SMAppService.mainApp.unregister() }
            },
            openSystemSettings: { SMAppService.openSystemSettingsLoginItems() })
    }

    struct Answer: Sendable {
        var isOn: Bool
        /// Why a change threw, when it did.
        var reason: String?
    }

    /// Puts a question to macOS and brings the answer to the main thread, in the order of asking.
    typealias Asking = (
        _ question: @escaping @Sendable () -> Answer, _ answered: @escaping @MainActor @Sendable (Answer) -> Void
    ) -> Void

    private static let questions = DispatchQueue(label: "AgentWatch.LoginStart", qos: .userInitiated)

    static let away: Asking = { question, answered in
        questions.async {
            let answer = question()
            DispatchQueue.main.async { MainActor.assumeIsolated { answered(answer) } }
        }
    }

    /// For a test and for a view drawn without an app: the answer is there when the call returns.
    static let atOnce: Asking = { question, answered in
        let answer = question()
        MainActor.assumeIsolated { answered(answer) }
    }

    /// While a change is on its way, what was asked for.
    @Published private(set) var isOn = false
    /// Why the last change did not happen, until one does or macOS says something else.
    @Published private(set) var problem: String?
    /// Why this copy cannot be started at login at all.
    let refusal: String?
    private let system: System
    private let ask: Asking
    private var isReading = false
    private var readsAgain = false
    /// Counts the changes, so that an answer from before the last one is not shown over it.
    private var changes = 0
    private var changesOnTheirWay = 0

    init(system: System, refusal: String?, ask: @escaping Asking) {
        self.system = system
        self.refusal = refusal
        self.ask = ask
        read()
    }

    /// For the views drawn without an app behind them.
    static func unavailable() -> LoginStart {
        LoginStart(
            system: System(isOn: { false }, turn: { _ in }, openSystemSettings: {}), refusal: nil, ask: atOnce)
    }

    static func live() -> LoginStart {
        LoginStart(system: .live, refusal: refusal(for: Bundle.main.bundleURL), ask: away)
    }

    var canChange: Bool { refusal == nil }

    /// Asks macOS again. The answer comes later.
    func read() {
        guard canChange else { return }
        // One question at a time, and one more after it: the answer on its way may be from before
        // what the person has just done in System Settings.
        guard !isReading else {
            readsAgain = true
            return
        }
        isReading = true
        let asked = changes
        ask({ [system] in Answer(isOn: system.isOn()) }) { [weak self] answer in
            guard let self else { return }
            isReading = false
            if asked == changes, answer.isOn != isOn {
                isOn = answer.isOn
                problem = nil
            }
            if readsAgain {
                readsAgain = false
                read()
            }
        }
    }

    /// Asks macOS for the change and calls `then` once it is known what came of it, unless another
    /// change has been asked for by then.
    func set(_ on: Bool, then: @escaping @MainActor @Sendable () -> Void = {}) {
        guard canChange else { return }
        problem = nil
        isOn = on
        changes += 1
        changesOnTheirWay += 1
        let change = changes
        ask({ [system] in
            var reason: String?
            do { try system.turn(on) } catch { reason = error.localizedDescription }
            // What macOS says counts, not whether the call threw: turning off what is already off throws.
            return Answer(isOn: system.isOn(), reason: reason)
        }) { [weak self] answer in
            guard let self else { return }
            changesOnTheirWay -= 1
            guard change == changes else { return }
            isOn = answer.isOn
            if isOn != on {
                problem = Self.words(whenNotTurned: on, reason: answer.reason)
            }
            then()
        }
    }

    /// Before the app quits: a change asked for a moment ago would be lost with the process.
    func finishChange() {
        guard changesOnTheirWay > 0 else { return }
        let done = DispatchSemaphore(value: 0)
        Self.questions.async { done.signal() }
        _ = done.wait(timeout: .now() + 10)
    }

    func openSystemSettings() { system.openSystemSettings() }

    nonisolated static func words(whenNotTurned on: Bool, reason: String?) -> String {
        let what = on ? "macOS did not add Agent Watch to the login items" : "macOS kept Agent Watch in the login items"
        return what + (reason.map { ": \($0)" } ?? "") + ". Change it in System Settings → General → Login Items."
    }

    /// Why a copy in `bundle` is not to be started at login: a development build and a test copy
    /// would take the place of the installed app, and macOS moves a copy opened from where it was
    /// downloaded, or from a disk image, to a folder that is gone by the next login.
    nonisolated static func refusal(
        for bundle: URL, isDevelopmentBuild: Bool = AgentWatchPaths.isDevelopmentBuild,
        isTestCopy: Bool = AgentWatchPaths.isTestCopy
    ) -> String? {
        if isDevelopmentBuild { return "Agent Watch Dev does not start at login." }
        if isTestCopy { return "A test copy does not start at login." }
        if !GitHookInstaller.isPermanent(bundle) {
            return "Move Agent Watch to Applications and open it there to start it at login."
        }
        return nil
    }
}
