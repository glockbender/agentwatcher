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
@MainActor
final class LoginStart: ObservableObject {
    /// What macOS is asked, apart so that a test never touches the real login items.
    @MainActor struct System {
        /// Whether the app starts at login. Before the first time macOS says that it has not
        /// found the app, and after System Settings removed it too; both mean no.
        var isOn: () -> Bool
        var turn: (_ on: Bool) throws -> Void
        var openSystemSettings: () -> Void

        static let live = System(
            isOn: { SMAppService.mainApp.status == .enabled },
            turn: { on in
                if on { try SMAppService.mainApp.register() } else { try SMAppService.mainApp.unregister() }
            },
            openSystemSettings: { SMAppService.openSystemSettingsLoginItems() })
    }

    @Published private(set) var isOn = false
    /// Why the last change did not happen, until one does or macOS says something else.
    @Published private(set) var problem: String?
    /// Why this copy cannot be started at login at all.
    let refusal: String?
    private let system: System

    init(system: System, refusal: String?) {
        self.system = system
        self.refusal = refusal
        read()
    }

    /// For the views drawn without an app behind them.
    static func unavailable() -> LoginStart {
        LoginStart(system: System(isOn: { false }, turn: { _ in }, openSystemSettings: {}), refusal: nil)
    }

    static func live() -> LoginStart {
        LoginStart(system: .live, refusal: refusal(for: Bundle.main.bundleURL))
    }

    var canChange: Bool { refusal == nil }

    /// Asks macOS again.
    func read() {
        guard canChange else { return }
        let now = system.isOn()
        if now != isOn {
            isOn = now
            problem = nil
        }
    }

    func set(_ on: Bool) {
        guard canChange else { return }
        problem = nil
        var reason: String?
        do { try system.turn(on) } catch { reason = error.localizedDescription }
        // What macOS says counts, not whether the call threw: turning off what is already off throws.
        isOn = system.isOn()
        if isOn != on {
            problem = Self.words(whenNotTurned: on, reason: reason)
        }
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
