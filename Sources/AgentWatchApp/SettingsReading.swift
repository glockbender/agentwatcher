import AgentWatchCore
import AgentWatchCoreBridge

/// What the core made of the settings file, kept until the file changes.
///
/// The stores' getters are read on every render, and the file changes only when a person
/// changes a setting — so each store asks the core once a change rather than once a read.
final class SettingsReading {
    private let preferences: PreferenceFile
    private let isDevelopmentBuild: Bool
    /// `values` is `nil` for a file the core refused to read.
    private var cached: (revision: Int, values: WidgetSettingsCore.Values?)?

    /// - Parameter isDevelopmentBuild: read only by the update check, which a build never
    ///   updated does not run.
    init(preferences: PreferenceFile, isDevelopmentBuild: Bool = false) {
        self.preferences = preferences
        self.isDevelopmentBuild = isDevelopmentBuild
    }

    /// The file's values as the core reads them; those of a fresh file when the core refuses this
    /// one. A person's file is never written from those: see `apply`.
    var values: WidgetSettingsCore.Values {
        read ?? WidgetSettingsCore.fresh(isDevelopmentBuild: isDevelopmentBuild)
    }

    private var read: WidgetSettingsCore.Values? {
        if let cached, cached.revision == preferences.revision {
            return cached.values
        }
        let values = WidgetSettingsCore.read(
            settings: preferences.allValues, isDevelopmentBuild: isDevelopmentBuild)
        cached = (preferences.revision, values)
        return values
    }

    /// Writes what the core says `change` writes, and answers the setting the write announces.
    /// A change that writes nothing, or that the core refused, answers `nil`. `saved` is whether the
    /// file on the disk took it.
    ///
    /// Nothing is written while the core refuses to read the file: a change to a list — an added
    /// folder, a moved block — is made from the list on screen, which is then a fresh file's and
    /// would replace the person's own.
    @discardableResult
    func apply(
        _ change: WidgetSettingsCore.Change, countsUnsaved: Bool = true
    ) -> (written: Bool, saved: Bool, announces: WidgetSetting?) {
        guard read != nil, let answer = WidgetSettingsCore.write(change, settings: preferences.allValues),
            let write = answer
        else {
            return (false, false, nil)
        }
        let saved = preferences.set(write.value, forKey: write.key, countsUnsaved: countsUnsaved)
        return (true, saved, write.announces.flatMap(WidgetSetting.init(rawValue:)))
    }
}
