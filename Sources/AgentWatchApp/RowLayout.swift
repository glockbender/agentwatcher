import AgentWatchCore
import AgentWatchCoreBridge
import Foundation

/// One thing a row can draw.
enum RowPart: String, CaseIterable {
    case timer
    case lamp
    case agent
    case fault
    case name
    case project
    case branch
    case model
    case host
    case thread
    case counters
    case context
    /// Memory and CPU of the session with everything it runs. Draws only while Agent Watch
    /// watches what agents use, and not in the template a fresh install gets: room in a row is
    /// dear (ADR-0011).
    case resources
    /// Where the row's slack collects. Everything before it is packed to the left and
    /// everything after it sits at the right edge.
    ///
    /// Why a row needs one, measured before it was configurable: without the gap the counters
    /// followed the name, which is a different length in every row and changes with the work —
    /// so the same number appeared in each row at a different place, and moved sideways the
    /// moment a name was shortened.
    case gap

    /// Whether this part has anything to give up when the widget is too narrow for the row.
    ///
    /// Text the agent wrote, and only that. A lamp is a fixed dot, an icon a fixed box, and
    /// the timer holds three characters on purpose so the columns line up down the list —
    /// shortening any of them turns a fact into a riddle. `host` is text but never longer
    /// than `Background`, so it has nothing to give either.
    ///
    /// The Rust core's rule, asked once. A core that does not answer leaves no part to give way:
    /// every row still draws, at its full width.
    var canGiveWay: Bool {
        Self.givingWay.contains(self)
    }

    private static let givingWay = Set((RowTemplateCore.partsGivingWay() ?? []).compactMap(RowPart.init(rawValue:)))
}

/// The template one row is drawn from.
///
/// Sound by construction, the way `LampScheme` is complete by construction: the initialiser
/// repairs what it is given rather than refusing it, so nothing downstream has to ask whether
/// a template makes sense. The inputs it repairs are real — a settings file edited by hand,
/// and a file written by a version that knew parts this one does not. See ADR-0011. The
/// repairs are the Rust core's (`RowTemplateCore`); a core that does not answer gives the
/// standard template, which is sound.
struct RowLayout: Equatable {
    /// What the name part puts in a row.
    enum NameStyle: String {
        /// The agent's own name for the session, and the project it works in where the agent
        /// has not named it yet. What every row did before the row became configurable.
        case fallback
        /// The agent's name and nothing else. A session it has not named yet draws nothing
        /// here — accepted, and the label says so: see ADR-0011.
        case title
    }

    /// Whether the model part says how hard the model was asked to think. Codex only writes
    /// that, so a Claude row draws the same thing either way.
    enum ModelStyle: String {
        case plain
        case effort
    }

    /// Which of the two context numbers the row carries.
    enum ContextStyle: String {
        case percent
        case tokens
        case both
    }

    /// Which of the session's two figures the row carries.
    enum ResourceStyle: String {
        case memory
        case processor
        case both
    }

    /// The parts in the order they are drawn, each appearing once, with exactly one `.gap`.
    let parts: [RowPart]
    /// The one part that narrows when the widget does, or nothing when the template holds
    /// no part that could.
    let flexible: RowPart?
    /// Which kinds of work the counter block counts.
    let counterKinds: Set<ActivityKind>
    let nameStyle: NameStyle
    let modelStyle: ModelStyle
    let contextStyle: ContextStyle
    let resourceStyle: ResourceStyle
    /// Whether a row whose session is still at work holds the dismiss button's column open.
    ///
    /// The button belongs to a session that has stopped (`SessionPresence.dismissal`), so
    /// without this the right edge of a working row sits a button-width further out than a
    /// finished one's, and the counters of the two do not line up down the list.
    let reservesDismissColumn: Bool

    init(
        parts: [RowPart],
        flexible: RowPart? = nil,
        counterKinds: Set<ActivityKind> = Set(ActivityKind.allCases),
        nameStyle: NameStyle = .fallback,
        modelStyle: ModelStyle = .plain,
        contextStyle: ContextStyle = .percent,
        resourceStyle: ResourceStyle = .memory,
        reservesDismissColumn: Bool = false
    ) {
        let asked = RowTemplateCore.Spelling(
            parts: parts.map(\.rawValue),
            flexible: flexible?.rawValue,
            counterKinds: ActivityKind.allCases.filter(counterKinds.contains).map(\.rawValue),
            nameStyle: nameStyle.rawValue,
            modelStyle: modelStyle.rawValue,
            contextStyle: contextStyle.rawValue,
            resourceStyle: resourceStyle.rawValue,
            reservesDismissColumn: reservesDismissColumn
        )
        self = RowTemplateCore.repaired(asked).flatMap(RowLayout.init(spelling:)) ?? .standard
    }

