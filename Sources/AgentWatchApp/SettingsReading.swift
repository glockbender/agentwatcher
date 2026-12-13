import AgentWatchCore
import AgentWatchCoreBridge

/// What the core made of the settings file, kept until the file changes.
///
/// The stores' getters are read on every render, and the file changes only when a person
/// changes a setting — so each store asks the core once a change rather than once a read.
final class SettingsReading {
    private let preferences: PreferenceFile
    private let isDevelopmentBuild: Bool
    private var cached: (revision: Int, values: WidgetSettingsCore.Values)?

    /// - Parameter isDevelopmentBuild: read only by the update check, which a build never
    ///   updated does not run.
    init(preferences: PreferenceFile, isDevelopmentBuild: Bool = false) {
        self.preferences = preferences
        self.isDevelopmentBuild = isDevelopmentBuild
    }

    /// The file's values as the core reads them. A core that does not answer reads as a fresh
    /// file, the way a file that cannot be read does.
    var values: WidgetSettingsCore.Values {
        if let cached, cached.revision == preferences.revision {
            return cached.values
        }
        let values =
            WidgetSettingsCore.read(settings: preferences.allValues, isDevelopmentBuild: isDevelopmentBuild)
            ?? WidgetSettingsCore.read(settings: [:], isDevelopmentBuild: isDevelopmentBuild)
            ?? .unanswered(isDevelopmentBuild: isDevelopmentBuild)
        cached = (preferences.revision, values)
        return values
    }

    /// Writes what the core says `change` writes, and answers the setting the write announces.
    /// A change that writes nothing, or that the core refused, answers `nil`.
    @discardableResult
    func apply(_ change: WidgetSettingsCore.Change) -> (written: Bool, announces: WidgetSetting?) {
        guard let answer = WidgetSettingsCore.write(change, settings: preferences.allValues), let write = answer
        else {
            return (false, nil)
        }
        preferences.set(write.value, forKey: write.key)
        return (true, write.announces.flatMap(WidgetSetting.init(rawValue:)))
    }
}
