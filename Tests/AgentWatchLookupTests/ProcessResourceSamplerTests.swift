import AgentWatchCore
import AgentWatchCoreBridge
import Foundation
import XCTest

@testable import AgentWatchLookup

/// The calls to the kernel behind a pass. Which processes a pass reads and whose they are is the
/// core's, with its cases in `native/lookup/tests/resource_sampler.rs` and
/// `native/core/tests/resource_attribution.rs`.
final class ProcessResourceSamplerTests: XCTestCase {
    private let moment = Date(timeIntervalSince1970: 2_000_000)
    private let desktopCodex =
        "/Applications/ChatGPT.app/Contents/Resources/codex-cli/CodexCLI.app/Contents/MacOS/codex"

    /// Everything a pass can ask of the kernel, over two passes: the core turns the answers into
    /// the sessions' figures, and what a process keeps for life is read of it once.
    func testAPassAsksTheKernelAndCountsWhatItSays() throws {
        let machine = FakeMachine([
            50: FakeProcess(parent: 1, name: "ChatGPT", path: "/Applications/ChatGPT.app/Contents/MacOS/ChatGPT"),
            500: FakeProcess(parent: 50, name: "codex", path: desktopCodex, arguments: [desktopCodex, "app-server"]),
            501: FakeProcess(parent: 500, name: "zsh", environment: ["CODEX_THREAD_ID": "thread-1"], footprint: 7),
            503: FakeProcess(parent: 500, name: "plata-mcp", workingDirectory: "/p/agent-watch"),
            100: FakeProcess(parent: 1, name: "claude", footprint: 200),
            101: FakeProcess(parent: 100, name: "plata-mcp", footprint: 160),
            200: FakeProcess(parent: 1, name: "node", environment: ["CLAUDE_CODE_SESSION_ID": "s"], footprint: 30),
            201: FakeProcess(parent: 200, name: "node", footprint: 4),
        ])
        var claude = SessionSnapshot(
            id: SessionSnapshot.id(
                source: .claude, sessionLabel: HookCaptureRedactor.label(forRawIdentifier: "s")),
            source: .claude, arrivalIndex: 0, lastObservedAt: moment)
        claude.agentProcessID = 100
        let thread = SessionSnapshot(
            id: SessionSnapshot.id(
                source: .codex, sessionLabel: HookCaptureRedactor.label(forRawIdentifier: "thread-1")),
            source: .codex, arrivalIndex: 1, lastObservedAt: moment, clientKind: .desktop)
        var sampler = ProcessResourceSampler(kernel: machine.kernel)

        let first = try XCTUnwrap(
            sampler.sample(rootProcessIDs: [100], sessions: [claude, thread], previous: nil, at: moment))

        XCTAssertEqual(first.sampledAt, moment)
        let parts = first.sessions[claude.id]?.parts.map { "\($0.part.name ?? $0.part.kind) \($0.usage.footprint)" }
        XCTAssertEqual(parts.map(Set.init), ["agent 200", "plata-mcp 160", "orphans 34"])
        XCTAssertNil(first.sessions[claude.id]?.cpuLoad)
        XCTAssertEqual(first.sessions[thread.id]?.total.footprint, 7)
        XCTAssertEqual(first.codexApplication?.footprint, 1 + 1 + 7 + 1)
        XCTAssertEqual(first.machineLine?.title, "Mac · 1.0 GB RAM")
        XCTAssertEqual(machine.reads(.folder, of: 503), 1)

        machine.spend(2, by: 100)
        let second = try XCTUnwrap(
            sampler.sample(
                rootProcessIDs: [100], sessions: [claude, thread], previous: first, at: moment.addingTimeInterval(5)))

        XCTAssertEqual(try XCTUnwrap(second.sessions[claude.id]?.cpuLoad), 0.4, accuracy: 0.001)
        for processID in [Int32(100), 101, 200, 500, 501] {
            XCTAssertLessThanOrEqual(machine.reads(.path, of: processID), 1, "\(processID)")
            XCTAssertLessThanOrEqual(machine.reads(.environment, of: processID), 1, "\(processID)")
        }
        XCTAssertEqual(machine.reads(.environment, of: 200), 1)
        XCTAssertEqual(machine.reads(.environment, of: 100), 0, "a row's tree is decided by the tree")
        XCTAssertEqual(machine.reads(.folder, of: 503), 1)
    }

