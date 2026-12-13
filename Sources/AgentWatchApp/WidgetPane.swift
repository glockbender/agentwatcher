import AgentWatchCore
import AppKit
import SwiftUI

/// The widget as it will look, and the two things that shape its list: what a row shows, and
/// in which order the rows stand.
struct WidgetPane: View {
    @ObservedObject var model: SettingsModel

    var body: some View {
        Form {
            Section {
                SampleRowsPreview(
                    look: model.themes.look, dark: model.themes.isDark, layout: model.layout,
                    samples: SampleRowsPreview.pair, watchesResources: model.watchesResources
                )
                .frame(height: SampleRowsPreview.pairHeight)
                .listRowInsets(EdgeInsets())
            } footer: {
                Footnote(SettingsWords.widget.sampleFootnote)
            }
            Section {
                PageLink(title: SettingsPage.rows.title, detail: RowPartText.rowsDetail(of: model.layout)) {
                    model.go(.rows)
                }
                PageLink(title: SettingsPage.order.title, detail: model.settings.sessionOrder.settingsTitle) {
                    model.go(.order)
                }
            }
        }
    }
}
