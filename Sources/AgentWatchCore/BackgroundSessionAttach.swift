import Foundation

/// Which Ghostty tab a press on a background session takes: the one already showing it, or a new
/// one. macOS only, because Ghostty is; what is typed, and which job it names, are the core's
/// (`background_session`).
///
/// Claude Code runs such a session inside `claude bg-spare`, under `claude bg-pty-host`, with
/// `launchd` above that — so there is no terminal tab anywhere to bring forward. What there is
/// instead is a door: `claude attach <job id>` shows the session in whatever terminal it is typed
/// into. `docs/agent-processes.md`, «Почему живой агент находится только у Claude».
public enum BackgroundSessionAttach {
    /// The Claude folder a record lies in, or `nil` when that is the default one, whose jobs a
    /// Claude Code with no folder named finds.
    public static func addedFolder(ofRecord record: URL, claudeHome: URL) -> URL? {
        let folder = record.deletingLastPathComponent().deletingLastPathComponent()
        return folder.path == claudeHome.path ? nil : folder
    }

    public enum Decision: Equatable, Sendable {
        /// A viewer of this job is on screen already: bring its terminal forward.
        case focus(terminalID: String)
        /// Open a new tab and type this line into it.
        case openTab(typing: String)
    }

    /// What one press does for a background session, given what Ghostty and the process list
    /// say.
    ///
    /// Pressing twice must not open the session twice. While a viewer runs, Ghostty titles its
    /// tab after the command it runs — measured as `claude attach 3345bfdf` — so a tab named
    /// exactly that, while such a process exists, is the session on screen already. Two such
    /// tabs are both right, unlike two tabs sharing a session's *name* (`GhosttyFocus` refuses
    /// those): the title carries the job id, so the one Ghostty lists first is taken rather
    /// than a third one opened — its list is in the order the tabs were opened, where a
    /// terminal's identifier is a UUID and orders nothing. A title with no process behind it
    /// is not trusted: a title outlives the program that set it, and a tab whose shell had sat
    /// idle for a day still carried a session's name. The promise reaches as far as Ghostty's
    /// tabs: a viewer somebody started in another terminal application is not seen from here,
    /// and a press opens a Ghostty one beside it.
    /// - Parameters:
    ///   - attach: the command that attaches to the job, with no folder named.
    ///   - line: the one to type, which names the folder of a job that is not in the default one.
    public static func decision(
        among terminals: [GhosttyTerminal], attach: String, line: String, viewerIsRunning: Bool
    ) -> Decision {
        // The title is the whole line as typed, so one that names a folder ends with the command.
        // That looser reading comes last: a tab where somebody typed `ssh host claude attach …`
        // ends the same way.
        let rules: [(String) -> Bool] = [{ $0 == line }, { $0 == attach }, { $0.hasSuffix(" " + attach) }]
        if viewerIsRunning {
            for fits in rules {
                if let viewer = terminals.first(where: {
                    fits($0.name.trimmingCharacters(in: .whitespacesAndNewlines))
                }) {
                    return .focus(terminalID: viewer.id)
                }
            }
        }
        return .openTab(typing: line)
    }
}
