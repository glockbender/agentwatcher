import AgentWatchCore
import AgentWatchCoreBridge
import Foundation

/// Finds Claude Code's own records of the processes it runs, `~/.claude/sessions/<pid>.json`.
/// What a record says and whose it is, the core reads (`ClaudeSessionRecord`).
///
/// Every folder Claude Code is run from keeps its own records — measured on Claude Code 2.1.294,
/// a Claude started with `CLAUDE_CONFIG_DIR` writes `sessions/<pid>.json` there and nothing
/// under `~/.claude` — so one directory per folder is read.
public enum ClaudeSessionRegistry {
    static func directory(inFolder folder: URL) -> URL {
        folder.appendingPathComponent(SessionFilesCore.claudeRecordsFolder, isDirectory: true)
    }

    /// The record of a running process in whichever of Claude's folders holds it, or in the
    /// first folder when none does: a process writes its record only in the folder it was
    /// started with, and a record not written yet is looked for where most of them are.
    ///
    /// Several folders can have the file: a process that died without removing its record leaves
    /// it, and its number is handed out again. The live process's own record is taken then, or
    /// the first one when none is its own. One file alone is not asked about its process, so a
    /// record that names no start still counts.
    /// - Parameter startTime: when the process with this number started, by the kernel.
    public static func recordURL(
        ofProcess processID: Int32, inFolders folders: [URL], startTime: (Int32) -> Date?
    ) -> URL? {
        let files = folders.map { file(of: processID, inFolder: $0) }
        let present = files.filter { FileManager.default.fileExists(atPath: $0.path) }
        guard present.count > 1 else {
            return present.first ?? files.first
        }
        return present.first { record(in: $0, ofLiveProcess: processID, startTime: startTime) != nil }
            ?? present.first
    }

    /// The record this live process wrote, in whichever folder it lies. A record whose process
    /// has gone, or whose number now belongs to somebody else, is no record.
    public static func record(
        ofLiveProcess processID: Int32, inFolders folders: [URL], startTime: (Int32) -> Date?
    ) -> ClaudeSessionRecord? {
        for folder in folders {
            let file = file(of: processID, inFolder: folder)
            if let record = record(in: file, ofLiveProcess: processID, startTime: startTime) {
                return record
            }
        }
        return nil
    }

    private static func file(of processID: Int32, inFolder folder: URL) -> URL {
        directory(inFolder: folder).appendingPathComponent("\(processID).json", isDirectory: false)
    }

    private static func record(
        in file: URL, ofLiveProcess processID: Int32, startTime: (Int32) -> Date?
    ) -> ClaudeSessionRecord? {
        (try? Data(contentsOf: file)).flatMap {
            ClaudeSessionRecord($0, ofLiveProcess: processID, startedAt: startTime(processID))
        }
    }

    /// The files these processes may have written — one listing per folder holding a dozen files,
    /// rather than a file looked up for every process on the machine. Beside every record Claude
    /// Code keeps a `<pid>.<hash>.key` file, which is not read.
    static func records(of processIDs: Set<Int32>, inFolders folders: [URL]) -> [ProcessSearch.Record] {
        folders.map(directory(inFolder:)).flatMap { directory in
            let names = (try? FileManager.default.contentsOfDirectory(atPath: directory.path)) ?? []
            return names.compactMap { name -> ProcessSearch.Record? in
                guard name.hasSuffix(".json"), let processID = Int32(name.dropLast(".json".count)),
                    processIDs.contains(processID),
                    let bytes = try? Data(contentsOf: directory.appendingPathComponent(name))
                else {
                    return nil
                }
                return ProcessSearch.Record(processID: processID, text: String(decoding: bytes, as: UTF8.self))
            }
        }
    }
}