    /// A template the core spelled, taken as it is: the core has already repaired it. `nil`
    /// when it names something this app does not know.
    init?(spelling: RowTemplateCore.Spelling) {
        let parts = spelling.parts.compactMap(RowPart.init(rawValue:))
        let kinds = spelling.counterKinds.compactMap(ActivityKind.init(rawValue:))
        guard parts.count == spelling.parts.count, kinds.count == spelling.counterKinds.count,
            let nameStyle = NameStyle(rawValue: spelling.nameStyle),
            let modelStyle = ModelStyle(rawValue: spelling.modelStyle),
            let contextStyle = ContextStyle(rawValue: spelling.contextStyle),
            let resourceStyle = ResourceStyle(rawValue: spelling.resourceStyle)
        else {
            assertionFailure("The core spelled a template this app does not know: \(spelling)")
            return nil
        }
        let flexible = spelling.flexible.flatMap(RowPart.init(rawValue:))
        guard flexible != nil || spelling.flexible == nil else {
            assertionFailure("The core named a part to give way this app does not know: \(spelling)")
            return nil
        }
        self.init(
            trusted: parts, flexible: flexible, counterKinds: Set(kinds), nameStyle: nameStyle,
            modelStyle: modelStyle, contextStyle: contextStyle, resourceStyle: resourceStyle,
            reservesDismissColumn: spelling.reservesDismissColumn)
    }

    /// The fields as they are, for a template already sound: the core's answer, and the
    /// standard one below.
    private init(
        trusted parts: [RowPart], flexible: RowPart?, counterKinds: Set<ActivityKind>, nameStyle: NameStyle,
        modelStyle: ModelStyle, contextStyle: ContextStyle, resourceStyle: ResourceStyle,
        reservesDismissColumn: Bool
    ) {
        self.parts = parts
        self.flexible = flexible
        self.counterKinds = counterKinds
        self.nameStyle = nameStyle
        self.modelStyle = modelStyle
        self.contextStyle = contextStyle
        self.resourceStyle = resourceStyle
        self.reservesDismissColumn = reservesDismissColumn
    }

    /// The template as the settings file and the core spell it.
    var spelling: RowTemplateCore.Spelling {
        RowTemplateCore.Spelling(
            parts: parts.map(\.rawValue),
            flexible: flexible?.rawValue,
            counterKinds: ActivityKind.allCases.filter(counterKinds.contains).map(\.rawValue),
            nameStyle: nameStyle.rawValue,
            modelStyle: modelStyle.rawValue,
            contextStyle: contextStyle.rawValue,
            resourceStyle: resourceStyle.rawValue,
            reservesDismissColumn: reservesDismissColumn
        )
    }

    /// The row as this app drew it before the row became configurable, and what a fresh
    /// install gets. Anyone updating finds their widget unchanged until they change it.
    ///
    /// Written out rather than asked of the core, so that it stays the answer when the core
    /// gives none. `Fixtures/RowLayout/seeded.json` holds the same template as the core writes it.
    static let standard = RowLayout(
        trusted: [.timer, .lamp, .agent, .fault, .name, .gap, .counters, .context],
        flexible: .name,
        counterKinds: Set(ActivityKind.allCases),
        nameStyle: .fallback,
        modelStyle: .plain,
        contextStyle: .percent,
        resourceStyle: .memory,
        reservesDismissColumn: false
    )

    func shows(_ part: RowPart) -> Bool {
        parts.contains(part)
    }

    /// The same template with one thing changed, and everything else carried over.
    ///
    /// One place rather than a full initialiser at each control in the settings window. Three
    /// of those had already appeared, and the next field added here would have been forgotten
    /// in one of them — a setting that works from one control and silently resets from the
    /// next. The result still goes through `init`, so a change cannot skip the repairs.
    func changing(
        parts: [RowPart]? = nil,
        flexible: RowPart? = nil,
        counterKinds: Set<ActivityKind>? = nil,
        nameStyle: NameStyle? = nil,
        modelStyle: ModelStyle? = nil,
        contextStyle: ContextStyle? = nil,
        resourceStyle: ResourceStyle? = nil,
        reservesDismissColumn: Bool? = nil
    ) -> RowLayout {
        RowLayout(
            parts: parts ?? self.parts,
            flexible: flexible ?? self.flexible,
            counterKinds: counterKinds ?? self.counterKinds,
            nameStyle: nameStyle ?? self.nameStyle,
            modelStyle: modelStyle ?? self.modelStyle,
            contextStyle: contextStyle ?? self.contextStyle,
            resourceStyle: resourceStyle ?? self.resourceStyle,
            reservesDismissColumn: reservesDismissColumn ?? self.reservesDismissColumn
        )
    }
}

extension RowLayout {
    /// What each session's row says under this template, in the order given: one question to
    /// the core for the whole list (`RowTextCore`).
    ///
    /// Fails open. A row whose session the core could not read, or every row when the core does
    /// not answer at all, is drawn without words — the lamp and the icons still draw — rather
    /// than the widget losing the row.
    func texts(of sessions: [SessionSnapshot]) -> [RowTextCore.Row] {
        let silent = RowTextCore.Row(parts: [:], unmarkedName: nil, counters: [], context: nil)
        guard let texts = RowTextCore.rows(of: sessions, template: spelling), texts.count == sessions.count else {
            return sessions.map { _ in silent }
        }
        return texts.map { $0 ?? silent }
    }
}

/// The last list of rows' words, kept so that a render that changes neither the sessions nor the
/// template asks the core nothing. The widget renders every second while a session is tracked
/// for freshness, and between two events the words cannot change.
struct RowWordsCache {
    private var asked: (layout: RowLayout, sessions: [SessionSnapshot], texts: [RowTextCore.Row])?

    mutating func texts(of sessions: [SessionSnapshot], layout: RowLayout) -> [RowTextCore.Row] {
        if let asked, asked.layout == layout, asked.sessions == sessions {
            return asked.texts
        }
        let texts = layout.texts(of: sessions)
        asked = (layout, sessions, texts)
        return texts
    }
}
