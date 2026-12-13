import AgentWatchCore
import AgentWatchCoreBridge
import AppKit

/// Which theme is in use, in which mode, and the themes on offer: the built-in one and every
/// file in the `Themes` folder.
///
/// The built-in theme is never written: it lives in the code, so an update can improve it. A
/// person who changes it gets a copy of their own first (`editable`).
///
/// The rules are the Rust core's (`ThemeStoreCore`): which files are themes and under which
/// names, which theme is in use, what may be saved, deleted and imported, which file a theme
/// goes into and what the settings file gets. This store lists the folder, reads and writes the
/// files, and keeps its own reading of each theme: a file is a theme when both readers take it.
final class ThemeStore: PreferenceDefaults {

    enum Problem: Error, LocalizedError, Equatable {
        case noFolder
        case unreadable(String)
        case nameTaken(String)
        case emptyName
        case builtIn
        case unanswered

        var errorDescription: String? {
            switch self {
            case .noFolder: "There is no folder to keep themes in."
            case let .unreadable(reason): "Not a theme: \(reason)"
            case let .nameTaken(name): "A theme called “\(name)” already exists."
            case .emptyName: "A theme needs a name."
            case .builtIn: "The built-in theme cannot be changed; edit a copy of it."
            case .unanswered: "Agent Watch could not work this out. Quitting and reopening it may help."
            }
        }
    }

    private let preferences: PreferenceFile
    let folder: URL?
    /// Where a deleted theme goes. The Trash, so a delete can be undone from the Finder;
    /// a test hands in something that leaves the person's Trash alone.
    private let discard: (URL) throws -> Void
    var onChange: ((WidgetSetting) -> Void)?
    /// The files that could not be read, by name, with what was wrong.
    private(set) var problems: [String] = []
    private(set) var themes: [WidgetTheme] = [.standard] {
        didSet { shelfRevision += 1 }
    }
    /// Each custom theme's file, by theme name: the name inside a file is what counts, and
    /// the file may be called anything.
    private var files: [String: URL] = [:]
    private var shelfRevision = 0
    /// The core's reading of the theme in use and the mode, until the file or the shelf changes:
    /// the look is asked at every drawing.
    private var cached: (preferences: Int, shelf: Int, reading: ThemeStoreCore.Reading?)?

    init(
        preferences: PreferenceFile, folder: URL?,
        discard: @escaping (URL) throws -> Void = { try FileManager.default.trashItem(at: $0, resultingItemURL: nil) }
    ) {
        self.preferences = preferences
        self.folder = folder
        self.discard = discard
        reload()
    }

    /// A core that does not answer seeds nothing.
    var defaultValues: [String: JSONValue] {
        ThemeStoreCore.defaults() ?? [:]
    }

    /// The custom themes as the core is told of them; the body only of the theme called
    /// `bodyOf`, the one rule that looks into one.
    private func shelf(bodyOf: String? = nil) -> [ThemeStoreCore.Shelved<WidgetTheme>] {
        customThemes.map { theme in
            ThemeStoreCore.Shelved(
                file: files[theme.name]?.lastPathComponent ?? "", name: theme.name,
                theme: theme.name == bodyOf ? theme : nil)
        }
    }

    /// The built-in theme in `auto` when the core does not answer.
    private var reading: ThemeStoreCore.Reading? {
        if let cached, cached.preferences == preferences.revision, cached.shelf == shelfRevision {
            return cached.reading
        }
        // A core that does not answer is not asked again at every drawing, only after a change.
        let reading = ThemeStoreCore.read(settings: preferences.allValues, shelf: shelf())
        cached = (preferences.revision, shelfRevision, reading)
        return reading
    }

    var theme: WidgetTheme {
        let name = reading?.inUse
        return themes.first { $0.name == name } ?? .standard
    }

    /// Every theme but the built-in one: the ones a person can edit, rename and delete.
    var customThemes: [WidgetTheme] {
        themes.filter { !isBuiltIn($0) }
    }

    /// The file a custom theme was read from or written to.
    func file(of name: String) -> URL? {
        files[name]
    }

    /// By name alone: a file that calls its theme `Default` is read under another name.
    func isBuiltIn(_ theme: WidgetTheme) -> Bool {
        theme.name == WidgetTheme.standard.name
    }

    var mode: ThemeMode {
        reading.flatMap { ThemeMode(rawValue: $0.mode) } ?? .auto
    }

    @MainActor var isDark: Bool {
        switch mode {
        case .light: false
        case .dark: true
        case .auto: NSApplication.shared.effectiveAppearance.bestMatch(from: [.aqua, .darkAqua]) == .darkAqua
        }
    }

    @MainActor var look: WidgetTheme.Look {
        theme.look(dark: isDark)
    }

    /// What the widget's text is drawn for (`WidgetMaterial.textBackground`).
    @MainActor var textBackground: WidgetBackground {
        let look = look
        return look.widgetMaterial.drawn.textBackground(for: look, dark: isDark)
    }

    func select(_ theme: WidgetTheme) {
        apply(ThemeStoreCore.select(theme.name))
    }

