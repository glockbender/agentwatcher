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
/// without an answer the row and the list stay as they are.
enum RowPartList {
    static func listed(for layout: RowLayout) -> [RowPart] {
        parts(SettingsWindowCore.syncedList(layout.spelling, listed: [])) ?? layout.parts
    }

    /// The list kept, or read again from the row when the two disagree.
    static func synced(_ listed: [RowPart], in layout: RowLayout) -> [RowPart] {
        parts(SettingsWindowCore.syncedList(layout.spelling, listed: listed.map(\.rawValue)))
            ?? listed
    }

    /// The row's parts in the list's order: a part switched on takes its place in the list.
    static func parts(from listed: [RowPart], in layout: RowLayout) -> [RowPart] {
        parts(SettingsWindowCore.rowParts(layout.spelling, listed: listed.map(\.rawValue)))
            ?? layout.parts
    }

    static func parts(from listed: [RowPart], in layout: RowLayout, switching part: RowPart, on: Bool) -> [RowPart] {
        parts(
            SettingsWindowCore.rowParts(
                layout.spelling, listed: listed.map(\.rawValue), switching: (part.rawValue, on)))
            ?? layout.parts
    }

    /// A row has to draw something, so the last part in it stays.
    static func isLast(_ part: RowPart, in layout: RowLayout) -> Bool {
        RowsPageDecisions.of(layout)?.parts[part.rawValue]?.isLast ?? true
    }

    /// What is said beside a part's switch, where it can be read without hovering: when the
    /// part appears, why the last one cannot be switched off, or that the figures are off.
    ///
    /// The resources part stays switchable while watching is off — it is the template, and a
    /// person may arrange it first — but a row then draws nothing there, and this says why.
    static func note(for part: RowPart, in layout: RowLayout, watchesResources: Bool = true) -> String {
        RowsPageDecisions.of(layout)?.parts[part.rawValue].map { watchesResources ? $0.note : $0.noteUnwatched }
            ?? ""
    }

    /// The parts the row may shorten when the widget is narrow, in the row's order.
    static func shortenable(in layout: RowLayout) -> [RowPart] {
        parts(RowsPageDecisions.of(layout)?.shortenable) ?? []
    }

    /// A list naming a part this app does not have is not one to use.
    private static func parts(_ names: [String]?) -> [RowPart]? {
        guard let names else {
            return nil
        }
        let parts = names.compactMap(RowPart.init(rawValue:))
        return parts.count == names.count ? parts : nil
    }
}

/// The Rows page's decisions for one template, asked of the core once while the template stays
/// the same: the page draws every part's switch on each redraw. The answer carries each part's
/// note both ways, so the watching never asks again.
enum RowsPageDecisions {
    private static let last = OSAllocatedUnfairLock<
        (template: RowTemplateCore.Spelling, page: SettingsWindowCore.RowsPage)?
    >(initialState: nil)

    /// What the core decided; `nil` when it did not answer.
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
        RowsPageDecisions.of(layout)?.counterKindsTitle ?? ""
    }

    static func variantIndex(of part: RowPart, in layout: RowLayout) -> Int {
        RowsPageDecisions.of(layout)?.parts[part.rawValue]?.variantIndex ?? 0
    }

    static func layout(_ layout: RowLayout, choosing index: Int, for part: RowPart) -> RowLayout {
        SettingsWindowCore.choosingVariant(layout.spelling, part: part.rawValue, index: index)
            .flatMap(RowLayout.init(spelling:)) ?? layout
    }

    /// The Widget page's link to Rows: how many parts the row shows, the gap not counted.
    static func rowsDetail(of layout: RowLayout) -> String {
        RowsPageDecisions.of(layout)?.rowsDetail ?? ""
    }

    /// The template with `kind` counted or not.
    static func layout(_ layout: RowLayout, counting kind: ActivityKind, _ counted: Bool) -> RowLayout {
        SettingsWindowCore.counting(layout.spelling, kind: kind.rawValue, counted: counted)
            .flatMap(RowLayout.init(spelling:)) ?? layout
    }
}

/// One session that has something for every part, so every part can be seen and placed.
enum SampleSession {
    /// The core's sample (`SettingsWindowCore.sampleSession`). Its moment is fixed, so it reads
    /// the same on every page: its row is drawn 4 s after it, and the timer reads `4s`.
    static func make(id: String, phase: SessionPhase) -> SessionSnapshot {
        SettingsWindowCore.sampleSession(id: id, phase: phase.rawValue)
    }
}
