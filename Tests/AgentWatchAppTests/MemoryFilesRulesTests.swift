import AgentWatchCoreBridge
import Foundation
import XCTest

@testable import AgentWatchApp
@testable import AgentWatchCore

/// The two memory files asked of the core (`MemoryFilesCore`) against the Swift copies the app
/// keeps for when it is silent: when the session memory is written, what each file says, and
/// what a file read back holds.
///
/// Every moment here is a whole or half second, which a double holds exactly, so a file read
/// back compares equal to the list written.
final class MemoryFilesRulesTests: XCTestCase {
    private struct Step {
        let label: String
        var sessions: [SessionSnapshot]
        var awaiting: [String: SessionHistory.RememberedWait] = [:]
        var processes: [RememberedAgentProcess] = []
        let at: TimeInterval
    }

    private func session(_ id: String, _ phase: SessionPhase, heard: TimeInterval) -> SessionSnapshot {
        SessionSnapshot(
            id: id, source: id.hasPrefix("codex") ? .codex : .claude, arrivalIndex: 0, title: "Title \(id)",
            projectName: "agent-watch", phase: phase, lastObservedAt: Date(timeIntervalSinceReferenceDate: heard),
            clientKind: .cli)
    }

    private func steps() -> [Step] {
        let a = session("a", .executing, heard: 50)
        var waiting = session("a", .waitingForUser, heard: 162)
        waiting.awaitedDialogs = [AwaitedDialog(activityID: "call-1", kind: .approval)]
        var twoDialogs = waiting
        twoDialogs.awaitedDialogs = [
            AwaitedDialog(activityID: "call-1", kind: .approval),
            AwaitedDialog(agentID: "sub-1", activityID: "call-1", kind: .selection),
        ]
        var codex = session("codex-b", .executing, heard: 1)
        codex.pendingCodexQuestions = ["q-1": Date(timeIntervalSinceReferenceDate: 163)]
        let wait = SessionHistory.RememberedWait(
            dialogs: [AwaitedDialog(activityID: "call-9")], observedAt: Date(timeIntervalSinceReferenceDate: 40),
            codexQuestions: ["q-2": Date(timeIntervalSinceReferenceDate: 41)])
        let pairing = RememberedAgentProcess(
            source: .claude, processID: 4242, startedAt: Date(timeIntervalSinceReferenceDate: 10), sessionLabel: "lbl")
        var aged = a
        aged.lastObservedAt = Date(timeIntervalSinceReferenceDate: 120)
        return [
            Step(label: "a launch's first list", sessions: [a], at: 100),
            Step(label: "an age within the minute", sessions: [aged], at: 130),
            Step(label: "just before the minute", sessions: [aged], at: 159.5),
            Step(label: "the minute", sessions: [aged], at: 160),
            Step(label: "a session joins", sessions: [aged, session("codex-b", .idle, heard: 1)], at: 160.5),
            Step(
                label: "a phase the file does not keep", sessions: [aged, session("codex-b", .executing, heard: 1)],
                at: 160.75),
            Step(label: "a Codex question opens", sessions: [aged, codex], at: 161),
            Step(label: "a wait begins", sessions: [waiting, codex], at: 162),
            Step(label: "a second dialog", sessions: [twoDialogs, codex], at: 162.5),
            Step(
                label: "a remembered wait under check", sessions: [twoDialogs, codex], awaiting: ["a": wait], at: 163),
            Step(
                label: "a process pairing", sessions: [twoDialogs, codex], awaiting: ["a": wait], processes: [pairing],
                at: 163.5),
            Step(
                label: "nothing new", sessions: [twoDialogs, codex], awaiting: ["a": wait], processes: [pairing],
                at: 164),
            Step(
                label: "a clock set back", sessions: [twoDialogs, codex], awaiting: ["a": wait], processes: [pairing],
                at: 20),
            Step(
                label: "a session closes", sessions: [session("a", .sessionClosed, heard: 21), codex],
                processes: [pairing], at: 21),
            Step(label: "the list empties", sessions: [], at: 21.5),
        ]
    }

