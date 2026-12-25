import AgentWatchCore
import AgentWatchCoreBridge
import Foundation
import XCTest

@testable import AgentWatchLookup

/// Not a test: two passes over the real machine, printed, for the person checking the figures
/// against Activity Monitor and the cost of a pass. The rows are the installed app's, read from
/// its memory file, so the sessions are the ones on screen.
///
///     AGENT_WATCH_RESOURCE_PROBE=1 swift test --filter ResourceProbe
///
/// `AGENT_WATCH_PROBE_ROOTS=claude:4242,codex:4343` adds a row for each agent process named, for
/// one the app has no row for — a `claude -p` or `codex exec` started by hand.
final class ResourceProbe: XCTestCase {
    func testTwoPassesOverThisMachine() throws {
        guard ProcessInfo.processInfo.environment["AGENT_WATCH_RESOURCE_PROBE"] != nil else {
            throw XCTSkip("Set AGENT_WATCH_RESOURCE_PROBE to measure this machine")
        }
        let rows = try installedAppRows() + probeRows()
        let open = rows.filter { $0.phase != .sessionClosed }
        let roots = Set(open.facts.flatMap(\.rootProcessIDs))
        var sampler = ProcessResourceSampler()

        let (cold, coldMilliseconds) = timed {
            sampler.sample(rootProcessIDs: roots, sessions: open, previous: nil, at: Date())
        }
        let first = try XCTUnwrap(cold)
        Thread.sleep(forTimeInterval: 5)
        let (warm, warmMilliseconds) = timed {
            sampler.sample(rootProcessIDs: roots, sessions: open, previous: first, at: Date())
        }
        let report = try XCTUnwrap(warm)

        var lines = [
            "rows \(rows.count), open \(open.count), with a process \(roots.count)",
            String(format: "pass with its report: cold %.1f ms, warm %.1f ms", coldMilliseconds, warmMilliseconds),
            ResourceMonitorSchedule.summary(of: report, milliseconds: warmMilliseconds),
        ]
        let rootOf = Dictionary(
            open.compactMap { row in row.facts.rootProcessIDs.first.map { (row.id, $0) } }
        ) { first, _ in first
        }
        for session in report.sessions.values.sorted(by: { $0.total.footprint > $1.total.footprint }) {
            let parts = session.parts.sorted { $0.usage.footprint > $1.usage.footprint }.prefix(4)
                .map { "\($0.part.name ?? $0.part.kind) \(megabytes($0.usage.footprint))" }
            lines.append(
                "session \(session.sessionID.prefix(16)) root \(rootOf[session.sessionID].map(String.init) ?? "-")"
                    + " footprint \(megabytes(session.total.footprint)) resident \(megabytes(session.total.resident))"
                    + " load \(session.cpuLoad.map { String(format: "%.3f", $0) } ?? "-") · \(parts.joined(separator: ", "))"
            )
        }
        lines.append(
            "agents \(report.agents?.short ?? "-"); Codex's application \(megabytes(report.codexApplication?.footprint ?? 0))"
        )
        lines.append("\(report.machineLine?.title ?? "-"); \(report.machineLine?.tooltip ?? "-")")
        print(lines.map { "PROBE " + $0 }.joined(separator: "\n"))
    }

    private func probeRows() -> [SessionSnapshot] {
        let named = ProcessInfo.processInfo.environment["AGENT_WATCH_PROBE_ROOTS"] ?? ""
        return named.split(separator: ",").compactMap { entry in
            let pair = entry.split(separator: ":")
            guard pair.count == 2, let source = AgentSource(rawValue: String(pair[0])), let pid = Int32(pair[1])
            else {
                return nil
            }
            return SessionSnapshot(
                id: SessionSnapshot.id(source: source, sessionLabel: "probe-\(pid)"), source: source, arrivalIndex: 0,
                phase: .executing, lastObservedAt: Date(), agentProcessID: pid)
        }
    }

    private func installedAppRows() throws -> [SessionSnapshot] {
        let file = FileManager.default.homeDirectoryForCurrentUser
            .appendingPathComponent("Library/Application Support/AgentWatch/sessions-remembered.json")
        let object = try JSONSerialization.jsonObject(with: Data(contentsOf: file)) as? [String: Any]
        let entries = object?["sessions"] as? [[String: Any]] ?? []
        return entries.compactMap { entry in
            guard
                let id = entry["id"] as? String,
                let source = (entry["source"] as? String).flatMap(AgentSource.init(rawValue:)),
                let phase = (entry["phase"] as? String).flatMap(SessionPhase.init(rawValue:))
            else {
                return nil
            }
            var row = SessionSnapshot(
                id: id,
                source: source,
                arrivalIndex: entry["arrivalIndex"] as? Int ?? 0,
                phase: phase,
                lastObservedAt: Date(),
                agentProcessID: (entry["agentProcessID"] as? Int).map(Int32.init)
            )
            row.viewerProcessID = (entry["viewerProcessID"] as? Int).map(Int32.init)
            row.continuedBy = entry["continuedBy"] as? [String]
            return row
        }
    }

    private func timed<T>(_ work: () -> T) -> (T, Double) {
        let started = DispatchTime.now().uptimeNanoseconds
        let result = work()
        return (result, Double(DispatchTime.now().uptimeNanoseconds - started) / 1_000_000)
    }

    private func megabytes(_ bytes: UInt64) -> String {
        "\(bytes >> 20) MB"
    }
}
