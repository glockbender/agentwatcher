import AgentWatchCore
import AgentWatchCoreBridge
import Foundation

/// What a widget row puts on screen before any view is made: the parts it draws, what stands
/// where the `×` goes and the tone of its timer. The core answers them with the row's words
/// (`RowCore.Row`, `widget_row_parts`).
enum RowDecisions {
    enum TimerTone: Equatable {
        case current, quiet, stale
        /// In the lamp's own colour for `no signal`.
        case noSignal
    }

    /// The parts to draw, in order, the one that gives way included, and whether the core said
    /// so. `showsResources` is what the row was told to draw. A preview tells it otherwise than
    /// the core was asked; the row then tries every part of the template, and one with nothing
    /// to say draws nothing.
    static func drawnParts(
        _ texts: RowCore.Row, layout: RowLayout, showsResources: Bool
    ) -> (parts: [RowPart], fromCore: Bool) {
        if let drawn = texts.drawn, showsResources == texts.showsResources {
            let parts = drawn.compactMap(RowPart.init(rawValue:))
            if parts.count == drawn.count { return (parts, true) }
        }
        return (layout.parts, false)
    }

    /// What stands where the `×` goes for a row offered `dismissal`. A preview offers one of its
    /// own, and the core's answer is for the one it was asked about, so that row's column is
    /// told here. So is the column of a row the core could not read, whose `×` has to work.
    static func dismissColumn(_ texts: RowCore.Row, dismissal: RowDismissal, layout: RowLayout)
        -> RowCore.DismissColumn
    {
        if let column = texts.dismissColumn, dismissal == texts.dismissal {
            return column
        }
        return switch dismissal {
        case .notOffered: layout.reservesDismissColumn ? .heldOpen : .none
        case .now: .button(enabled: true)
        case .notYet: .button(enabled: false)
        }
    }

    /// Plain for a row without the core's answer.
    static func timerTone(_ moments: RowCore.TimerMoments?, now: Date) -> TimerTone {
        switch moments {
        case .noSignal: .noSignal
        case .never, nil: .current
        case .at(_, let stale) where now >= stale: .stale
        case .at(let quiet, _) where now >= quiet: .quiet
        case .at: .current
        }
    }

    /// What a row's resources part reads, memory before processor, for each figure; nothing for a
    /// row the core did not answer.
    static func resourceTexts(_ style: RowLayout.ResourceStyle, figures: [ResourceFigure?]) -> [[String]] {
        guard let texts = RowCore.resourceTexts(style: style.rawValue, figures: figures),
            texts.count == figures.count
        else {
            return figures.map { _ in [] }
        }
        return texts
    }

    /// The widest memory a row writes, and the widest load it keeps room for on this machine.
    /// Without the core's answer no room is kept, and a figure takes what it needs.
    static let widestFigures: (memory: [String], load: String) =
        RowCore.widestFigures(cores: ProcessInfo.processInfo.activeProcessorCount) ?? ([], "")
}