    func select(_ mode: ThemeMode) {
        apply(ThemeStoreCore.setMode(mode.rawValue))
    }

    /// Writes what the core says a change writes, and announces the setting it names.
    private func apply(_ write: ThemeStoreCore.Write?) {
        guard let write else { return }
        preferences.set(write.value, forKey: write.key)
        if let setting = write.announces.flatMap(WidgetSetting.init(rawValue:)) {
            onChange?(setting)
        }
    }

    /// Reads the folder again: a theme dropped in, edited or removed is picked up. Says so to
    /// `onChange` when the theme in use reads differently now, so the widget shows the edit.
    func reload() {
        let inUse = theme
        defer {
            if theme != inUse {
                onChange?(.theme)
            }
        }
        problems = []
        files = [:]
        let listed =
            (folder.flatMap {
                try? FileManager.default.contentsOfDirectory(at: $0, includingPropertiesForKeys: nil)
            } ?? []).filter { $0.pathExtension == "json" }
        // Only files named like a theme are read, so a large file of something else is left
        // alone; which of them is a theme is the core's to say.
        var read: [String: (url: URL, data: Data)] = [:]
        // By file, so the list reads in the order the files do, as it always has.
        var refused: [(file: String, reason: String)] = []
        defer {
            problems = refused.sorted { $0.file < $1.file }.map { "\($0.file): \($0.reason)" }
        }
        for file in listed {
            do {
                read[file.lastPathComponent] = (file, try Data(contentsOf: file))
            } catch {
                refused.append((file.lastPathComponent, error.localizedDescription))
            }
        }
        guard let loaded = ThemeStoreCore.load(files: read.map { ($0.key, $0.value.data) }) else {
            refused.append(("Themes", Problem.unanswered.localizedDescription))
            themes = [.standard]
            return
        }
        var found: [WidgetTheme] = [.standard]
        for theme in loaded.themes {
            guard let file = read[theme.file] else { continue }
            do {
                var decoded = try Self.decode(file.data)
                decoded.name = theme.name
                found.append(decoded)
                files[theme.name] = file.url
            } catch {
                refused.append((theme.file, error.localizedDescription))
            }
        }
        for problem in loaded.problems {
            // Foundation's sentence where this app's reading refuses the file too.
            let reason = read[problem.file].flatMap { Self.refusal(of: $0.data) }
            refused.append((problem.file, reason ?? problem.refusal.sentence))
        }
        themes = found
    }

    // MARK: - Making and changing themes

    /// The theme in use, ready to be changed: itself when it is a file, a copy of it — in use
    /// from now on — when it is the built-in one.
    func editable() throws -> WidgetTheme {
        let current = theme
        guard let answer = ThemeStoreCore.editable(settings: preferences.allValues, shelf: shelf()) else {
            throw Problem.unanswered
        }
        guard let name = answer.copy else {
            return current
        }
        return try add(current, named: name)
    }

    /// A new theme with these colours, under a name nobody has taken, in use at once.
    @discardableResult
    func create(from source: WidgetTheme = .standard, named name: String = "New Theme") throws -> WidgetTheme {
        guard let free = ThemeStoreCore.newName(name, shelf: shelf()) else {
            throw Problem.unanswered
        }
        return try add(source, named: free)
    }

    /// Writes `source` under `name`, which the core gave as free, and puts it in use.
    private func add(_ source: WidgetTheme, named name: String) throws -> WidgetTheme {
        var copy = source
        copy.name = name
        // Asked before anything is written, so a core that does not answer leaves no file behind
        // that is not in use.
        guard let selection = ThemeStoreCore.select(name) else {
            throw Problem.unanswered
        }
        let file = try write(copy, to: target(for: name, over: nil))
        files[name] = file
        themes.append(copy)
        apply(selection)
        return copy
    }

    /// A copy of this theme, as a file of its own, in use at once.
    @discardableResult
    func duplicate(_ theme: WidgetTheme) throws -> WidgetTheme {
        guard let name = ThemeStoreCore.duplicateName(of: theme.name, shelf: shelf()) else {
            throw Problem.unanswered
        }
        return try add(theme, named: name)
    }

    /// Writes a changed theme over the one it was, which may have had another name. Nothing is
    /// written when nothing changed: a colour well reports every shade the pointer passes, and
    /// each write rebuilds every row in the widget.
    func save(_ theme: WidgetTheme, replacing previousName: String) throws {
        let before = shelf(bodyOf: previousName)
        guard let answer = ThemeStoreCore.save(theme, replacing: previousName, shelf: before) else {
            throw Problem.unanswered
        }
        if answer.unchanged == true {
            return
        }
        guard answer.problem == nil, let name = answer.name else {
            throw Self.problem(answer)
        }
        var saved = theme
        saved.name = name
        let target = try target(for: name, over: files[previousName])
        // Asked before anything is written: the file and the theme in use never disagree.
        guard
            let selection = ThemeStoreCore.saved(
                name: name, replacing: previousName, file: target.file, settings: preferences.allValues,
                shelf: before)
        else {
            throw Problem.unanswered
        }
        let file = try write(saved, to: target)
        files[previousName] = nil
        files[name] = file
        if let index = themes.firstIndex(where: { $0.name == previousName }) {
            themes[index] = saved
        } else {
            themes.append(saved)
        }
        // The widget follows the theme in use, and only that one.
        if let selection {
            apply(selection)
        }
    }

