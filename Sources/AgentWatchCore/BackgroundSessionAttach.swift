import Foundation

/// Reaching a background session: the one row with no window of its own.
///
/// Claude Code runs such a session inside `claude bg-spare`, under `claude bg-pty-host`, with
/// `launchd` above that — so there is no terminal tab anywhere to bring forward, and the
/// process tree will never grow one. What there is instead is a door: `claude attach <job id>`
/// shows the session in whatever terminal it is typed into, and `Ctrl+Z` there drops back to
/// the shell with the session still running. So a click on the row opens a fresh terminal
/// tab and types that line, and the rules for what gets typed live here, where they can be
/// checked without a terminal, a disk or Ghostty.
///
/// The job identifier is not something the hooks carry: a session's own identifier reaches
/// this app redacted (ADR-0001), and the job id is a separate, shorter name
/// anyway — the one `claude agents` lists and `claude attach` takes. Claude Code writes it into
/// its own record of the process, `~/.claude/sessions/<pid>.json`, beside the session's kind and
/// name; that file is measured, not documented, so a record without the field is answered with
/// nothing rather than with a guess. `docs/agent-processes.md`,
/// «Почему живой агент находится только у Claude».
public enum BackgroundSessionAttach {
    /// Claude Code's own record of a running process, named after its process number.
    public static func sessionRecordURL(claudeHome: URL, agentProcessID: Int32) -> URL {
        claudeHome
            .appendingPathComponent("sessions", isDirectory: true)
            .appendingPathComponent("\(agentProcessID).json", isDirectory: false)
    }

    /// The record of a running process in whichever of Claude's folders holds it, or in the
    /// first folder when none does: a process writes its record only in the folder it was
    /// started with, and a record not written yet is looked for where most of them are.
    public static func sessionRecordURL(
        claudeFolders: [URL],
        agentProcessID: Int32,
        fileExists: (String) -> Bool = { FileManager.default.fileExists(atPath: $0) }
    ) -> URL? {
        let candidates = claudeFolders.map { sessionRecordURL(claudeHome: $0, agentProcessID: agentProcessID) }
        return candidates.first { fileExists($0.path) } ?? candidates.first
    }

    /// The Claude folder a record lies in, or `nil` when that is the default one, whose jobs a
    /// Claude Code with no folder named finds.
    public static func addedFolder(ofRecord record: URL, claudeHome: URL) -> URL? {
        let folder = record.deletingLastPathComponent().deletingLastPathComponent()
        return folder.path == claudeHome.path ? nil : folder
    }

    /// The job identifier in one such record, or `nil` when there is none worth typing.
    ///
    /// An interactive session has a record too and no `jobId` in it, which is the ordinary
    /// answer and not a fault. A value that is not a plain identifier is refused for the same
    /// reason `GhosttyFocus.isAddressableTerminalID` refuses one: it is about to be typed into
    /// a shell, and only a shape that cannot carry a command may go there.
    public static func jobID(inSessionRecord data: Data) -> String? {
        guard
            let document = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
            let jobID = document["jobId"] as? String,
            isAddressableJobID(jobID)
        else {
            return nil
        }
        return jobID
    }

