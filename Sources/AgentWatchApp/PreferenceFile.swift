import AgentWatchCore
import AgentWatchCoreBridge
import Foundation

/// Everything the app remembers about how it should look and behave, in one file it owns.
///
/// `UserDefaults` was the wrong home for this, and the reason is measurable rather than
/// stylistic: the domain a process writes to depends on how it was launched. A bundled copy
/// uses its bundle identifier, a bare `swift build` executable uses its own file name, and a
/// bundle identifier that changes once leaves a third domain behind. Three of them had
/// collected on the development machine, each holding a different background, opacity and
/// widget frame — so a setting chosen in one build was invisible to the other, and the widget
/// moved and resized on every switch between them.
///
/// `SessionHistoryStore` already avoids this for the same reason and in the same folder. This
/// is the settings half of that decision.
///
/// The format is a flat JSON object of plain values, which is the other half of the point: a
/// lamp colour scheme is something a person wants to look at, correct by hand and copy to
/// another machine, and a binary property list deep inside the library is none of those.
final class PreferenceFile {
    private let fileURL: URL?
    private let fileManager: FileManager
    private var values: [String: JSONValue]
    /// A file that was there and could not be read, waiting to be kept aside before the first
    /// write replaces it. `nil` once it has been, or when there was nothing wrong.
    private var unreadableFile: URL?
    /// The file is there and could not be opened: no permission, or a disk that is away. It may
    /// hold a person's settings, so it is left as it is and every write tries it again first.
    private var didNotOpen = false
    /// Told once a write has opened such a file, with its values in place.
    var onOpened: () -> Void = {}
    /// Whether the file took the last write.
    private(set) var isSaved = true
    /// Where a file this app could not read was put, once it has been put there.
    ///
    /// Read by whoever says things out loud: a file kept aside in silence is a person's
    /// settings apparently reset for no reason.
    private(set) var unreadableFileKeptAt: URL?
    /// Counts the changes to the values, so a store that keeps what the core made of them can
    /// tell when that has gone stale without comparing the values themselves.
    private(set) var revision = 0

    /// - Parameter directoryURL: where the file lives. Given only by tests, which must not
    ///   write into the running person's Application Support.
    init(fileManager: FileManager = .default, directoryURL: URL? = nil) {
        self.fileManager = fileManager
        let directory =
            directoryURL
            ?? AgentWatchPaths.supportDirectory(fileManager: fileManager)
        fileURL = directory?.appendingPathComponent("settings.json")
        switch Self.read(fileURL) {
        case .none:
            values = [:]
        case let .values(stored):
            values = stored
        case .unreadable:
            values = [:]
            unreadableFile = fileURL
        case .unopened:
            values = [:]
            didNotOpen = true
        }
    }

    /// The value as the file holds it, whatever its type: for a reader that judges the type
    /// itself.
    func value(forKey key: String) -> JSONValue? {
        values[key]
    }

    func string(forKey key: String) -> String? {
        guard case let .string(value) = values[key] else {
            return nil
        }
        return value
    }

    func number(forKey key: String) -> Double? {
        guard case let .number(value) = values[key] else {
            return nil
        }
        return value
    }

    func flag(forKey key: String) -> Bool? {
        guard case let .bool(value) = values[key] else {
            return nil
        }
        return value
    }

    /// The words in a list, or `nil` when the key holds no list. Whatever else a hand-edited
    /// list holds is skipped, and its words are still read.
    func strings(forKey key: String) -> [String]? {
        guard case let .array(values) = values[key] else {
            return nil
        }
        return values.compactMap { value in
            guard case let .string(word) = value else {
                return nil
            }
            return word
        }
    }

    func set(_ value: String, forKey key: String) {
        write(.string(value), forKey: key)
    }

    func set(_ value: [String], forKey key: String) {
        write(.array(value.map(JSONValue.string)), forKey: key)
    }

    func set(_ value: Double, forKey key: String) {
        write(.number(value), forKey: key)
    }

    func set(_ value: Bool, forKey key: String) {
        write(.bool(value), forKey: key)
    }

    /// A value of whatever type the caller judged it to be: for a store whose values the core
    /// writes. Answers whether the file took it: until the app quits the value counts either way,
    /// unless the caller says that one no file holds must not count.
    @discardableResult
    func set(_ value: JSONValue, forKey key: String, countsUnsaved: Bool = true) -> Bool {
        let before = values[key]
        values[key] = value
        let saved = flush()
        if !isSaved, !countsUnsaved, values[key] == value {
            values[key] = before
            revision += 1
        }
        return saved
    }

    /// Every value the file holds, for a store to hand to the core.
    var allValues: [String: JSONValue] {
        values
    }

    func removeValue(forKey key: String) {
        values.removeValue(forKey: key)
        flush()
    }

