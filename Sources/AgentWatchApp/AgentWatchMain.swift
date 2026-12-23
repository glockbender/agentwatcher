import AgentWatchCore
import AgentWatchIngress
import AppKit

@main
@MainActor
enum AgentWatchMain {
    static func main() {
        let arguments = CommandLine.arguments
        if arguments.dropFirst().first == "--git-hooks" {
            guard arguments.count == 5, let action = GitHookInstaller.Action(rawValue: arguments[2]),
                let source = AgentSource(rawValue: arguments[3]), arguments[4].hasPrefix("/")
            else {
                FileHandle.standardError.write(
                    Data(
                        "Usage: AgentWatch --git-hooks <status|install|remove> <claude|codex> <absolute-profile-folder>\n"
                            .utf8))
                exit(2)
            }
            do {
                let state = try GitHookInstaller(bundle: Bundle.main.bundleURL).apply(
                    action, source: source, profile: URL(fileURLWithPath: arguments[4], isDirectory: true))
                print(state.rawValue)
            } catch {
                FileHandle.standardError.write(Data((error.localizedDescription + "\n").utf8))
                exit(1)
            }
            return
        }
        let application = NSApplication.shared
        let singleInstanceCoordinator = SingleInstanceCoordinator()
        var launch = singleInstanceCoordinator.launch()
        if launch == .anotherCopyRuns {
            if activateExistingInstance(using: singleInstanceCoordinator) {
                return
            }
            // A copy that is quitting closes its socket before it lets go of the lock, so by now
            // there may be nobody left to hand this launch to.
            launch = singleInstanceCoordinator.launch()
        }
        switch launch {
        case .allowed:
            break
        case .anotherCopyRuns:
            say(
                "Agent Watch is already running",
                "It did not answer. If you do not see its widget or its menu bar icon, quit AgentWatch in Activity Monitor and open it again."
            )
            return
        case .folderUnavailable:
            let folder = AgentWatchPaths.supportDirectory()?.path ?? "~/Library/Application Support/AgentWatch"
            say(
                "Agent Watch cannot open its folder",
                "Check that you own this folder and can write to it, then open Agent Watch again:\n\((folder as NSString).abbreviatingWithTildeInPath)"
            )
            return
        }
        let delegate = AppDelegate(singleInstanceCoordinator: singleInstanceCoordinator)

        application.delegate = delegate
        application.setActivationPolicy(.accessory)
        application.run()
    }

    /// Without a word a launch that ends here looks like an app that does not open.
    private static func say(_ title: String, _ text: String) {
        NSApplication.shared.setActivationPolicy(.accessory)
        NSApplication.shared.activate(ignoringOtherApps: true)
        let alert = NSAlert()
        alert.messageText = title
        alert.informativeText = text
        alert.runModal()
    }

    private static func activateExistingInstance(using coordinator: SingleInstanceCoordinator) -> Bool {
        guard let socketURL = coordinator.socketURL() else {
            return false
        }
        return LocalControlSender.requestRevealExistingInstance(to: socketURL.path)
    }
}
