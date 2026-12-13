import AgentWatchCore
import Foundation

/// What the status menu says and what its icon decides before it draws, asked of the core
/// (`menu`, `menu_icon`), and the widget's counter of hidden rows, which shares the menu's words
/// about the people waiting.
public enum MenuCore {
    /// The summary line: the menu's first line, the icon's tooltip and what a screen reader hears.
    public static func summary(_ counts: SessionAttentionCounts) -> String? {
        RustCore.ask(
            Summary(counts: [counts.needsPerson, counts.working, counts.done, counts.quiet]),
            answering: String.self)
    }

    /// Each state's name where a person picks it, by the state.
    public static func attentionNames() -> [SessionAttention: String]? {
        RustCore.ask(Op(op: "attentionNames"), answering: [String: String].self).map { names in
            Dictionary(
                uniqueKeysWithValues: names.compactMap { key, name in
                    SessionAttention(rawValue: key).map { ($0, name) }
                })
        }
    }

    /// The title of the menu's widget line.
    public static func widgetLineTitle(isWidgetVisible: Bool) -> String? {
        RustCore.ask(WidgetLine(isWidgetVisible: isWidgetVisible), answering: String.self)
    }

    /// One session as the menu lists it.
    public struct SessionLine: Equatable, Sendable {
        public let sessionID: String
        public let attention: SessionAttention
        public let phase: SessionPhase
        public let title: String
        /// `false` only when a click could do nothing at all — and the title then says why.
        public let isEnabled: Bool
        /// A broken session whose click asks whether to end its agent.
        public let leadsToQuestion: Bool
    }

    /// The lines for `sessions`, in the order given, listing the states in `listing`.
    /// `canEnd` is asked only about the sessions whose line reads it: finding out walks the
    /// process tree. `nil` when the core cannot read a session.
    public static func sessionLines(
        of sessions: [SessionSnapshot], listing: Set<SessionAttention>, canEnd: (SessionSnapshot) -> Bool
    ) -> [SessionLine]? {
        let listed = SessionAttention.allCases.filter(listing.contains).map(\.rawValue)
        var endable: [String: Bool] = [:]
        // Two questions at most: the first names the sessions the lines read it for.
        for _ in 0..<2 {
            guard
                let answer = RustCore.ask(
                    Lines(sessions: sessions, listing: listed, endable: endable), answering: LinesAnswer.self)
            else {
                return nil
            }
            if let lines = answer.lines {
                return lines.compactMap(\.line)
            }
            let asked = Set(answer.asks ?? [])
            for snapshot in sessions where asked.contains(snapshot.id) {
                endable[snapshot.id] = canEnd(snapshot)
            }
        }
        return nil
    }

    /// The menu's machine line and its tooltip; `machine` names the system.
    public static func machineLine(machine: String, figure: MachineFigure) -> (title: String, tooltip: String)? {
        RustCore.ask(
            MachineQuestion(
                machine: machine,
                figure: MachineForm(
                    physical: figure.physical, used: figure.used, swapUsed: figure.swapUsed,
                    pressure: figure.pressure.map(\.coreName), cores: figure.cores, load: figure.load)),
            answering: MachineAnswer.self
        ).map { ($0.title, $0.tooltip) }
    }

    /// Where each of `count` cells stands in the icon's grid, as columns of indices, top first.
    public static func gridColumns(count: Int) -> [[Int]]? {
        RustCore.ask(Grid(count: count), answering: [[Int]].self)
    }

    /// Each count's share of the sphere and its angle, clockwise from twelve, in degrees.
    public static func sphereLayout(counts: [Int], needsPersonFirst: Bool) -> [(share: Double, angle: Double)]? {
        RustCore.ask(Sphere(counts: counts, needsPersonFirst: needsPersonFirst), answering: [ShareForm].self)?
            .map { ($0.share, $0.angle) }
    }

    /// How opaque each mark of `depths` is at `phase` of its breath, 0 and 1 being its ends.
    public static func breaths(depths: [Double], phase: Double) -> [Double]? {
        guard !depths.isEmpty else {
            return []
        }
        return RustCore.ask(Breaths(depths: depths, phase: phase), answering: [Double].self)
    }

    /// The widget's counter of rows hidden past an edge: `+5`, and ` · 2 need you` when some of
    /// them wait for a person. `.some(nil)` when every row is in view.
    public static func overflowBadge(hidden: Int, needingYou: Int) -> (count: String, needingYou: String?)?? {
        RustCore.ask(Overflow(hidden: hidden, needingYou: needingYou), answering: BadgeForm?.self)
            .map { $0.map { ($0.count, $0.needingYou) } }
    }

    private struct Op: Encodable {
        let op: String
    }

    private struct Summary: Encodable {
        let op = "menuSummary"
        let counts: [Int]
    }

    private struct WidgetLine: Encodable {
        let op = "widgetLineTitle"
        let isWidgetVisible: Bool
    }

    private struct Lines: Encodable {
        let op = "menuSessionLines"
        let sessions: [SessionSnapshot]
        let listing: [String]
        let endable: [String: Bool]
    }

    private struct LinesAnswer: Decodable {
        let lines: [LineForm]?
        let asks: [String]?
    }

    private struct LineForm: Decodable {
        let sessionID: String
        let attention: String
        let phase: String
        let title: String
        let isEnabled: Bool
        let leadsToQuestion: Bool

        /// A state or phase this version does not know drops the line; the debug build stops.
        var line: SessionLine? {
            guard let attention = SessionAttention(rawValue: attention), let phase = SessionPhase(rawValue: phase)
            else {
                assertionFailure("The core named a state this version does not know: \(attention), \(phase)")
                return nil
            }
            return SessionLine(
                sessionID: sessionID, attention: attention, phase: phase, title: title, isEnabled: isEnabled,
                leadsToQuestion: leadsToQuestion)
        }
    }

    private struct MachineQuestion: Encodable {
        let op = "machineLine"
        let machine: String
        let figure: MachineForm
    }

    private struct MachineForm: Encodable {
        let physical: UInt64
        let used: UInt64
        let swapUsed: UInt64
        let pressure: String?
        let cores: Int?
        let load: Double?
    }

    private struct MachineAnswer: Decodable {
        let title: String
        let tooltip: String
    }

    private struct Grid: Encodable {
        let op = "iconGrid"
        let count: Int
    }

    private struct Sphere: Encodable {
        let op = "sphereLayout"
        let counts: [Int]
        let needsPersonFirst: Bool
    }

    private struct ShareForm: Decodable {
        let share: Double
        let angle: Double
    }

    private struct Breaths: Encodable {
        let op = "breaths"
        let depths: [Double]
        let phase: Double
    }

    private struct Overflow: Encodable {
        let op = "overflowBadge"
        let hidden: Int
        let needingYou: Int
    }

    private struct BadgeForm: Decodable {
        let count: String
        let needingYou: String?
    }
}

extension MemoryPressure {
    /// The name the core reads and writes (`resource_bridge::Pressure`).
    var coreName: String {
        switch self {
        case .normal: "normal"
        case .warning: "warning"
        case .critical: "critical"
        }
    }

    /// The pressure the core names, or `nil` for a name this version does not know.
    init?(coreName: String) {
        guard let pressure = [Self.normal, .warning, .critical].first(where: { $0.coreName == coreName }) else {
            return nil
        }
        self = pressure
    }
}
