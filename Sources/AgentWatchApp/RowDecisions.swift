import AgentWatchCore
import AgentWatchCoreBridge
import Foundation

/// What a widget row puts on screen before any view is made: the parts it draws, what stands
/// where the `×` goes, the name it is read aloud by and the tone of its timer. The core answers
/// them with the row's words (`RowCore.Row`, `widget_row_parts`); `Swift` answers a row the core
/// did not, and `RowDecisionsTests` holds the two equal.
enum RowDecisions {
    enum TimerTone: Equatable {
        case current, quiet, stale
        /// In the lamp's own colour for `no signal`.
        case noSignal
    }

    /// The parts to draw, in order, the one that gives way included, and whether the core said
    /// so. `showsResources` is what the row was told to draw; when it is not what the core was
    /// asked, the Swift rule decides, because the core's list follows its own question.
    static func drawnParts(
        _ texts: RowCore.Row, snapshot: SessionSnapshot, layout: RowLayout, showsResources: Bool
    ) -> (parts: [RowPart], fromCore: Bool) {
        if let drawn = texts.drawn, showsResources == texts.showsResources {
            let parts = drawn.compactMap(RowPart.init(rawValue:))
            if parts.count == drawn.count { return (parts, true) }
        }
        return (Swift.drawnParts(texts, snapshot: snapshot, layout: layout, showsResources: showsResources), false)
    }

    /// What stands where the `×` goes for a row offered `dismissal`. A preview offers one of its
    /// own, and the core's answer is for the one it was asked about.
    static func dismissColumn(_ texts: RowCore.Row, dismissal: RowDismissal, layout: RowLayout)
        -> RowCore.DismissColumn
    {
        guard let column = texts.dismissColumn, dismissal == texts.dismissal else {
            return Swift.dismissColumn(dismissal, layout: layout)
        }
        return column
    }

    static func accessibleName(_ texts: RowCore.Row) -> String {
        texts.accessibleName ?? Swift.accessibleName(texts)
    }

    static func timerTone(_ moments: RowCore.TimerMoments?, snapshot: SessionSnapshot, now: Date) -> TimerTone {
        guard let moments else { return Swift.timerTone(snapshot, now: now) }
        return switch moments {
        case .noSignal: .noSignal
        case .never: .current
        case .at(_, let stale) where now >= stale: .stale
        case .at(let quiet, _) where now >= quiet: .quiet
        case .at: .current
        }
    }

    /// What a row's resources part reads, memory before processor, for each figure.
    static func resourceTexts(_ style: RowLayout.ResourceStyle, figures: [ResourceFigure?]) -> [[String]] {
        let core = RowCore.resourceTexts(style: style.rawValue, figures: figures)
        let perRow = style == .both ? 2 : 1
        return figures.indices.map { index in
            guard let core, core.count == figures.count, core[index].count == perRow else {
                return Swift.resourceTexts(style, figure: figures[index])
            }
            return core[index]
        }
    }

    /// The widest memory a row writes, and the widest load it keeps room for on this machine.
    static let widestFigures: (memory: [String], load: String) =
        RowCore.widestFigures(cores: ProcessInfo.processInfo.activeProcessorCount)
        ?? (Swift.widestMemory, Swift.widestLoad(cores: ProcessInfo.processInfo.activeProcessorCount))

    /// The rules as the app took them before the core did.
    enum Swift {
        /// Stands for a figure no reading has given yet.
        static let noFigure = "–"

        /// Below 1024 MB a row counts megabytes, above it gigabytes with one decimal, and a
        /// session past 100 GB is not one this widget will meet.
        static let widestMemory = ["1023 MB", "99.9 GB"]

        /// Every core busy, but no more than `999%`. Room for every core of a large Mac —
        /// `1400%` on fourteen — took one more digit in every row, and a narrow widget had to
        /// scroll sideways for it. A load past it widens its label into the gap.
        static func widestLoad(cores: Int) -> String {
            ResourceFormat.percent(min(Double(cores), 9.99))
        }

        static func resourceTexts(_ style: RowLayout.ResourceStyle, figure: ResourceFigure?) -> [String] {
            var texts: [String] = []
            if style != .processor { texts.append(figure.map { ResourceFormat.memory($0.footprint) } ?? noFigure) }
            if style != .memory { texts.append(figure?.cpuLoad.map(ResourceFormat.percent) ?? noFigure) }
            return texts
        }

        /// A part the session has nothing to put in draws nothing rather than an empty box; the
        /// part that gives way is listed whatever it holds, because its place is kept while the
        /// row is measured without it.
        static func drawnParts(
            _ texts: RowCore.Row, snapshot: SessionSnapshot, layout: RowLayout, showsResources: Bool
        ) -> [RowPart] {
            layout.parts.filter { part in
                guard part != layout.flexible else { return true }
                return switch part {
                case .timer, .lamp, .agent, .gap: true
                case .fault: snapshot.monitoringFault != nil
                case .name, .project, .branch, .model, .host, .thread: texts.parts[part.rawValue] != nil
                case .counters: texts.counters.contains { ActivityKind(rawValue: $0.kind) != nil }
                case .context: texts.context != nil
                case .resources: showsResources
                }
            }
        }

        static func dismissColumn(_ dismissal: RowDismissal, layout: RowLayout) -> RowCore.DismissColumn {
            switch dismissal {
            case .notOffered: layout.reservesDismissColumn ? .heldOpen : .none
            case .now: .button(enabled: true)
            case .notYet: .button(enabled: false)
            }
        }

        static func accessibleName(_ texts: RowCore.Row) -> String {
            texts.unmarkedName?.nonEmpty ?? "Session"
        }

        static func timerTone(_ snapshot: SessionSnapshot, now: Date) -> TimerTone {
            guard snapshot.phase != .disconnected else { return .noSignal }
            return switch SessionFreshnessEvaluator.evaluate(snapshot, now: now) {
            case .current: .current
            case .quiet: .quiet
            case .noRecentActivity: .stale
            }
        }
    }
}
