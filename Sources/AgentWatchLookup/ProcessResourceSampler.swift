import AgentWatchCore
import AgentWatchCoreBridge
import Darwin
import Foundation

/// What the agents' sessions cost, read from the kernel.
///
/// Which processes a pass reads and which session each belongs to is the core's to say
/// (`ResourceSampling`); this asks the machine. A value, so a pass can run off the main thread
/// with the sampler handed over and back.
public struct ProcessResourceSampler: Sendable {
    private let kernel: ProcessKernel
    private var sampling = ResourceSampling()

    public init() {
        self.init(kernel: .live)
    }

    init(kernel: ProcessKernel) {
        self.kernel = kernel
    }

    /// One pass over the machine, or `nil` when the core gave no report of it.
    ///
    /// - Parameter rootProcessIDs: the agent processes of the rows that are still open.
    public mutating func sample(
        rootProcessIDs: Set<Int32>, sessions: [SessionSnapshot], previous: ResourceReport?, at moment: Date
    ) -> ResourceReport? {
        let machine = ResourceSampling.Machine(
            processes: kernel.listProcessIDs().compactMap(kernel.basics), ownProcessID: kernel.ownProcessID,
            userID: kernel.userID, applicationFolders: kernel.applicationFolders, memory: kernel.machineMemory(),
            processor: kernel.processorTicks())
        return sampling.sample(
            machine,
            kernel: ResourceSampling.Kernel(
                path: kernel.executablePath, arguments: kernel.arguments, environment: kernel.environmentValues,
                folder: kernel.workingDirectory, usage: kernel.usage),
            rootProcessIDs: rootProcessIDs, sessions: sessions, previous: previous, at: moment)
    }
}

/// The kernel, as functions a test can replace.
struct ProcessKernel: Sendable {
    var listProcessIDs: @Sendable () -> [Int32]
    var basics: @Sendable (Int32) -> ResourceSampling.Process?
    var executablePath: @Sendable (Int32) -> String?
    var arguments: @Sendable (Int32) -> [String]?
    var environmentValues: @Sendable (Int32, Set<String>) -> [String: String]
    var workingDirectory: @Sendable (Int32) -> String?
    var usage: @Sendable (Int32) -> ResourceSampling.Usage?
    var machineMemory: @Sendable () -> MachineMemory?
    var processorTicks: @Sendable () -> ProcessorTicks?
    var ownProcessID: Int32
    var userID: uid_t
    /// Where installed applications live, each ending in a slash.
    var applicationFolders: [String]

    static let live = ProcessKernel(
        listProcessIDs: { AgentProcessScanner.allProcessIDs() },
        basics: { liveBasics(of: $0) },
        executablePath: { AgentProcessLocator.executablePath(for: $0) },
        arguments: { AgentProcessLocator.commandArguments(of: $0) },
        environmentValues: { AgentProcessLocator.environmentValues(of: $0, named: $1) },
        workingDirectory: { AgentProcessLocator.workingDirectoryPath(of: $0) },
        usage: { liveUsage(of: $0) },
        machineMemory: { liveMachineMemory() },
        processorTicks: { liveProcessorTicks() },
        ownProcessID: getpid(),
        userID: getuid(),
        applicationFolders: [
            "/Applications/", "/System/Applications/",
            FileManager.default.homeDirectoryForCurrentUser.appendingPathComponent("Applications").path + "/",
        ]
    )

    private static func liveBasics(of processID: Int32) -> ResourceSampling.Process? {
        var info = proc_bsdinfo()
        let size = Int32(MemoryLayout<proc_bsdinfo>.size)
        guard proc_pidinfo(processID, PROC_PIDTBSDINFO, 0, &info, size) == size else {
            return nil
        }
        let commandName = withUnsafeBytes(of: &info.pbi_comm) { bytes in
            String(decoding: bytes.prefix { $0 != 0 }, as: UTF8.self)
        }
        return ResourceSampling.Process(
            processID: processID,
            parentProcessID: Int32(bitPattern: info.pbi_ppid),
            userID: info.pbi_uid,
            startedAt: info.pbi_start_tvsec * 1_000_000 + info.pbi_start_tvusec,
            name: commandName
        )
    }

