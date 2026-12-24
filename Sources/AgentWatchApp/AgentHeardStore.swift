import AgentWatchCore
import AgentWatchCoreBridge
import Foundation

/// Which of an agent's folders a fact about its hooks is about.
///
/// The default folder is a case of its own rather than a label like the others, because it is
/// what every fact meant before folders were told apart — a file written then still reads the
/// same — and because a sender that names no folder ran from it.
enum HeardFolder: Hashable {
    case `default`
    /// A folder a person listed, by `AgentFolders.label(of:)`.
    case listed(label: String)

    /// The label the core is told, `nil` for the default folder.
    var label: String? {
        switch self {
        case .default: nil
        case let .listed(label): label
        }
    }
}

/// When Agent Watch last had anything from each agent's folders.
///
/// One question this answers and nothing else can: whether an installation has ever worked.
/// Hook records on disk say what a configuration asks for, not what an agent does with it —
/// Codex skips a hook it has not been told to trust, so the records sit there complete and
/// silent, and from the outside that is identical to an agent nobody used today. Kept per
/// folder because Codex asks for that trust in every folder separately: one folder reporting
/// says nothing about another.
///
/// Kept in a file rather than `UserDefaults` because the defaults domain depends on how the
/// app was launched: one name inside the bundle, another under `swift run`. A memory kept
/// there would reset on every switch between an installed copy and a development build, and
/// the app would report a broken installation that works.
///
/// What the file says and when it is worth a write are the core's rules (`agents_heard`), asked
/// through the bridge with the form held here; the bytes written are the core's too. A change it
/// does not answer is neither held nor written.
@MainActor
final class AgentHeardStore {
    /// Nil also when the core did not read the file that is there: nothing is written over a
    /// memory nobody read.
    private let fileURL: URL?
    /// Seconds since 1970, as the file holds them.
    private var heard: [String: Double]
    private var installed: Set<String>
    /// Hears every write, for the fixture.
    var onWrite: ((Data) -> Void)?

    /// The form held, as the core reads it.
    var document: ToolingCore.HeardDocument {
        ToolingCore.HeardDocument(heard: heard, installed: installed.sorted())
    }

    /// - Parameter directoryURL: where the file lives. Given only by tests, which must not
    ///   write into the running user's Application Support.
    init(fileManager: FileManager = .default, directoryURL: URL? = nil) {
        let directory =
            directoryURL
            ?? AgentWatchPaths.supportDirectory()
        let file = directory?.appendingPathComponent("agents-heard.json")
        let data = file.flatMap { fileManager.contents(atPath: $0.path) }
        let document = data.flatMap(ToolingCore.readAgentsHeard)
        fileURL = data != nil && document == nil ? nil : file
        heard = document?.heard ?? [:]
        installed = Set(document?.installed ?? [])
    }

    /// What is known about the records in one of this agent's folders ever having run.
    func delivery(for source: AgentSource, folder: HeardFolder = .default) -> HookDelivery {
        ToolingCore.delivery(document, source: source, label: folder.label) ?? .unknown
    }

    /// Whether anything at all has arrived from this agent, from any of its folders.
    func hasHeard(from source: AgentSource) -> Bool {
        ToolingCore.hasHeard(document, from: source) ?? false
    }

    /// Records that Agent Watch installed hooks into this folder itself, which is what makes a
    /// later silence worth reporting.
    func recordInstall(_ source: AgentSource, folder: HeardFolder = .default) {
        change(.recordInstall(source, label: folder.label))
    }

    /// Gives the claim up again, because records a person restores by hand are not ours to
    /// report on.
    func forgetInstall(_ source: AgentSource, folder: HeardFolder = .default) {
        change(.forgetInstall(source, label: folder.label))
    }

    /// Records that something arrived from this agent's folder.
    ///
    /// Called for every event, including one the app could not understand: an event it refused
    /// still crossed the socket, which is exactly the thing being remembered here.
    func record(_ source: AgentSource, folder: HeardFolder = .default, at moment: Date) {
        change(.record(source, label: folder.label, at: moment))
    }

    /// Asks the core for a change and holds its answer.
    private func change(_ edit: ToolingCore.HeardEdit) {
        guard let answer = ToolingCore.changeAgentsHeard(document, edit) else { return }
        heard = answer.document.heard
        installed = Set(answer.document.installed)
        if answer.write {
            write(Data(answer.file.utf8))
        }
    }

    private func write(_ data: Data) {
        onWrite?(data)
        guard let fileURL else {
            return
        }
        // Fail open like every other write here. Losing this costs one wrong sentence in a
        // menu, and it must never cost an event.
        try? data.write(to: fileURL, options: .atomic)
    }
}