    /// Moves a theme's file to the Trash. The built-in theme takes over where it was in use.
    func delete(_ theme: WidgetTheme) throws {
        let before = shelf()
        guard let answer = ThemeStoreCore.deletable(theme.name, shelf: before) else {
            throw Problem.unanswered
        }
        guard answer.problem == nil, answer.file != nil, let file = files[theme.name] else {
            throw Self.problem(answer)
        }
        guard let selection = ThemeStoreCore.deleted(theme.name, settings: preferences.allValues, shelf: before)
        else {
            throw Problem.unanswered
        }
        try discard(file)
        files[theme.name] = nil
        themes.removeAll { $0.name == theme.name }
        if let selection {
            apply(selection)
        }
    }

    /// Copies a theme file from anywhere into the folder, under a name of its own, and puts it
    /// in use. Read by the same rules as the folder, so what imports is what would load.
    @discardableResult
    func importTheme(from url: URL) throws -> WidgetTheme {
        let data: Data
        let theme: WidgetTheme
        do {
            data = try Data(contentsOf: url)
            theme = try Self.decode(data)
        } catch {
            throw Problem.unreadable(error.localizedDescription)
        }
        guard let answer = ThemeStoreCore.importName(of: data, shelf: shelf()) else {
            throw Problem.unanswered
        }
        guard answer.problem == nil, let name = answer.name else {
            throw Self.problem(answer)
        }
        return try add(theme, named: name)
    }

    /// The theme as a file somebody else can import.
    func export(_ theme: WidgetTheme, to url: URL) throws {
        try Self.encode(theme).write(to: url, options: .atomic)
    }

    /// Why this app's reading refuses `data`, or `nil` when it takes it.
    private static func refusal(of data: Data) -> String? {
        do {
            _ = try decode(data)
            return nil
        } catch {
            return error.localizedDescription
        }
    }

    /// A refusal of the core's in this store's words.
    private static func problem(_ answer: ThemeStoreCore.Outcome) -> Problem {
        switch answer.problem {
        case "noFolder": .noFolder
        case "unreadable": .unreadable(answer.refusal?.sentence ?? "")
        case "nameTaken": .nameTaken(answer.name ?? "")
        case "emptyName": .emptyName
        case "builtIn": .builtIn
        default: .unanswered
        }
    }

    // MARK: - Files

    /// The file a theme of `name` goes into — `old` while it still carries the name — and the
    /// old file that then goes. Whether a file is there is the file system's to say, case and
    /// all, so a file the core offers that is there is offered back as taken.
    private func target(for name: String, over old: URL?) throws -> ThemeStoreCore.Target {
        guard let folder else {
            throw Problem.noFolder
        }
        var taken: [String] = []
        while true {
            guard
                let offered = ThemeStoreCore.writeTarget(oldFile: old?.lastPathComponent, name: name, taken: taken),
                !taken.contains(offered.file)
            else {
                throw Problem.unanswered
            }
            if offered.file == old?.lastPathComponent
                || !FileManager.default.fileExists(atPath: folder.appendingPathComponent(offered.file).path)
            {
                return offered
            }
            taken.append(offered.file)
        }
    }

    /// Writes `theme` into `target`, and removes the old file once the theme has moved: it is
    /// the same theme, so it goes for good rather than to the Trash.
    private func write(_ theme: WidgetTheme, to target: ThemeStoreCore.Target) throws -> URL {
        guard let folder else {
            throw Problem.noFolder
        }
        let url = folder.appendingPathComponent(target.file)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        try Self.encode(theme).write(to: url, options: .atomic)
        if let removes = target.removes {
            try? FileManager.default.removeItem(at: folder.appendingPathComponent(removes))
        }
        return url
    }

    static func decode(_ data: Data) throws -> WidgetTheme {
        try JSONDecoder().decode(WidgetTheme.self, from: data)
    }

    /// The theme's file as the core writes it (`theme_file`), byte for byte what
    /// `encodedBySwift` writes; `ThemeFixtureTests` holds the two equal. A theme Swift cannot
    /// write either (a number that is not finite) still throws as before.
    static func encode(_ theme: WidgetTheme) throws -> Data {
        if let file = ThemeStoreCore.file(of: theme) {
            return file
        }
        let file = try encodedBySwift(theme)
        assertionFailure("the core did not write a theme Swift writes")
        return file
    }

    /// The file as this app wrote it before the core did.
    static func encodedBySwift(_ theme: WidgetTheme) throws -> Data {
        let encoder = JSONEncoder()
        encoder.outputFormatting = [.prettyPrinted, .sortedKeys]
        return try encoder.encode(theme)
    }
}
