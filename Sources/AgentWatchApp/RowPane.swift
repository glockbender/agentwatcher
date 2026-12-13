import AgentWatchCore
import AgentWatchCoreBridge
import AppKit
import SwiftUI
import os

/// The parts, in one list that never reorders itself: switching a part off leaves it where it
/// is, and only a drag moves anything.
struct RowPane: View {
    @ObservedObject var model: SettingsModel

    var body: some View {
        let layout = model.layout
        Form {
            Section {
                SampleRowsPreview(
                    look: model.themes.look, dark: model.themes.isDark, layout: model.layout,
                    samples: SampleRowsPreview.pair, watchesResources: model.watchesResources
                )
                .frame(height: SampleRowsPreview.pairHeight)
                .listRowInsets(EdgeInsets())
            }
            Section {
                ReorderTable(items: $model.listedParts) {
                    model.reorderParts($0)
                } row: { part in
                    PartRow(model: model, part: part, layout: layout)
                }
            } header: {
                Heading(title: SettingsWords.rows.parts, hint: SettingsWords.rows.partsHint)
            }
            Section {
                Picker(SettingsWords.rows.shorten, selection: flexible(layout)) {
                    ForEach(RowPartList.shortenable(in: layout), id: \.self) { part in
                        Text(part.settingsName).tag(Optional(part))
                    }
                }
                .disabled(RowPartList.shortenable(in: layout).isEmpty)
                Toggle(SettingsWords.rows.keepDismissColumn, isOn: keepsDismissColumn(layout))
            } footer: {
                SectionButtons {
                    Button(SettingsWords.rows.restoreDefaults) { model.restoreRowDefaults() }
                }
            }
        }
    }

    private func flexible(_ layout: RowLayout) -> Binding<RowPart?> {
        Binding(
            get: { layout.flexible },
            set: { part in model.setLayout(model.layout.changing(flexible: part)) }
        )
    }

    private func keepsDismissColumn(_ layout: RowLayout) -> Binding<Bool> {
        Binding(
            get: { layout.reservesDismissColumn },
            set: { model.setLayout(model.layout.changing(reservesDismissColumn: $0)) }
        )
    }
}

/// Every part in the order a person arranged them, the ones left out included, and how a
/// switch turns that list back into the row's parts. Asked of the core (`SettingsWindowCore`);
/// the Swift rules (`RowPartList.Swift`) answer when it does not, and `SettingsDecisionsTests`
/// holds the two equal.
enum RowPartList {
    static func listed(for layout: RowLayout) -> [RowPart] {
        parts(SettingsWindowCore.syncedList(layout.spelling, listed: [])) ?? Swift.listed(for: layout)
    }

    /// The list kept, or read again from the row when the two disagree.
    static func synced(_ listed: [RowPart], in layout: RowLayout) -> [RowPart] {
        parts(SettingsWindowCore.syncedList(layout.spelling, listed: listed.map(\.rawValue)))
            ?? Swift.synced(listed, in: layout)
    }

    /// The row's parts in the list's order: a part switched on takes its place in the list.
    static func parts(from listed: [RowPart], in layout: RowLayout) -> [RowPart] {
        parts(SettingsWindowCore.rowParts(layout.spelling, listed: listed.map(\.rawValue)))
            ?? Swift.parts(from: listed, in: layout)
    }

    static func parts(from listed: [RowPart], in layout: RowLayout, switching part: RowPart, on: Bool) -> [RowPart] {
        parts(
            SettingsWindowCore.rowParts(
                layout.spelling, listed: listed.map(\.rawValue), switching: (part.rawValue, on)))
            ?? Swift.parts(from: listed, in: layout, switching: part, on: on)
    }

    /// A row has to draw something, so the last part in it stays.
    static func isLast(_ part: RowPart, in layout: RowLayout) -> Bool {
        RowsPageDecisions.of(layout)?.parts[part.rawValue]?.isLast ?? Swift.isLast(part, in: layout)
    }

    /// What is said beside a part's switch, where it can be read without hovering: when the
    /// part appears, why the last one cannot be switched off, or that the figures are off.
    ///
    /// The resources part stays switchable while watching is off — it is the template, and a
    /// person may arrange it first — but a row then draws nothing there, and this says why.
    static func note(for part: RowPart, in layout: RowLayout, watchesResources: Bool = true) -> String {
        RowsPageDecisions.of(layout)?.parts[part.rawValue].map { watchesResources ? $0.note : $0.noteUnwatched }
            ?? Swift.note(for: part, in: layout, watchesResources: watchesResources)
    }

    /// The parts the row may shorten when the widget is narrow, in the row's order.
    static func shortenable(in layout: RowLayout) -> [RowPart] {
        parts(RowsPageDecisions.of(layout)?.shortenable) ?? layout.parts.filter(\.canGiveWay)
    }