    /// Writes every value the file does not already have, in one go.
    ///
    /// Called at every launch, which is what makes the file complete: a fresh install gets
    /// the whole configuration written out rather than an empty file whose meaning is
    /// somewhere in the source, and a version that adds a setting fills in that one key
    /// without touching anything a person has chosen.
    func seed(_ defaults: [String: JSONValue]) {
        let missing = defaults.filter { values[$0.key] == nil }
        guard !missing.isEmpty else {
            return
        }
        values.merge(missing) { _, seeded in seeded }
        flush()
    }

    /// Puts these values back whatever they are now, in one write. For a reset.
    func replace(_ values: [String: JSONValue]) {
        self.values.merge(values) { _, replacement in replacement }
        flush()
    }

    private func write(_ value: JSONValue, forKey key: String) {
        values[key] = value
        flush()
    }

    /// Tries once more a file that could not be opened, and answers whether it opened now, which
    /// `onOpened` is not told. Nothing to do for any other file.
    func openAgain() -> Bool {
        guard didNotOpen else { return false }
        save()
        return !didNotOpen
    }

    /// Takes the values of a file that opens at last. They win over the ones used meanwhile, the
    /// change being written now included: it was made to what was on the screen, and a list with a
    /// line added there would replace the person's own.
    private func takeInTheFile() -> Bool {
        guard didNotOpen else { return true }
        switch Self.read(fileURL) {
        case .unopened: return false
        case .none: break
        case .unreadable: unreadableFile = fileURL
        case let .values(stored):
            values.merge(stored) { _, stored in stored }
        }
        didNotOpen = false
        return true
    }

    /// The whole file on every write. It holds a couple of dozen short values and every write
    /// comes from a person operating a control, so the cost is invisible — and one write of a
    /// complete document cannot leave the file half updated.
    @discardableResult
    private func flush() -> Bool {
        let wasShut = didNotOpen
        let saved = save()
        if wasShut, !didNotOpen { onOpened() }
        return saved
    }

    @discardableResult
    private func save() -> Bool {
        let asked = values
        isSaved = takeInTheFile() && writeOut()
        revision += 1
        return isSaved && values == asked
    }

    private func writeOut() -> Bool {
        guard let fileURL else {
            return true
        }
        // Fail open, like every other write the app makes: losing a preference costs the
        // widget its appearance until it is set again, and it must never cost an event.
        guard let data = WidgetSettingsCore.file(holding: values) else {
            return false
        }
        // The folder is created by whichever collaborator gets there first, and on a first
        // launch that can be after the first setting is written.
        try? fileManager.createDirectory(
            at: fileURL.deletingLastPathComponent(),
            withIntermediateDirectories: true
        )
        guard keepAsideAFileThatCouldNotBeRead(), !ToolingInstaller.isBehindALostLink(fileURL) else { return false }
        // Written where a link leads: an atomic write to a link puts a plain file in its place.
        return (try? data.write(to: fileURL.resolvingSymlinksInPath(), options: .atomic)) != nil
    }

    /// Moves a file this app could not read out of the way of the one it is about to write.
    ///
    /// `docs/guide/customizing.md` says this file is a person's to edit, and an edit can be wrong: one
    /// trailing comma read as nothing at all, and the next write — the defaults, at launch —
    /// put its own contents where a lamp scheme used to be. Kept under a name that says what
    /// happened and when, the way `ToolingInstaller` keeps a file it is about to change.
    ///
    /// Fail-open like every other write here: if the file cannot be moved it is left alone
    /// and nothing is written over it, which loses a setting rather than a file. The same when
    /// the core gives it no name.
    private func keepAsideAFileThatCouldNotBeRead() -> Bool {
        guard let unreadableFile else { return true }
        guard
            let name = WidgetSettingsCore.unreadableFileName(
                unreadableFile.lastPathComponent, at: Date(), id: UUID())
        else { return false }
        let kept = unreadableFile.deletingLastPathComponent().appendingPathComponent(name)
        do {
            try fileManager.moveItem(at: unreadableFile, to: kept)
            unreadableFileKeptAt = kept
        } catch {
            // The owner may have removed the bad file after the first failed write.
            do {
                _ = try fileManager.attributesOfItem(atPath: unreadableFile.path)
                return false
            } catch let error as CocoaError where error.code == .fileNoSuchFile || error.code == .fileReadNoSuchFile {
                // There is no file left to preserve.
            } catch {
                return false
            }
        }
        self.unreadableFile = nil
        return true
    }

    /// What was found where the settings live.
    private enum StoredValues {
        /// No file — a first launch, and nothing to keep.
        case none
        case values([String: JSONValue])
        /// A file that is there and is not this file: kept, never overwritten in silence.
        case unreadable
        /// A file that is there and could not be opened, so nobody knows what it holds.
        case unopened
    }

    private static func read(_ fileURL: URL?) -> StoredValues {
        guard let fileURL else { return .none }
        do {
            let data = try Data(contentsOf: fileURL)
            return WidgetSettingsCore.values(inFile: data).map(StoredValues.values) ?? .unreadable
        } catch let error as CocoaError where error.code == .fileReadNoSuchFile {
            return ToolingInstaller.isBehindALostLink(fileURL) ? .unopened : .none
        } catch {
            return .unopened
        }
    }
}
