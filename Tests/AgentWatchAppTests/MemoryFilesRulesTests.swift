import AgentWatchCoreBridge
import Foundation
import XCTest

@testable import AgentWatchApp
@testable import AgentWatchCore

/// The two memory files asked of the core (`MemoryFilesCore`): when the session memory is written
/// again, given what it said of the last write, and what a file read back holds.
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
        /// Whether the file is written at this step.
        let writes: Bool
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
            Step(label: "a launch's first list", sessions: [a], at: 100, writes: true),
            Step(label: "an age within the minute", sessions: [aged], at: 130, writes: false),
            Step(label: "just before the minute", sessions: [aged], at: 159.5, writes: false),
            Step(label: "the minute", sessions: [aged], at: 160, writes: true),
            Step(
                label: "a session joins", sessions: [aged, session("codex-b", .idle, heard: 1)], at: 160.5,
                writes: true),
            Step(
                label: "a phase the file does not keep", sessions: [aged, session("codex-b", .executing, heard: 1)],
                at: 160.75, writes: false),
            Step(label: "a Codex question opens", sessions: [aged, codex], at: 161, writes: true),
            Step(label: "a wait begins", sessions: [waiting, codex], at: 162, writes: true),
            Step(label: "a second dialog", sessions: [twoDialogs, codex], at: 162.5, writes: true),
            Step(
                label: "a remembered wait under check", sessions: [twoDialogs, codex], awaiting: ["a": wait], at: 163,
                writes: true),
            Step(
                label: "a process pairing", sessions: [twoDialogs, codex], awaiting: ["a": wait], processes: [pairing],
                at: 163.5, writes: true),
            Step(
                label: "nothing new", sessions: [twoDialogs, codex], awaiting: ["a": wait], processes: [pairing],
                at: 164, writes: false),
            Step(
                label: "a clock set back", sessions: [twoDialogs, codex], awaiting: ["a": wait], processes: [pairing],
                at: 20, writes: true),
            Step(
                label: "a session closes", sessions: [session("a", .sessionClosed, heard: 21), codex],
                processes: [pairing], at: 21, writes: true),
            Step(label: "the list empties", sessions: [], at: 21.5, writes: true),
        ]
    }

    func testTheSessionMemoryIsWrittenWhenWhatItHoldsChanged() throws {
        var written: MemoryFilesCore.Written?
        for step in steps() {
            let answer = try XCTUnwrap(
                MemoryFilesCore.sessionMemoryWrite(
                    sessions: step.sessions, awaiting: step.awaiting, agentProcesses: step.processes,
                    at: Date(timeIntervalSinceReferenceDate: step.at), written: written), step.label)
            written = answer.written
            XCTAssertEqual(answer.file != nil, step.writes, step.label)
            guard let file = answer.file else {
                continue
            }
            let read = try XCTUnwrap(MemoryFilesCore.readSessionMemory(Data(file.utf8)), step.label)
            XCTAssertEqual(read.agentProcesses, step.processes, step.label)
            let kept = step.sessions.filter { $0.phase != .sessionClosed }
            XCTAssertEqual(read.sessions.map(\.id), kept.map(\.id), step.label)
            XCTAssertEqual(read.sessions.map(\.lastObservedAt), kept.map(\.lastObservedAt), step.label)
            for (record, session) in zip(read.sessions, kept) {
                XCTAssertEqual(
                    record.unansweredDialogs, step.awaiting[session.id]?.dialogs ?? session.unansweredDialogs,
                    "\(step.label), \(session.id)")
            }
        }
    }

    /// What is not a memory file reads as an empty one; a file from before the pairings were kept
    /// reads with none.
    func testWhatIsNotTheFileReadsAsAnEmptyOne() throws {
        for text in ["", "not json", "{\"sessions\": 3}", "[]"] {
            let read = try XCTUnwrap(MemoryFilesCore.readSessionMemory(Data(text.utf8)), text)
            XCTAssertEqual(read.sessions, [], text)
            XCTAssertEqual(read.agentProcesses, [], text)
            XCTAssertEqual(MemoryFilesCore.readResourceHistory(Data(text.utf8)), [:], text)
        }
        let old = Data("{\"sessions\": []}".utf8)
        XCTAssertEqual(try XCTUnwrap(MemoryFilesCore.readSessionMemory(old)).agentProcesses, [])
    }

    func testTheResourceFileReadsBackAsItWasWritten() throws {
        let records = [
            "a": SessionResourceRecord(
                peakFootprint: 1_234_567_890, cpuTime: 12.5, lastSeenAt: Date(timeIntervalSinceReferenceDate: 100)),
            "codex:b": SessionResourceRecord(
                peakFootprint: 0, cpuTime: 0, lastSeenAt: Date(timeIntervalSinceReferenceDate: -1.5)),
        ]
        for written in [records, [:]] {
            let file = try XCTUnwrap(MemoryFilesCore.resourceHistoryFile(written))
            XCTAssertEqual(MemoryFilesCore.readResourceHistory(Data(file.utf8)), written)
        }
    }
}