    /// A list naming a part this app does not have is not one to use.
    private static func parts(_ names: [String]?) -> [RowPart]? {
        guard let names else {
            return nil
        }
        let parts = names.compactMap(RowPart.init(rawValue:))
        return parts.count == names.count ? parts : nil
    }

    /// The rules as the app took them before the core did.
    enum Swift {
        static func listed(for layout: RowLayout) -> [RowPart] {
            layout.parts + RowPart.allCases.filter { !layout.parts.contains($0) }
        }

        static func synced(_ listed: [RowPart], in layout: RowLayout) -> [RowPart] {
            listed.isEmpty || parts(from: listed, in: layout) != layout.parts ? self.listed(for: layout) : listed
        }

        static func parts(from listed: [RowPart], in layout: RowLayout) -> [RowPart] {
            listed.filter(layout.shows)
        }

        static func parts(from listed: [RowPart], in layout: RowLayout, switching part: RowPart, on: Bool)
            -> [RowPart]
        {
            listed.filter { $0 == part ? on : layout.shows($0) }
        }

        static func isLast(_ part: RowPart, in layout: RowLayout) -> Bool {
            layout.shows(part) && layout.parts.filter { $0 != .gap }.count == 1
        }

        static func note(for part: RowPart, in layout: RowLayout, watchesResources: Bool) -> String {
            if isLast(part, in: layout) {
                return "stays: a row has to draw something"
            }
            if part == .resources, !watchesResources {
                return "off: turn on watching in Resources"
            }
            return part.appearsWhenBriefly
        }
    }
}

/// The Rows page's decisions for one template, asked of the core once while the template stays
/// the same: the page draws every part's switch on each redraw. The answer carries each part's
/// note both ways, so the watching never asks again.
enum RowsPageDecisions {
    private static let last = OSAllocatedUnfairLock<
        (template: RowTemplateCore.Spelling, page: SettingsWindowCore.RowsPage)?
    >(initialState: nil)

    /// What the core decided; `nil` when it did not answer, and each rule then takes its Swift
    /// copy.
    static func of(_ layout: RowLayout) -> SettingsWindowCore.RowsPage? {
        let template = layout.spelling
        if let kept = last.withLock({ $0?.template == template ? $0?.page : nil }) {
            return kept
        }
        guard let page = SettingsWindowCore.rowsPage(template) else {
            return nil
        }
        last.withLock { $0 = (template, page) }
        return page
    }
}

private struct PartRow: View {
    @ObservedObject var model: SettingsModel
    let part: RowPart
    let layout: RowLayout

    var body: some View {
        HStack {
            if part == .gap {
                Label(SettingsWords.rows.gap, systemImage: "arrow.left.and.right")
                    .foregroundStyle(.secondary)
            } else {
                Toggle(part.settingsName, isOn: shown)
                    .toggleStyle(.checkbox)
                    .disabled(RowPartList.isLast(part, in: layout))
                    .help(part.settingsHelp)
                Text(RowPartList.note(for: part, in: layout, watchesResources: model.watchesResources))
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
            }
            Spacer()
            options
                .controlSize(.small)
                .disabled(!layout.shows(part))
        }
    }

    @ViewBuilder private var options: some View {
        if part == .counters {
            Menu(RowPartText.counterKindsTitle(of: layout)) {
                ForEach(ActivityKind.allCases, id: \.self) { kind in
                    Toggle(kind.settingsName, isOn: counts(kind))
                }
            }
            .fixedSize()
        } else if !part.variantTitles.isEmpty {
            Picker(part.settingsName, selection: variant) {
                ForEach(Array(part.variantTitles.enumerated()), id: \.offset) { index, title in
                    Text(title).tag(index)
                }
            }
            .labelsHidden()
            .fixedSize()
        }
    }

    private var shown: Binding<Bool> {
        Binding(
            get: { layout.shows(part) },
            set: { on in model.switchPart(part, on: on) }
        )
    }

    private var variant: Binding<Int> {
        Binding(
            get: { RowPartText.variantIndex(of: part, in: layout) },
            set: { model.setLayout(RowPartText.layout(model.layout, choosing: $0, for: part)) }
        )
    }

    private func counts(_ kind: ActivityKind) -> Binding<Bool> {
        Binding(
            get: { layout.counterKinds.contains(kind) },
            set: { on in model.countActivity(kind, on) }
        )
    }
}

enum RowPartText {
    static func counterKindsTitle(of layout: RowLayout) -> String {
        RowsPageDecisions.of(layout)?.counterKindsTitle ?? Swift.counterKindsTitle(layout.counterKinds)
    }

    static func variantIndex(of part: RowPart, in layout: RowLayout) -> Int {
        RowsPageDecisions.of(layout)?.parts[part.rawValue]?.variantIndex ?? Swift.variantIndex(of: part, in: layout)
    }

