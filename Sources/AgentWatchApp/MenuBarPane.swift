import AgentWatchCore
import AppKit
import SwiftUI

struct MenuBarPane: View {
    @ObservedObject var model: SettingsModel

    var body: some View {
        let settings = model.settings
        let iconShows = settings.menuBarIconAttentions
        let words = SettingsWords.menuBar
        Form {
            Section {
                Picker(words.style, selection: iconStyle) {
                    ForEach(MenuBarIconStyle.allCases, id: \.self) { style in
                        Text(style.name).tag(style)
                    }
                }
                .pickerStyle(.segmented)
                ForEach(SessionAttention.counted, id: \.self) { attention in
                    Toggle(attention.name, isOn: iconShowing(attention))
                        .disabled(SettingsWords.isLastIconState(attention, shown: iconShows))
                }
            } header: {
                Text(words.icon)
            } footer: {
                Footnote(words.iconFootnote)
            }
            Section {
                Toggle(words.listSessions, isOn: listsSessions)
                ForEach(SessionAttention.counted, id: \.self) { attention in
                    Toggle(attention.name, isOn: menuListing(attention))
                        .disabled(!settings.listsSessionsInMenu)
                }
                Stepper(
                    SettingsWords.sessionsBeforeScrolling(settings.menuSessionsBeforeScrolling),
                    value: sessionsBeforeScrolling,
                    in: WidgetSettingsStore.menuSessionsBeforeScrollingRange
                )
                .disabled(!settings.listsSessionsInMenu)
            } header: {
                Text(words.menu)
            } footer: {
                Footnote(words.menuFootnote)
            }
            Section {
                Toggle(words.accountLimits, isOn: showsUsageLimits)
                Toggle(words.agentResources, isOn: showsAgentResources)
                    .disabled(!model.watchesResources)
                Toggle(words.machineResources, isOn: showsMachineResources)
                    .disabled(!model.watchesResources)
                if !model.watchesResources {
                    PageLink(title: SettingsWords.title(of: .resources), detail: words.resourcesDetail) {
                        model.go(.resources)
                    }
                }
            } header: {
                Text(words.menuDetails)
            }
            Section {
                PageLink(title: SettingsWords.title(of: .waitingBeacon), detail: words.beaconDetail) {
                    model.go(.waitingBeacon)
                }
            }
        }
    }

    private var showsUsageLimits: Binding<Bool> {
        Binding(
            get: { model.settings.showsUsageLimitsInMenu },
            set: { on in model.update { model.settings.setShowsUsageLimitsInMenu(on) } }
        )
    }

    private var showsAgentResources: Binding<Bool> {
        Binding(get: { model.showsResourcesInMenu }, set: { model.showsResourcesInMenu = $0 })
    }

    private var showsMachineResources: Binding<Bool> {
        Binding(
            get: { model.settings.showsMachineResourcesInMenu },
            set: { on in model.update { model.settings.setShowsMachineResourcesInMenu(on) } }
        )
    }

    private var iconStyle: Binding<MenuBarIconStyle> {
        Binding(
            get: { model.settings.menuBarIconStyle },
            set: { style in model.update { model.settings.setMenuBarIconStyle(style) } }
        )
    }

    private func iconShowing(_ attention: SessionAttention) -> Binding<Bool> {
        Binding(
            get: { model.settings.menuBarIconAttentions.contains(attention) },
            set: { on in model.update { model.settings.setMenuBarIconShows(attention, on) } }
        )
    }

    private var listsSessions: Binding<Bool> {
        Binding(
            get: { model.settings.listsSessionsInMenu },
            set: { on in model.update { model.settings.setListsSessionsInMenu(on) } }
        )
    }

    private var sessionsBeforeScrolling: Binding<Int> {
        Binding(
            get: { model.settings.menuSessionsBeforeScrolling },
            set: { count in model.update { model.settings.setMenuSessionsBeforeScrolling(count) } }
        )
    }

    private func menuListing(_ attention: SessionAttention) -> Binding<Bool> {
        Binding(
            get: { model.settings.menuSessionAttentions.contains(attention) },
            set: { on in model.update { model.settings.setMenuLists(attention, on) } }
        )
    }
}
