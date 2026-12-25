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

    /// The record of a running process in whichever of Claude's folders holds it. Which one of
    /// several counts, the core says (`ClaudeSessionRecord::choose`).
    /// - Parameter startTime: when the process with this number started, by the kernel.
    public static func recordURL(
        ofProcess processID: Int32, inFolders folders: [URL], startTime: (Int32) -> Date?
    ) -> URL? {
        guard let name = SessionFilesCore.claudeRecordName(ofProcess: processID) else { return nil }
        let present = folders.compactMap { folder -> (file: URL, bytes: Data)? in
            let file = directory(inFolder: folder).appendingPathComponent(name, isDirectory: false)
            return (try? Data(contentsOf: file)).map { (file, $0) }
        }
        guard !present.isEmpty,
            let place = SessionFilesCore.claudeRecord(
                among: present.map(\.bytes), ofProcess: processID, startedAt: startTime(processID)),
            present.indices.contains(place)
        else { return nil }
        return present[place].file
    }

    /// The record this live process wrote, in whichever folder it lies. A record whose process
    /// has gone, or whose number now belongs to somebody else, is no record.
    public static func record(
        ofLiveProcess processID: Int32, inFolders folders: [URL], startTime: (Int32) -> Date?
    ) -> ClaudeSessionRecord? {
        guard let file = recordURL(ofProcess: processID, inFolders: folders, startTime: startTime) else { return nil }
        return (try? Data(contentsOf: file)).flatMap {
            ClaudeSessionRecord($0, ofLiveProcess: processID, startedAt: startTime(processID))
        }
    }

    /// The files these processes may have written — one listing per folder holding a dozen files,
    /// rather than a file looked up for every process on the machine. Beside every record Claude
    /// Code keeps a `<pid>.<hash>.key` file, which is not read.
    static func records(of processIDs: Set<Int32>, inFolders folders: [URL]) -> [ProcessSearch.Record] {
        folders.map(directory(inFolder:)).flatMap { directory -> [ProcessSearch.Record] in
            let names = (try? FileManager.default.contentsOfDirectory(atPath: directory.path)) ?? []
            return zip(names, SessionFilesCore.claudeRecordProcesses(ofFiles: names)).compactMap {
                name, process -> ProcessSearch.Record? in
                guard let processID = process, processIDs.contains(processID),
                    let bytes = try? Data(contentsOf: directory.appendingPathComponent(name))
                else {
                    return nil
                }
                return ProcessSearch.Record(processID: processID, text: String(decoding: bytes, as: UTF8.self))
            }
        }
    }
}