    static func layout(_ layout: RowLayout, choosing index: Int, for part: RowPart) -> RowLayout {
        SettingsWindowCore.choosingVariant(layout.spelling, part: part.rawValue, index: index)
            .flatMap(RowLayout.init(spelling:)) ?? Swift.layout(layout, choosing: index, for: part)
    }

    /// The Widget page's link to Rows: how many parts the row shows, the gap not counted.
    static func rowsDetail(of layout: RowLayout) -> String {
        RowsPageDecisions.of(layout)?.rowsDetail ?? Swift.rowsDetail(of: layout)
    }

    /// The template with `kind` counted or not.
    static func layout(_ layout: RowLayout, counting kind: ActivityKind, _ counted: Bool) -> RowLayout {
        SettingsWindowCore.counting(layout.spelling, kind: kind.rawValue, counted: counted)
            .flatMap(RowLayout.init(spelling:)) ?? Swift.layout(layout, counting: kind, counted)
    }

    /// The rules as the app took them before the core did.
    enum Swift {
        static func counterKindsTitle(_ kinds: Set<ActivityKind>) -> String {
            kinds.count == ActivityKind.allCases.count
                ? "All kinds"
                : "\(kinds.count) of \(ActivityKind.allCases.count) kinds"
        }

        static func variantIndex(of part: RowPart, in layout: RowLayout) -> Int {
            switch part {
            case .name: layout.nameStyle == .title ? 1 : 0
            case .model: layout.modelStyle == .effort ? 1 : 0
            case .context:
                switch layout.contextStyle {
                case .percent: 0
                case .tokens: 1
                case .both: 2
                }
            case .resources:
                switch layout.resourceStyle {
                case .memory: 0
                case .processor: 1
                case .both: 2
                }
            default: 0
            }
        }

        static func layout(_ layout: RowLayout, choosing index: Int, for part: RowPart) -> RowLayout {
            let contextStyles: [RowLayout.ContextStyle] = [.percent, .tokens, .both]
            let resourceStyles: [RowLayout.ResourceStyle] = [.memory, .processor, .both]
            return layout.changing(
                nameStyle: part == .name ? (index == 1 ? .title : .fallback) : nil,
                modelStyle: part == .model ? (index == 1 ? .effort : .plain) : nil,
                contextStyle: part == .context ? contextStyles[min(max(index, 0), contextStyles.count - 1)] : nil,
                resourceStyle: part == .resources
                    ? resourceStyles[min(max(index, 0), resourceStyles.count - 1)] : nil
            )
        }

        static func rowsDetail(of layout: RowLayout) -> String {
            "\(layout.parts.filter { $0 != .gap }.count) parts"
        }

        static func layout(_ layout: RowLayout, counting kind: ActivityKind, _ counted: Bool) -> RowLayout {
            var kinds = layout.counterKinds
            if counted { kinds.insert(kind) } else { kinds.remove(kind) }
            return layout.changing(counterKinds: kinds)
        }
    }
}

/// One session that has something for every part, so every part can be seen and placed.
enum SampleSession {
    /// A fixed moment, so the sample reads the same on every page: its row is drawn 4 s after it,
    /// and the timer reads `4s`. Not `Date.distantPast`: the core holds a
    /// moment in nanoseconds since 1970, from September 1677 to 2262, and does not read a session
    /// outside that span.
    private static let longAgo = Date(timeIntervalSinceReferenceDate: 0)

    /// The core's sample (`SettingsWindowCore.sampleSession`), else the one below;
    /// `SettingsDecisionsTests` holds the two equal.
    static func make(id: String, phase: SessionPhase) -> SessionSnapshot {
        SettingsWindowCore.sampleSession(id: id, phase: phase.rawValue) ?? unanswered(id: id, phase: phase)
    }

    static func unanswered(id: String, phase: SessionPhase) -> SessionSnapshot {
        var sample = SessionSnapshot(
            id: id,
            source: .codex,
            arrivalIndex: 0,
            title: "Port the probe to the new API",
            projectName: "agent-watch",
            gitBranch: "row-format",
            mode: .unknown,
            phase: phase,
            activities: [
                SessionActivity(id: "a", kind: .shell, startedAt: longAgo),
                SessionActivity(id: "b", kind: .tool, startedAt: longAgo),
            ],
            lastObservedAt: longAgo,
            clientKind: .cli
        )
        sample.modelName = "gpt-5-codex"
        sample.reasoningEffort = "high"
        sample.threadKind = .subagent
        sample.threadNickname = "Darwin"
        sample.monitoringFault = .transcriptNotFound
        sample.contextTelemetry = .init(totalInputTokens: 212_000, usedPercentage: 63)
        return sample
    }
}
