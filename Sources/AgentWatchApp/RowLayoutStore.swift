import AgentWatchCore
import AgentWatchCoreBridge
import Foundation

/// The row's template as it is kept between launches.
///
/// One key per field, spelled out rather than nested: the file is meant to be read and
/// corrected by hand, and `rowLayout.parts` says what it is without a legend. The order and
/// the counter kinds are lines with commas in them.
///
/// Nothing here refuses a file. Anything unreadable falls back to what the app would have
/// drawn anyway, and the repairs take the rest — see ADR-0011. Reading and writing are the Rust
/// core's (`RowTemplateCore`): this store hands it the file's values and writes back its answer.
final class RowLayoutStore: PreferenceDefaults {
    private enum Key {
        static let parts = "rowLayout.parts"
        static let flexible = "rowLayout.flexible"
        static let nameStyle = "rowLayout.nameStyle"
        static let modelStyle = "rowLayout.modelStyle"
        static let contextStyle = "rowLayout.contextStyle"
        static let resourceStyle = "rowLayout.resourceStyle"
        static let counterKinds = "rowLayout.counterKinds"
        static let reservesDismissColumn = "rowLayout.reservesDismissColumn"

        static let all = [
            parts, flexible, nameStyle, modelStyle, contextStyle, resourceStyle, counterKinds, reservesDismissColumn,
        ]
    }

    private let preferences: PreferenceFile

    /// Told after every write, like the other preference stores.
    var onChange: ((WidgetSetting) -> Void)?

    init(preferences: PreferenceFile) {
        self.preferences = preferences
    }

    var layout: RowLayout {
        stored ?? .standard
    }

    /// The template in the file, or `nil` when the core gives no answer about it.
    private var stored: RowLayout? {
        // Strings and flags only: the core reads no other type, and a value nested deep enough
        // by hand would make the whole question unreadable to it, the parts with it.
        let values = Key.all.reduce(into: [String: JSONValue]()) { values, key in
            switch preferences.value(forKey: key) {
            case let value? where value.isStringOrFlag: values[key] = value
            default: break
            }
        }
        return RowTemplateCore.read(settings: values).flatMap(RowLayout.init(spelling:))
    }

    /// Every key this store owns, at the value a file without them should get: the row this
    /// app draws when nobody has changed it.
    ///
    /// Written whole, and written by the seeding, which fills in only the keys a file lacks —
    /// so a row somebody has arranged is never written over on the next launch.
    var defaultValues: [String: JSONValue] {
        values(of: .standard) ?? [:]
    }

    /// One write of the whole template, the way the lamp puts its own scheme back.
    ///
    /// `PreferenceFile` flushes the whole document on every `set`, so the keys written one by
    /// one rewrote `settings.json` seven times for a single click — and between the first and
    /// the last the file held half of one template and half of another.
    ///
    /// Nothing is written over a template the core gives no answer about: `layout` was the
    /// standard one then, and a change made to that would replace the row somebody arranged.
    func setLayout(_ layout: RowLayout) {
        guard stored != nil, let values = values(of: layout) else {
            return
        }
        preferences.replace(values)
        onChange?(.rowLayout)
    }

    /// The whole template as the file holds it. One place, so a value written and a value
    /// seeded cannot drift into different spellings. `nil`, and nothing written, when the core does
    /// not answer.
    private func values(of layout: RowLayout) -> [String: JSONValue]? {
        RowTemplateCore.values(of: layout.spelling)
    }
}

extension JSONValue {
    fileprivate var isStringOrFlag: Bool {
        switch self {
        case .string, .bool: true
        case .object, .array, .number, .null: false
        }
    }
}