    /// `proc_pid_rusage`, which answers for any process of the same user without root.
    ///
    /// Its times are in Mach ticks, not nanoseconds: on Apple silicon one tick is 125/3 ns,
    /// so a figure read as nanoseconds is 41 times too small.
    private static func liveUsage(of processID: Int32) -> ResourceSampling.Usage? {
        var info = rusage_info_v6()
        let result = withUnsafeMutablePointer(to: &info) { pointer in
            pointer.withMemoryRebound(to: rusage_info_t?.self, capacity: 1) {
                proc_pid_rusage(processID, RUSAGE_INFO_V6, $0)
            }
        }
        guard result == 0 else {
            return nil
        }
        return ResourceSampling.Usage(
            footprint: info.ri_phys_footprint,
            resident: info.ri_resident_size,
            cpuTime: seconds(fromTicks: info.ri_user_time + info.ri_system_time),
            finishedChildrenCPUTime: seconds(fromTicks: info.ri_child_user_time + info.ri_child_system_time)
        )
    }

    private static let nanosecondsPerTick: Double = {
        var timebase = mach_timebase_info_data_t()
        mach_timebase_info(&timebase)
        return Double(timebase.numer) / Double(timebase.denom)
    }()

    private static func seconds(fromTicks ticks: UInt64) -> TimeInterval {
        Double(ticks) * nanosecondsPerTick / 1_000_000_000
    }

    private static func liveMachineMemory() -> MachineMemory? {
        var physical: UInt64 = 0
        var size = MemoryLayout<UInt64>.size
        guard sysctlbyname("hw.memsize", &physical, &size, nil, 0) == 0 else {
            return nil
        }
        var swap = xsw_usage()
        size = MemoryLayout<xsw_usage>.size
        let hasSwap = sysctlbyname("vm.swapusage", &swap, &size, nil, 0) == 0
        var level: Int32 = 0
        size = MemoryLayout<Int32>.size
        let pressure: MemoryPressure? =
            sysctlbyname("kern.memorystatus_vm_pressure_level", &level, &size, nil, 0) == 0
            ? memoryPressure(level: level) : nil
        return MachineMemory(
            physical: physical,
            used: liveMemoryInUse(),
            swapUsed: hasSwap ? swap.xsu_used : 0,
            swapTotal: hasSwap ? swap.xsu_total : 0,
            pressure: pressure
        )
    }

    /// The processes' own memory less what they marked as droppable, wired memory, and the
    /// compressor's pages: memory taken, with the file cache left out.
    private static func liveMemoryInUse() -> UInt64? {
        var statistics = vm_statistics64()
        var count = mach_msg_type_number_t(MemoryLayout<vm_statistics64>.size / MemoryLayout<integer_t>.size)
        let result = withUnsafeMutablePointer(to: &statistics) { pointer in
            pointer.withMemoryRebound(to: integer_t.self, capacity: Int(count)) {
                host_statistics64(mach_host_self(), HOST_VM_INFO64, $0, &count)
            }
        }
        guard result == KERN_SUCCESS else {
            return nil
        }
        let ownPages =
            UInt64(statistics.internal_page_count)
            - min(
                UInt64(statistics.internal_page_count), UInt64(statistics.purgeable_count))
        let pages = ownPages + UInt64(statistics.wire_count) + UInt64(statistics.compressor_page_count)
        var pageSize: vm_size_t = 0
        guard host_page_size(mach_host_self(), &pageSize) == KERN_SUCCESS else {
            return nil
        }
        return pages * UInt64(pageSize)
    }

    private static func liveProcessorTicks() -> ProcessorTicks? {
        var load = host_cpu_load_info()
        var count = mach_msg_type_number_t(MemoryLayout<host_cpu_load_info>.size / MemoryLayout<integer_t>.size)
        let result = withUnsafeMutablePointer(to: &load) { pointer in
            pointer.withMemoryRebound(to: integer_t.self, capacity: Int(count)) {
                host_statistics(mach_host_self(), HOST_CPU_LOAD_INFO, $0, &count)
            }
        }
        guard result == KERN_SUCCESS else {
            return nil
        }
        let ticks = withUnsafeBytes(of: load.cpu_ticks) { Array($0.bindMemory(to: natural_t.self)) }
        let user = UInt64(ticks[Int(CPU_STATE_USER)])
        let system = UInt64(ticks[Int(CPU_STATE_SYSTEM)])
        let nice = UInt64(ticks[Int(CPU_STATE_NICE)])
        let idle = UInt64(ticks[Int(CPU_STATE_IDLE)])
        return ProcessorTicks(
            busy: user + system + nice, total: user + system + nice + idle,
            cores: ProcessInfo.processInfo.activeProcessorCount)
    }

    /// The kernel's levels are bits: 1 normal, 2 warning, 4 critical.
    static func memoryPressure(level: Int32) -> MemoryPressure? {
        switch level {
        case 1: .normal
        case 2: .warning
        case 4: .critical
        default: nil
        }
    }
}
