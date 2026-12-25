import AgentWatchCore
import AgentWatchCoreBridge
import XCTest

@testable import AgentWatchApp

/// The core says whether a changed theme is written, by comparing its own reading of the two
/// themes this app encodes. A field the core's reading dropped would make an edit of it read
/// as "nothing changed", and the edit would be lost — so every field is changed in turn here,
/// and each change has to be one the core sees.
final class ThemeStoreCoreTests: XCTestCase {
    /// Files the core refuses for each reason, the file's top among the places, each with the
    /// sentence the settings window shows for it.
    func testTheCoreSaysWhyAFileIsNotATheme() throws {
        let files = [
            ("nope", "The file is not JSON."),
            ("[]", "A value is not the kind of value a theme has there."),
            ("3", "A value is not the kind of value a theme has there."),
            ("null", "A value is missing."),
            (#"{"name": 3}"#, "name is not the kind of value a theme has there."),
            (#"{"dark": 3}"#, "dark is not the kind of value a theme has there."),
            (#"{"dark": {"background": 5}}"#, "dark.background is not the kind of value a theme has there."),
            (
                ##"{"dark": {"lamps": {"executing": {"color": "#FF0000"}}}}"##,
                "dark.lamps.executing.motion is missing."
            ),
        ]
        let loaded = try XCTUnwrap(
            ThemeStoreCore.load(
                files: files.enumerated().map { ("\($0.offset).json", Data($0.element.0.utf8)) }, as: WidgetTheme.self))
        XCTAssertEqual(
            Dictionary(uniqueKeysWithValues: loaded.problems.map { ($0.file, $0.refusal.sentence) }),
            Dictionary(uniqueKeysWithValues: files.enumerated().map { ("\($0.offset).json", $0.element.1) }))
        XCTAssertEqual(Set(loaded.problems.map(\.refusal.kind)), ["notJson", "missing", "wrongKind"])
        for kind in ["missing", "wrongKind"] {
            XCTAssertTrue(loaded.problems.contains { $0.refusal.kind == kind && $0.refusal.at == "" }, kind)
        }
    }

    func testEveryChangeThisAppSeesTheCoreSeesToo() throws {
        var original = WidgetTheme.standard
        original.name = "Mine"
        let encoded = try JSONDecoder().decode(JSONValue.self, from: ThemeStore.encode(original))
        let shelf = [ThemeStoreCore.Shelved(file: "Mine.json", name: "Mine", theme: original)]

        var unseen: [String] = []
        var tried = 0
        for (path, changed) in Self.changes(of: encoded, at: "") {
            guard
                let data = try? JSONEncoder().encode(changed),
                var theme = try? ThemeStore.decode(data)
            else { continue }
            theme.name = original.name
            guard theme != original else { continue }
            tried += 1
            let answer = ThemeStoreCore.save(theme, replacing: "Mine", shelf: shelf)
            if answer?.name != "Mine" {
                unseen.append(path)
            }
        }
        XCTAssertEqual(unseen, [], "the core reads these changes as no change")
        // Every lamp, mark and colour of both looks, and the timing: far more than a handful.
        XCTAssertGreaterThan(tried, 100)

        let same = ThemeStoreCore.save(original, replacing: "Mine", shelf: shelf)
        XCTAssertEqual(same?.unchanged, true)
    }

    /// Each leaf of `value` changed, and each key of each object left out, with where.
    private static func changes(of value: JSONValue, at path: String) -> [(String, JSONValue)] {
        switch value {
        case let .bool(flag):
            return [(path, .bool(!flag))]
        case let .number(number):
            return [(path, .number(number + 0.25))]
        case let .string(text):
            return Self.otherWords.filter { $0 != text }.map { (path, .string($0)) }
        case let .object(fields):
            return fields.keys.sorted().flatMap { key -> [(String, JSONValue)] in
                var without = fields
                without[key] = nil
                let inner = changes(of: fields[key] ?? .null, at: "\(path).\(key)").map { change in
                    var changed = fields
                    changed[key] = change.1
                    return (change.0, JSONValue.object(changed))
                }
                return [("\(path).\(key) left out", .object(without))] + inner
            }
        case let .array(items):
            return items.indices.flatMap { index in
                changes(of: items[index], at: "\(path)[\(index)]").map { change in
                    var changed = items
                    changed[index] = change.1
                    return (change.0, JSONValue.array(changed))
                }
            }
        case .null:
            return []
        }
    }

    /// What a string of a theme may say instead: colours, movements and materials.
    private static let otherWords = [
        "#123457", "#12345780", "steady", "dim", "pulse", "gradient", "blink", "glass", "solid", "clear",
    ]
}
