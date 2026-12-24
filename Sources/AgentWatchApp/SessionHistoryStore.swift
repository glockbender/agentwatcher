import AgentWatchCore
import AgentWatchCoreBridge
import Foundation

/// The sessions the last launch knew about, so a restart does not start from an empty widget.
///
/// Kept in a file beside `agents-heard.json` and for the same reason: the `UserDefaults`
/// domain depends on how the app was launched — one name inside the bundle, another under
/// `swift run` — so a memory kept there would be lost on every switch between an installed
/// copy and a development build.
///
/// The core says what of each session is written and when (`MemoryFilesCore`), so the file holds
/// no phase but a wait for a person, no open call and no fault. That is what its name means: not
/// what the sessions are doing, but what would be restored if the app started now.
@MainActor
final class SessionHistoryStore {
    /// Nil also when the core did not read the file that is there: nothing is written over a
    /// memory nobody read.
    private let fileURL: URL?
    /// What the core last wrote with, handed back with each list.
    private var written: MemoryFilesCore.Written?

    /// What the previous launch left behind, read once at startup.
    let remembered: [SessionSnapshot]

    /// Which session each running agent process belonged to, as the last launch heard it.
    ///
    /// Kept apart from the sessions because it outlives them: a row leaves this file when it
    /// is dismissed or swept, and its agent goes on running. The pairing is what lets the
    /// next launch recognise that process instead of putting up a nameless row for it.
    let rememberedAgentProcesses: [RememberedAgentProcess]

    /// - Parameter directoryURL: where the file lives. Given only by tests, which must not
    ///   write into the running user's Application Support.
    init(fileManager: FileManager = .default, directoryURL: URL? = nil) {
        let directory =
            directoryURL
            ?? AgentWatchPaths.supportDirectory()
        let file = directory?.appendingPathComponent("sessions-remembered.json")
        let data = file.flatMap { fileManager.contents(atPath: $0.path) }
        let memory = data.flatMap(MemoryFilesCore.readSessionMemory)
        fileURL = data != nil && memory == nil ? nil : file
        remembered = memory?.sessions ?? []
        rememberedAgentProcesses = memory?.agentProcesses ?? []
    }

    /// Takes the current session list and keeps the file in step with it.
    ///
    /// A session appearing or leaving is written at once, because that is the answer the next
    /// launch reads: a restart a moment after a session ended must not bring it back, and one
    /// a moment after a session began must not lose it. Everything else — an age, a model, a
    /// context count — waits for the window, since being a minute behind on those costs a
    /// restored row a minute of apparent silence and nothing more.
    ///
    /// A session entering or leaving a wait counts as the first kind, not the second. It is
    /// the one part of a phase the file keeps at all, nothing else can bring it back, and
    /// waiting out the window would lose it in exactly the case a restart cares about — the
    /// app going away moments after the session started waiting for its person.
    /// - Parameter awaiting: waits the engine is still checking. They live in memory only,
    ///   so a write made while one is open has to carry it.
    /// - Parameter agentProcesses: which session each live agent process is. A pairing
    ///   appearing or being forgotten is the first kind of change too — it is about a process
    ///   that is running right now, and quitting a second later must not lose it.
    ///
    /// The core decides and spells the file. A list it does not answer for is not written, and
    /// the next one is weighed against the last write as before.
    func update(
        _ sessions: [SessionSnapshot],
        awaiting: [String: SessionHistory.RememberedWait] = [:],
        agentProcesses: [RememberedAgentProcess] = [],
        at moment: Date
    ) {
        guard
            let answer = MemoryFilesCore.sessionMemoryWrite(
                sessions: sessions, awaiting: awaiting, agentProcesses: agentProcesses, at: moment, written: written)
        else { return }
        written = answer.written
        if let file = answer.file {
            write(Data(file.utf8))
        }
    }

    private func write(_ data: Data) {
        guard let fileURL else {
            return
        }
        // Fail open like every other write here: losing this costs an empty widget for one
        // restart, and it must never cost an event.
        try? data.write(to: fileURL, options: .atomic)
    }
}