    /// The terminal process that shows this job, or `nil` when no live one does.
    ///
    /// `/bg` does not free the terminal it was typed in: the interactive process stays, its own
    /// record names the job in `parkedJobId`, and the session is on screen right there — so
    /// that terminal is the session's window, and a click on the row belongs to it, not to a
    /// fresh tab with `claude attach`. Measured on Claude Code 2.1.269, and undocumented like
    /// the rest of the record: the docs speak of the terminal as freed, and of `parkedJobId` not
    /// at all.
    ///
    /// Only an interactive record counts. The job's own record names the job as `jobId` and
    /// is no viewer of itself. And only a live process: the file outlives its process, so a
    /// record alone says "showed it once", never "shows it now". The number is read as
    /// Claude Code writes it, a number, and in the quoted spelling older records used.
    /// - Parameter isProcessAlive: whether the process with this number is running, and is
    ///   the one the record is about — the record's own start time is passed along so a
    ///   number handed out again can be told from the original. `nil` when the record has
    ///   none.
    public static func viewerProcessID(
        ofJob jobID: String,
        inSessionRecords records: [Data],
        isProcessAlive: (Int32, Date?) -> Bool
    ) -> Int32? {
        for data in records {
            guard
                let record = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
                record["kind"] as? String == "interactive",
                record["parkedJobId"] as? String == jobID,
                let identity = ClaudeSessionRecord(record: record),
                isProcessAlive(identity.processID, identity.startedAt)
            else {
                continue
            }
            return identity.processID
        }
        return nil
    }

    /// Letters, digits, `_` and `-`, and nothing else — a shell reads none of those specially.
    /// Not starting with `-`, because `claude` would read that as an option rather than a job.
    public static func isAddressableJobID(_ id: String) -> Bool {
        guard !id.isEmpty, id.count <= 64, !id.hasPrefix("-") else {
            return false
        }
        return id.unicodeScalars.allSatisfy { scalar in
            scalar.properties.isASCIIHexDigit
                || ("a"..."z").contains(scalar) || ("A"..."Z").contains(scalar)
                || scalar == "_" || scalar == "-"
        }
    }

    public enum Decision: Equatable, Sendable {
        /// A viewer of this job is on screen already: bring its terminal forward.
        case focus(terminalID: String)
        /// Open a new tab and type this line into it.
        case openTab(typing: String)
        /// The identifier may not be typed anywhere.
        case decline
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
    /// - Parameter folder: the Claude folder the job is recorded in, `nil` for the default one.
    public static func decision(
        among terminals: [GhosttyTerminal],
        jobID: String,
        folder: URL? = nil,
        viewerIsRunning: Bool
    ) -> Decision {
        guard let attach = command(attaching: jobID), let line = command(attaching: jobID, in: folder) else {
            return .decline
        }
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

    /// What a terminal takes in one line before a shell reads it, `MAX_CANON`, in bytes.
    public static let longestLine = 1024

    /// The line typed into the new terminal, or `nil` for an identifier that may not be typed.
    ///
    /// `claude` by name rather than by path: the terminal runs the person's own shell, and
    /// their shell knows where their `claude` is — the agent's executable would only say which
    /// build the *session* runs, and attaching is a job for the current one.
    ///
    /// A job of another folder is known only to a Claude Code told of that folder: `claude agents`
    /// under one `CLAUDE_CONFIG_DIR` lists none of another's sessions, measured on Claude Code
    /// 2.1.354. The folder is named through `env`, because every shell runs it alike. `env` looks
    /// for a program, so a `claude` that is only an alias or a function of the shell is not found.
    /// - Parameter folder: the Claude folder the job is recorded in, `nil` for the default one.
    ///   One with a quote, a backslash, a `!` or a control character in its path is refused: the
    ///   line passes through a script and a shell, and each reads those in its own way (`tcsh`
    ///   expands a `!` even between single quotes). So is one too long for a terminal's line.
    public static func command(attaching jobID: String, in folder: URL? = nil) -> String? {
        guard isAddressableJobID(jobID) else {
            return nil
        }
        guard let folder else {
            return "claude attach \(jobID)"
        }
        let path = folder.path
        guard
            path.hasPrefix("/"),
            !path.unicodeScalars.contains(where: {
                "'\"\\!".unicodeScalars.contains($0) || CharacterSet.controlCharacters.contains($0)
                    || CharacterSet.newlines.contains($0)
            })
        else {
            return nil
        }
        let line = "env CLAUDE_CONFIG_DIR=\(ShellWord.quoted(path)) claude attach \(jobID)"
        return line.utf8.count < longestLine ? line : nil
    }
}
