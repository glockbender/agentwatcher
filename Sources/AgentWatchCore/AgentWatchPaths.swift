import Foundation

/// The files Agent Watch keeps for itself, named in one place.
///
/// The app creates a socket and the hook sender goes looking for it — from another target,
/// in a process that starts and dies inside a second, with nothing connecting them but an
/// agreement about a name. That agreement belongs in one file, because a mismatch says
/// nothing: hooks are fail-open by design, so nothing errors, nothing is logged, and the
/// widget simply sits empty — which is the one state the app is built to tell apart from
/// good news.
public enum AgentWatchPaths {
    public static let developmentBundleIdentifier = "com.glockbender.agentwatch.dev"

    /// The hook sender, which has no bundle identifier, learns the same thing when it is built
    /// (`AGENT_WATCH_BUNDLE`, `native/sender`).
    public static let isDevelopmentBuild = Bundle.main.bundleIdentifier == developmentBundleIdentifier

    /// Everything the app keeps lives under this one folder.
    ///
    /// - Parameter applicationSupport: the enclosing directory, taken as a parameter so a
    ///   test can put it somewhere that is not the running person's Application Support.
    public static func supportDirectory(
        inApplicationSupport applicationSupport: URL, development: Bool = isDevelopmentBuild
    ) -> URL {
        applicationSupport.appendingPathComponent(development ? "AgentWatch Dev" : "AgentWatch", isDirectory: true)
    }

    /// The user's own Application Support folder, or `nil` when the system will not name one.
    ///
    /// A debug build takes `AGENT_WATCH_SUPPORT_DIR` instead when it is set. That is what lets
    /// a test copy run beside the real one: everything the app keeps hangs off this folder —
    /// the socket, the lock beside it, the settings, the remembered sessions — so one
    /// substitution moves all of it, and the two copies never compete for the same socket.
    /// A release build ignores the variable entirely: a stray value in somebody's environment
    /// would hide their settings with no way to tell why.
    public static func applicationSupportDirectory(fileManager: FileManager = .default) -> URL? {
        if let testSupportFolder {
            return URL(fileURLWithPath: testSupportFolder, isDirectory: true)
        }
        return fileManager.urls(for: .applicationSupportDirectory, in: .userDomainMask).first
    }

    /// Whether this is a test copy, which runs beside the installed one on a folder of its own.
    public static var isTestCopy: Bool { testSupportFolder != nil }

    private static var testSupportFolder: String? {
        #if DEBUG
            let sandbox = ProcessInfo.processInfo.environment["AGENT_WATCH_SUPPORT_DIR"]
            if let sandbox, !sandbox.isEmpty { return sandbox }
        #endif
        return nil
    }

    /// The home folder each agent keeps its own folder in by default.
    ///
    /// A debug build takes `AGENT_WATCH_HOME_DIR` instead when it is set, for the reason
    /// `AGENT_WATCH_SUPPORT_DIR` exists: a test copy that installs hooks must install them into
    /// a scratch home, not into the agents a person is working with. `HOME` cannot stand in for
    /// it — Foundation names the account's home whatever the environment says (measured on
    /// macOS 15.3), while both agents follow `HOME`. A release build ignores the variable for
    /// the same reason it ignores the other one.
    public static func homeDirectory(fileManager: FileManager = .default) -> URL {
        #if DEBUG
            let sandbox = ProcessInfo.processInfo.environment["AGENT_WATCH_HOME_DIR"]
            if let sandbox, !sandbox.isEmpty {
                return URL(fileURLWithPath: sandbox, isDirectory: true)
            }
        #endif
        if isDevelopmentBuild {
            let support =
                supportDirectory(fileManager: fileManager)
                ?? supportDirectory(
                    inApplicationSupport: fileManager.homeDirectoryForCurrentUser.appendingPathComponent(
                        "Library/Application Support"))
            return support.appendingPathComponent("Home", isDirectory: true)
        }
        return fileManager.homeDirectoryForCurrentUser
    }

    /// Agent Watch's own folder under the user's Application Support, or `nil` when the
    /// system will not name one.
    ///
    /// The two steps above in one, because eleven callers were taking them by hand and each
    /// copy is a chance to take only the first — which is how the debug substitution of this
    /// folder ended up honoured by ten places and skipped by the eleventh.
    public static func supportDirectory(fileManager: FileManager = .default) -> URL? {
        applicationSupportDirectory(fileManager: fileManager)
            .map { supportDirectory(inApplicationSupport: $0) }
    }

    /// The socket the running instance listens on and a hook expects to find. One name,
    /// because one Agent Watch runs at a time — the lock beside it is what guarantees that.
    ///
    /// Takes Agent Watch's own folder rather than the one enclosing it, because that is the
    /// folder callers already hold — and it is the one a test can replace.
    public static func socketURL(inDirectory directory: URL) -> URL {
        directory.appendingPathComponent("agent-watch.sock", isDirectory: false)
    }
}
