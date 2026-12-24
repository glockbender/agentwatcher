import AgentWatchCore
import AgentWatchCoreBridge
import SwiftUI

/// Whether the app watches what the agents cost, where it shows it, and what it reads now.
struct ResourcesPane: View {
    @ObservedObject var model: SettingsModel

    var body: some View {
        let _ = model.revision
        let isOn = model.watchesResources
        let words = PageWordsRules.resources
        Form {
            Section {
                Toggle(words.watchSwitch, isOn: watches)
            } footer: {
                Footnote(words.watchNote)
            }
            Section {
                Toggle(words.menuSwitch, isOn: showsInMenu)
                    .disabled(!isOn)
                Toggle(words.cardSwitch, isOn: showsInCard)
                    .disabled(!isOn)
            } header: {
                Text(words.showHeader)
            } footer: {
                // One line in both states, so the page does not move when watching is switched.
                Footnote(isOn ? words.showNoteOn : words.showNoteOff)
            }
            Section {
                ForEach(
                    Self.lines(report: model.resourceReport, isOn: isOn, isReading: model.isReadingResources),
                    id: \.title
                ) { line in
                    LabeledContent(line.title, value: line.value)
                }
            } header: {
                Text(words.machineHeader)
            } footer: {
                Footnote(words.machineNote)
            }
        }
    }

    struct Line: Equatable {
        let title: String
        let value: String
    }

    static var titles: [String] { PageWordsRules.resources.titles }

    /// The same lines whatever the state, so nothing moves when watching is switched or a reading
    /// arrives. With no row open nothing is read, by design: no timer runs while there is
    /// nothing to watch. The core counts them from the report's own basis (`resources_page`); a
    /// report it cannot read leaves the lines without figures.
    static func lines(report: ResourceReport?, isOn: Bool, isReading: Bool = true) -> [Line] {
        // Off, every line says so whatever the report holds: it is not sent.
        PageWordsCore.resourcesLines(report: isOn ? report : nil, isOn: isOn, isReading: isReading)?
            .map { Line(title: $0.title, value: $0.value) }
            ?? titles.map { Line(title: $0, value: "") }
    }

    private var watches: Binding<Bool> {
        Binding(get: { model.watchesResources }, set: { model.watchesResources = $0 })
    }

    private var showsInMenu: Binding<Bool> {
        Binding(get: { model.showsResourcesInMenu }, set: { model.showsResourcesInMenu = $0 })
    }

    private var showsInCard: Binding<Bool> {
        Binding(get: { model.showsResourcesInCard }, set: { model.showsResourcesInCard = $0 })
    }
}