    func testStartBufferHoldsArgumentsThenEnvironment() {
        var buffer: [UInt8] = []
        withUnsafeBytes(of: Int32(2)) { buffer.append(contentsOf: $0) }
        for word in ["/bin/x", "", "", "a", "", "K=V", "CLAUDE_CODE_SESSION_ID=abc", "", "", "executable_path=/bin/x"] {
            buffer.append(contentsOf: Array(word.utf8) + [0])
        }

        let parsed = AgentProcessLocator.parseStartBuffer(buffer)

        XCTAssertEqual(parsed.arguments, ["a", ""])
        XCTAssertEqual(parsed.environment, ["K=V", "CLAUDE_CODE_SESSION_ID=abc"])
    }

    func testLiveKernelReportsThisProcess() throws {
        let kernel = ProcessKernel.live
        let usage = try XCTUnwrap(kernel.usage(getpid()))
        let basics = try XCTUnwrap(kernel.basics(getpid()))

        XCTAssertGreaterThan(usage.footprint, 0)
        XCTAssertGreaterThan(usage.cpuTime, 0)
        XCTAssertEqual(basics.parentProcessID, getppid())
        XCTAssertEqual(basics.userID, getuid())
        let memory = try XCTUnwrap(kernel.machineMemory())
        XCTAssertGreaterThan(memory.physical, 0)
        XCTAssertGreaterThan(try XCTUnwrap(memory.used), 0)
        XCTAssertLessThanOrEqual(try XCTUnwrap(memory.used), memory.physical)
        let ticks = try XCTUnwrap(kernel.processorTicks())
        XCTAssertGreaterThan(ticks.total, ticks.busy)
        XCTAssertEqual(ticks.cores, ProcessInfo.processInfo.activeProcessorCount)
    }
}

private struct FakeProcess {
    var parent: Int32
    var name: String
    var user: uid_t = getuid()
    var startedAt: UInt64 = 1
    var path: String? = nil
    var arguments: [String]? = nil
    var environment: [String: String] = [:]
    var workingDirectory: String? = nil
    var footprint: UInt64 = 1
    var cpuTime: TimeInterval = 1
}

/// An invented machine, and a count of what was read of each process.
private final class FakeMachine: @unchecked Sendable {
    enum Read: Hashable { case path, environment, folder }
    private struct Key: Hashable {
        let read: Read
        let processID: Int32
    }

    private let lock = NSLock()
    private var processes: [Int32: FakeProcess]
    private var reads: [Key: Int] = [:]

    init(_ processes: [Int32: FakeProcess]) {
        self.processes = processes
    }

    func spend(_ seconds: TimeInterval, by processID: Int32) {
        lock.withLock { processes[processID]?.cpuTime += seconds }
    }

    func reads(_ read: Read, of processID: Int32) -> Int {
        lock.withLock { reads[Key(read: read, processID: processID)] ?? 0 }
    }

    private func process(_ processID: Int32, _ read: Read? = nil) -> FakeProcess? {
        lock.withLock {
            if let read {
                reads[Key(read: read, processID: processID), default: 0] += 1
            }
            return processes[processID]
        }
    }

    var kernel: ProcessKernel {
        ProcessKernel(
            listProcessIDs: { [self] in lock.withLock { Array(processes.keys) } },
            basics: { [self] processID in
                process(processID).map {
                    ResourceSampling.Process(
                        processID: processID, parentProcessID: $0.parent, userID: $0.user, startedAt: $0.startedAt,
                        name: $0.name)
                }
            },
            executablePath: { [self] in process($0, .path)?.path },
            arguments: { [self] in process($0)?.arguments },
            environmentValues: { [self] processID, names in
                process(processID, .environment)?.environment.filter { names.contains($0.key) } ?? [:]
            },
            workingDirectory: { [self] in process($0, .folder)?.workingDirectory },
            usage: { [self] in
                process($0).map {
                    ResourceSampling.Usage(
                        footprint: $0.footprint, resident: 1, cpuTime: $0.cpuTime, finishedChildrenCPUTime: 0)
                }
            },
            machineMemory: {
                MachineMemory(physical: 2 << 30, used: 1 << 30, swapUsed: 0, swapTotal: 0, pressure: .normal)
            },
            processorTicks: { nil },
            ownProcessID: 999_999,
            userID: getuid(),
            applicationFolders: ["/Applications/"]
        )
    }
}