    func testTheSessionMemoryIsWrittenWhenTheAppWroteIt() throws {
        var written: MemoryFilesCore.Written?
        var identities: Set<String> = []
        var lastWriteAt: Date?
        for step in steps() {
            let moment = Date(timeIntervalSinceReferenceDate: step.at)
            let answer = try XCTUnwrap(
                MemoryFilesCore.sessionMemoryWrite(
                    sessions: step.sessions, awaiting: step.awaiting, agentProcesses: step.processes, at: moment,
                    written: written), step.label)
            written = answer.written
            let records = SessionHistory.records(of: step.sessions, awaiting: step.awaiting)
            let now = SessionHistoryStore.identities(of: records, pairedWith: step.processes)
            let swiftWrites = SessionHistoryStore.unansweredShouldWrite(
                now, written: identities, lastWriteAt: lastWriteAt, at: moment)
            if swiftWrites {
                identities = now
                lastWriteAt = moment
            }
            XCTAssertEqual(answer.file != nil, swiftWrites, step.label)
            guard let file = answer.file else {
                continue
            }
            let expected = SessionHistoryStore.Document(sessions: records, agentProcesses: step.processes)
            XCTAssertEqual(SessionHistoryStore.unansweredRead(Data(file.utf8)), expected, step.label)
            let swiftFile = try XCTUnwrap(SessionHistoryStore.unansweredFile(records, agentProcesses: step.processes))
            let read = try XCTUnwrap(MemoryFilesCore.readSessionMemory(swiftFile), step.label)
            XCTAssertEqual(read.sessions, records, step.label)
            XCTAssertEqual(read.agentProcesses, step.processes, step.label)
        }
    }

    /// What is not a memory file reads as an empty one, as the Swift copy reads it; a file from
    /// before the pairings were kept reads with none.
    func testWhatIsNotTheFileReadsAsAnEmptyOne() throws {
        for bytes in [Data(), Data("not json".utf8), Data("{\"sessions\": 3}".utf8), Data("[]".utf8)] {
            let read = try XCTUnwrap(MemoryFilesCore.readSessionMemory(bytes))
            let swift = SessionHistoryStore.unansweredRead(bytes)
            XCTAssertEqual(read.sessions, swift.sessions)
            XCTAssertEqual(read.agentProcesses, swift.agentProcesses ?? [])
            XCTAssertEqual(
                try XCTUnwrap(MemoryFilesCore.readResourceHistory(bytes)), ResourceHistoryStore.unansweredRead(bytes))
        }
        let old = Data("{\"sessions\": []}".utf8)
        XCTAssertEqual(try XCTUnwrap(MemoryFilesCore.readSessionMemory(old)).agentProcesses, [])
    }

    func testTheResourceFileSaysWhatTheAppWrote() throws {
        let records = [
            "a": SessionResourceRecord(
                peakFootprint: 1_234_567_890, cpuTime: 12.5, lastSeenAt: Date(timeIntervalSinceReferenceDate: 100)),
            "codex:b": SessionResourceRecord(
                peakFootprint: 0, cpuTime: 0, lastSeenAt: Date(timeIntervalSinceReferenceDate: -1.5)),
        ]
        let file = try XCTUnwrap(MemoryFilesCore.resourceHistoryFile(records))
        XCTAssertEqual(ResourceHistoryStore.unansweredRead(Data(file.utf8)), records)
        let swiftFile = try XCTUnwrap(ResourceHistoryStore.unansweredFile(records))
        XCTAssertEqual(try XCTUnwrap(MemoryFilesCore.readResourceHistory(swiftFile)), records)
        XCTAssertEqual(try XCTUnwrap(MemoryFilesCore.resourceHistoryFile([:])).isEmpty, false)
    }
}
