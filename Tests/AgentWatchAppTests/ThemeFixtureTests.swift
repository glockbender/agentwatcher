import AgentWatchCore
import AgentWatchCoreBridge
import AgentWatchTestSupport
import AppKit
import XCTest

@testable import AgentWatchApp

/// The Swift side of `Fixtures/Themes/`: what Swift reads from theme files, written by hand to
/// reach every rule, what each look then decides — lamps, colours, marks, icon cells, text on the
/// background — which themes a folder offers and under which names, and the bytes a theme file is
/// written in. The app reads a file itself and asks the core what a look decides, what a folder
/// offers and how a file is written; here its answers, through the bridge, are held to these
/// files. The core's `theme`, `theme_look` and `theme_store` check themselves against the same
/// ones (`native/core/tests/theme_fixture.rs`).
///
/// Recorded on macOS 27.2, when Swift decided a look by rules of its own; the core differs from
/// them in two places on purpose, which `testThemeFilesReadAndDecideWhatWasRecorded` names.
/// `AGENT_WATCH_RECORD_FIXTURES=ThemeFixtureTests swift test --filter ThemeFixtureTests` writes
/// the files again with the core's answers, and then both lists of differences are empty.
///
/// Every text a fixture holds that git or an editor might normalize — the NFC and NFD names, the
/// odd whitespace — is written here as an escape. `JSONEncoder` writes it into the JSON as it is,
/// so an editor that normalizes the file breaks the comparison, loudly.
@MainActor
final class ThemeFixtureTests: XCTestCase {
    private static let fixtures = FixtureFile.url("Themes")

    /// What the app reads from each file and what each look decides is what was recorded, but where
    /// the core answers otherwise on purpose: a closed state, recorded grey, which the core answers
    /// the built-in quiet colour, and the signed digits of one dark look
    /// (`native/core/tests/theme_fixture.rs`, `KNOWN`).
    func testThemeFilesReadAndDecideWhatWasRecorded() throws {
        // The core is compared as on a Mac with glass: built with an older SDK, glass is drawn
        // frosted and the text decides for another background.
        XCTAssertTrue(WidgetMaterial.systemHasLiquidGlass, "record on a system and build that draw glass")
        var read = 0
        for file in Self.files {
            guard let theme = try? ThemeStore.decode(Data(file.text.utf8)) else { continue }
            read += 1
            for (mode, look) in [("light", theme.light), ("dark", theme.dark)] {
                // Without this, a look the core refused would be drawn as the built-in one.
                XCTAssertNotNil(AgentWatchApp.LookDecisions.core(look, phases: [:]), "\(file.name) \(mode)")
            }
        }
        XCTAssertEqual(read, Self.readFiles)

        let bytes = try FixtureFile.encoder().encode(Self.files.map(fileCase))
        guard
            let recorded = try FixtureFile.recorded(
                bytes, at: Self.fixtures.appendingPathComponent("files.json"), of: Self.self)
        else { return }
        let cases = try XCTUnwrap(JSONSerialization.jsonObject(with: Data(recorded.utf8)) as? [[String: Any]])
        let answers = try XCTUnwrap(JSONSerialization.jsonObject(with: bytes) as? [[String: Any]])
        XCTAssertEqual(cases.map { $0["name"] as? String }, Self.files.map(\.name))
        var known = (closed: 0, signed: 0)
        for (file, (recorded, answer)) in zip(Self.files, zip(cases, answers)) {
            var found: [(String, Any)] = []
            Self.differences(at: "", recorded, answer, into: &found)
            for (place, said) in found {
                if file.name == "signed-digits", place.hasPrefix("dark.") {
                    known.signed += 1
                } else if Self.isClosedGrey(place, said) {
                    known.closed += 1
                } else {
                    XCTFail("\(file.name) \(place): recorded \(said), answered another")
                }
            }
        }
        XCTAssertGreaterThan(known.closed, 0, "the closed state no longer differs: take it off the list")
        XCTAssertGreaterThan(known.signed, 0, "signed digits no longer differ: take them off the list")
    }

    func testTextOnABackgroundIsWhatWasRecorded() throws {
        try compare(try FixtureFile.encoder().encode(Self.backgrounds), with: "text.json")
    }

    func testAFolderOffersWhatWasRecorded() throws {
        try compare(try FixtureFile.encoder().encode(try Self.folders.map(folderCase)), with: "folders.json")
    }

    /// What the theme editor writes into a look the core reads as it was meant: every setter's
    /// spelling is one the core knows.
    func testTheCoreReadsALookTheEditorChanged() throws {
        var look = WidgetTheme.standard.dark
        look.setFollowsLamps(true)
        look.setColourSource(.lamp(.planning), for: .working)
        look.setMarkMotion(.gradient, fadeTo: NSColor(sRGB: "#123456"), cycle: 3.5, for: .done)
        look.setLampStyle(
            LampStyle(color: NSColor(sRGB: "#ABCDEF"), motion: .dim, gradientColor: .white, animationCycle: 20),
            for: .idle)
        look.setOwnAccent(NSColor(sRGB: "#FF0000"), for: .needsPerson)
        look.setColor(NSColor(srgbRed: 0.1, green: 0.2, blue: 0.3, alpha: 0.5), for: .ink)
        look.widgetMaterial = .solid
        look.widgetOpacity = 0.3
        look.menuMotion = .lamp
        look.sphere.swayDegrees = 500

        let decided = try XCTUnwrap(AgentWatchApp.LookDecisions.core(look, phases: [:]))
        XCTAssertTrue(decided.followsLamps)
        XCTAssertTrue(decided.dependsOnSessionPhases)
        XCTAssertEqual(decided.source(.working), .lamp(.planning))
        XCTAssertEqual(decided.source(.needsPerson), .mostSessions)
        XCTAssertEqual(decided.source(.done), .mostSessions)
        XCTAssertEqual(decided.source(.quiet), .mostSessions)
        let done = style(decided.mark(.done))
        XCTAssertEqual(done.motion, "gradient")
        XCTAssertEqual(done.fadeTo, "#123456")
        XCTAssertEqual(done.cycle, 3.5)
        let idle = style(decided.lampScheme.style(for: .idle))
        XCTAssertEqual(idle.color, "#ABCDEF")
        XCTAssertEqual(idle.motion, "dim")
        XCTAssertEqual(idle.cycle, LampStyle.animationCycleRange.upperBound)
        XCTAssertEqual(hex(decided.ownAccent(.needsPerson)), "#FF0000")
        XCTAssertEqual(hex(decided.color(.ink)), try XCTUnwrap(look.colors["ink"]))
        XCTAssertNotEqual(hex(decided.color(.ink)), hex(WidgetTheme.standard.dark.color(.ink)))
        XCTAssertEqual(decided.material, .solid)
        XCTAssertEqual(Double(decided.opacity), 0.3)
        XCTAssertEqual(decided.menuColors, .lamp)
        XCTAssertEqual(decided.menuMotion, .lamp)
        XCTAssertEqual(decided.sphere.swayDegrees, 90)
    }

    /// The `.sortedKeys` order and the numbers as `JSONEncoder` writes them: what the core has to
    /// produce, byte for byte.
    func testWrittenThemesAreWhatWasRecorded() throws {
        let custom = try ThemeStore.decode(Data(Self.customForWriting.utf8))
        try compare(try ThemeStore.encode(.standard), with: "written-standard.json")
        try compare(try ThemeStore.encode(custom), with: "written-custom.json")
    }

    /// A file the core writes, this app reads back as the theme it came from: what lets either
    /// write the themes folder the other reads. Every theme file the app reads, and numbers and
    /// text the recorded themes do not hold.
    func testAThemeTheCoreWroteReadsBackAsItself() throws {
        var themes = [WidgetTheme.standard]
        for text in Self.files.map(\.text) + [Self.customForWriting, Self.edgesForWriting] {
            if let theme = try? ThemeStore.decode(Data(text.utf8)) { themes.append(theme) }
        }
        XCTAssertEqual(themes.count, 1 + Self.readFiles + 2)
        for theme in themes {
            XCTAssertEqual(try ThemeStore.decode(try ThemeStore.encode(theme)), theme, theme.name)
        }
    }

    /// The spellings `written-*.json` do not hold, as `JSONEncoder` writes them: numbers either
    /// side of where the exponent form begins, and the text it escapes or leaves alone.
    func testTheCoreSpellsNumbersAndTextAsJSONEncoderDoes() throws {
        let theme = try ThemeStore.decode(Data(Self.edgesForWriting.utf8))
        let written = try ThemeStore.encode(theme)
        let expected = [
            "\"name\" : \"a\\/b \\\"q\\\" \\\\ \\t \\u0001 \u{7F} 🙂 \u{2028} e\u{0301}\"",
            ##""\/" : "#000001""##, ##""\u0001" : "#000002""##, ##""🙂" : "#000003""##,
            #""opacity" : -0"#, #""haloCycle" : 1e-05"#, #""swayDegrees" : 1e-07"#, #""swayCycle" : 0.0001"#,
            #""swellSeconds" : 0.3333333333333333"#, #""swellScale" : 0.30000000000000004"#,
            #""haloRadius" : 1e+16"#, #""haloOpacity" : 2e+16"#, #""haloBreathLow" : 1e+21"#,
            #""haloBreathHigh" : 123456789.125"#,
            #""opacity" : 9007199254740992"#, #""haloCycle" : 9.999999999999999e-05"#,
            #""swayDegrees" : 0.00012"#, #""swayCycle" : -1.2345e-05"#, #""swellSeconds" : 1.5e-300"#,
            #""swellScale" : -0.0001"#, #""haloRadius" : 1e+17"#, #""haloOpacity" : -2.5e-07"#,
            #""haloBreathLow" : 0.001"#, #""haloBreathHigh" : 1e-100"#,
        ]
        for line in expected {
            XCTAssertTrue(
                [",\n", "\n"].contains { written.range(of: Data((line + $0).utf8)) != nil },
                "\(line) in\n\(String(decoding: written, as: UTF8.self))")
        }
    }

    /// Every place `answer` differs from what was recorded, with what was recorded there.
    private static func differences(
        at place: String, _ recorded: Any, _ answer: Any, into found: inout [(String, Any)]
    ) {
        func step(_ key: String) -> String { place.isEmpty ? key : "\(place).\(key)" }
        switch (recorded, answer) {
        case let (recorded as [String: Any], answer as [String: Any]):
            for key in Set(recorded.keys).union(answer.keys) {
                differences(at: step(key), recorded[key] ?? NSNull(), answer[key] ?? NSNull(), into: &found)
            }
        case let (recorded as [Any], answer as [Any]) where recorded.count == answer.count:
            for (index, pair) in zip(recorded, answer).enumerated() {
                differences(at: step(String(index)), pair.0, pair.1, into: &found)
            }
        case let (recorded as NSObject, answer as NSObject) where recorded.isEqual(answer):
            break
        default:
            found.append((place, recorded))
        }
    }

    /// The closed state, recorded grey, which the core answers the built-in quiet colour.
    private static func isClosedGrey(_ place: String, _ recorded: Any) -> Bool {
        recorded as? String == "#808080" && (place.hasSuffix(".closed") || place.hasSuffix(".sessionClosed.color"))
    }

    /// How many of `files` Swift reads rather than refuses.
    private static let readFiles = 19

    // MARK: - Theme files

    private static let files: [(name: String, text: String)] = [
        ("empty", "{}"),
        ("name-only", #"{"name": "Mine"}"#),
        ("standard-written", String(decoding: (try? ThemeStore.encode(.standard)) ?? Data(), as: UTF8.self)),
        (
            "lower-case-and-alpha",
            #"""
            {"name": "Cases", "light": {"background": "e3eaf2",
              "lamps": {"idle": {"color": "#abcdef80", "motion": "dim", "fadeTo": "ffffff", "cycle": 2}},
              "attention": {"working": "0a85ff", "done": "#30d15980"},
              "colors": {"ink": "#22293380", "inkSecondaryOnDark": "#ffffffad"}},
             "dark": {"background": "#00699680"}}
            """#
        ),
        (
            "signed-digits",
            #"""
            {"name": "Signed", "dark": {"background": "#-FFFFF",
              "lamps": {"idle": {"color": "#+FFFFF", "motion": "steady", "fadeTo": "-FFFFFFF", "cycle": 2}},
              "attention": {"working": "#-0A85F", "done": "+30D159"},
              "colors": {"highlight": "#-FF9F0"}}}
            """#
        ),
        (
            "not-colours",
            #"""
            {"name": "Not colours", "dark": {"background": "red",
              "lamps": {"idle": {"color": "", "motion": "spin", "fadeTo": "#12345", "cycle": 2},
                        "executing": {"color": "#1234567", "motion": "gradient", "fadeTo": "#GGGGGG", "cycle": 3}},
              "attention": {"working": "#GGGGGG", "done": "#1234"},
              "colors": {"highlight": "#1234567", "ink": "blue"}}}
            """#
        ),
        ("null-look", #"{"dark": null}"#),
        ("null-dictionary-value", #"{"dark": {"attention": {"working": null}}}"#),
        ("null-lamp-value", #"{"dark": {"lamps": {"idle": null}}}"#),
        (
            "null-fields",
            #"{"name": null, "light": {"background": null, "opacity": null, "lamps": null, "menu": null}}"#
        ),
        ("null-timing", #"{"timing": {"widget": null, "dot": {"corner": null}}}"#),
        (
            "lamp-missing-field",
            ##"{"dark": {"lamps": {"idle": {"color": "#FFFFFF", "motion": "dim", "fadeTo": "#FFFFFF"}}}}"##
        ),
        ("word-for-number", #"{"dark": {"opacity": "high"}}"#),
        ("number-for-flag", #"{"dark": {"sphere": {"halo": 1}}}"#),
        ("flag-for-number", #"{"dark": {"sphere": {"haloCycle": true}}}"#),
        ("list-for-object", #"{"light": {"lamps": []}}"#),
        ("number-for-name", #"{"name": 7}"#),
        ("word-for-timing", #"{"timing": {"menuBar": {"emptyMark": "half"}}}"#),
        ("not-json", "{"),
        ("list", "[]"),
        ("text", #""text""#),
        ("nothing", ""),
        (
            "out-of-range",
            #"""
            {"name": "Ranges", "dark": {"opacity": 3,
              "lamps": {"idle": {"color": "#FFFFFF", "motion": "dim", "fadeTo": "#000000", "cycle": 0.01},
                        "executing": {"color": "#FFFFFF", "motion": "dim", "fadeTo": "#000000", "cycle": 99}},
              "attentionMotion": {"working": {"motion": "gradient", "fadeTo": "#000000", "cycle": 50},
                                  "done": {"motion": "dim", "cycle": 0}},
              "sphere": {"haloCycle": 0, "swayDegrees": 900, "swayCycle": -1, "swellSeconds": 10,
                         "swellScale": 5, "haloRadius": 0, "haloOpacity": 2, "haloBreathLow": -1, "haloBreathHigh": 9}},
             "light": {"opacity": 0},
             "timing": {"widget": {"highlightSeconds": 999, "hoverWashLight": -1, "glassTint": 7},
                        "menuBar": {"emptyMark": 5, "dimNeedsYou": -2},
                        "dot": {"ringDiameter": 1, "inset": 9999, "corner": "bottomLeft"}}}
            """#
        ),
        (
            "lamps-by-hand",
            #"""
            {"name": "By hand", "dark": {
              "attentionLamps": {"working": "executing", "needsPerson": "idle", "done": "mostSessions", "quiet": "bogus"},
              "menu": {"colors": "lamp", "motion": "lamp"}}}
            """#
        ),
        (
            "most-sessions",
            #"""
            {"name": "Most sessions", "dark": {
              "attentionLamps": {"working": "mostSessions", "needsPerson": "mostSessions", "done": "mostSessions",
                                 "quiet": "mostSessions", "closed": "mostSessions"},
              "attentionMotion": {"working": {"motion": "gradient", "fadeTo": "#0A85FF", "cycle": 2},
                                  "needsPerson": {"motion": "gradient", "fadeTo": "#000000", "cycle": 3},
                                  "done": {"motion": "dim"}, "quiet": {"motion": "wobble", "fadeTo": "nope"}},
              "menu": {"colors": "lamp", "motion": "state"}}}
            """#
        ),
        (
            "follows-lamps-but-menu",
            #"""
            {"name": "Lamps but menu", "light": {
              "attentionLamps": {"working": "planning", "needsPerson": "failed", "done": "completed", "quiet": "idle"},
              "menu": {"colors": "state", "motion": "none"}},
             "dark": {"attentionLamps": {"working": "planning", "needsPerson": "failed", "done": "completed", "quiet": "idle"},
              "menu": {"colors": "lamp", "motion": "bogus"}}}
            """#
        ),
        (
            "unknown-keys",
            #"""
            {"name": "Unknown", "colour": "spelt wrong", "dark": {"glow": 1,
              "lamps": {"flying": {"color": "#FFFFFF", "motion": "dim", "fadeTo": "#000000", "cycle": 2}},
              "attention": {"sleepy": "#123456"}, "colors": {"zRole": "#654321"},
              "attentionLamps": {"sleepy": "idle"}}}
            """#
        ),
        ("duplicate-key", #"{"name": "First", "name": "Second"}"#),
        (
            "materials",
            #"{"light": {"material": "clearGlass", "opacity": 0.05}, "dark": {"material": "solid", "opacity": 1}}"#
        ),
        ("frosted-and-unknown", #"{"light": {"material": "frosted"}, "dark": {"material": "bogus"}}"#),
        (
            "number-forms",
            #"{"light": {"opacity": 1.0}, "dark": {"opacity": 1e-1, "sphere": {"swellScale": 1.0000000000000002}}}"#
        ),
        ("timing-left", #"{"timing": {"dot": {"corner": "topLeft"}, "widget": {"rowMoveSeconds": 0.3}}}"#),
        (
            "glass-roles",
            ##"{"light": {"colors": {"glassLight": "#FFFFFF80"}}, "dark": {"colors": {"glassDark": "nope"}}}"##
        ),
    ]

    /// Unknown keys that tell `.sortedKeys`' order apart — case, digits, a prefix pair, a letter
    /// outside ASCII — and numbers whose spelling is a question of its own.
    private static let customForWriting = #"""
        {"name": "Written", "dark": {"opacity": 0.1,
          "attention": {"Ab": "#000001", "ab": "#000002", "a10": "#000003", "a2": "#000004",
                        "é": "#000005", "a": "#000006", "aa": "#000007", "Z": "#000008", "_": "#000009"},
          "sphere": {"swellScale": 1.0000000000000002, "haloOpacity": 5e-324}},
         "light": {"opacity": 1.0}}
        """#

    /// Numbers `JSONEncoder` may spell otherwise than a shortest round trip, and text it escapes.
    private static let edgesForWriting = #"""
        {"name": "a/b \"q\" \\ \t \u0001 \u007f 🙂 \u2028 e\u0301",
         "dark": {"opacity": -0.0,
          "attention": {"/": "#000001", "\u0001": "#000002", "🙂": "#000003", "e\u0301": "#000004", "é": "#000005"},
          "sphere": {"haloCycle": 1e-05, "swayDegrees": 1e-07, "swayCycle": 0.0001, "swellSeconds": 0.3333333333333333,
                     "swellScale": 0.30000000000000004, "haloRadius": 1e16, "haloOpacity": 2e16,
                     "haloBreathLow": 1e21, "haloBreathHigh": 123456789.125}},
         "light": {"opacity": 9007199254740993,
          "sphere": {"haloCycle": 9.999999999999999e-05, "swayDegrees": 0.00012, "swayCycle": -1.2345e-05,
                     "swellSeconds": 1.5e-300, "swellScale": -0.0001, "haloRadius": 1e17,
                     "haloOpacity": -2.5e-07, "haloBreathLow": 0.001, "haloBreathHigh": 1e-100}}}
        """#

    private struct FileCase: Encodable {
        let name: String
        let file: String
        /// What Swift read, as `JSONEncoder` writes it back.
        let read: WidgetTheme?
        let refused: Refusal?
        let light: RecordedLook?
        let dark: RecordedLook?
        /// The timing in use: the theme's, held to its ranges.
        let timing: WidgetTheme.Timing?
    }

    private struct Refusal: Encodable {
        /// `notJson`, `missing` or `wrongKind`, as the core names them.
        let kind: String
        /// Where in the file, keys joined by `.`.
        let at: String
        /// Foundation's words, which change with the system: recorded, not compared.
        let words: String
    }

    private func fileCase(_ file: (name: String, text: String)) -> FileCase {
        do {
            let theme = try ThemeStore.decode(Data(file.text.utf8))
            return FileCase(
                name: file.name, file: file.text, read: theme, refused: nil,
                light: decisions(theme.light, dark: false, timing: theme.timing.clamped),
                dark: decisions(theme.dark, dark: true, timing: theme.timing.clamped),
                timing: theme.timing.clamped)
        } catch {
            return FileCase(
                name: file.name, file: file.text, read: nil, refused: refusal(error), light: nil, dark: nil,
                timing: nil)
        }
    }

    private func refusal(_ error: Error) -> Refusal {
        func at(_ path: [CodingKey]) -> String {
            path.map { $0.intValue.map(String.init) ?? $0.stringValue }.joined(separator: ".")
        }
        let words = error.localizedDescription
        switch error as? DecodingError {
        case let .keyNotFound(key, context):
            return Refusal(kind: "missing", at: at(context.codingPath + [key]), words: words)
        case let .valueNotFound(_, context):
            return Refusal(kind: "missing", at: at(context.codingPath), words: words)
        case let .typeMismatch(_, context):
            return Refusal(kind: "wrongKind", at: at(context.codingPath), words: words)
        case let .dataCorrupted(context):
            return Refusal(
                kind: context.codingPath.isEmpty ? "notJson" : "corrupted", at: at(context.codingPath), words: words)
        default:
            return Refusal(kind: "other", at: "", words: words)
        }
    }

    // MARK: - What a look decides

    private struct RecordedLook: Encodable {
        let lamps: [String: Style]
        let roles: [String: String]
        let ownAccents: [String: String]
        /// `own`, `mostSessions` or the lamp's phase.
        let sources: [String: String]
        let followsLamps: Bool
        let dependsOnSessionPhases: Bool
        let background: String
        let backgroundTakesDarkText: Bool
        let material: String
        let opacity: Double
        let sphere: WidgetTheme.Sphere
        /// On this Mac, which has glass, with Reduce Transparency off.
        let textBackground: String
        let text: TextColours
        /// For each count of sessions by phase the look is asked about: one, empty, unless a
        /// state's colour follows where most of its sessions are.
        let samples: [Sample]
    }

    private struct Style: Encodable {
        let color: String
        let motion: String
        let fadeTo: String
        let cycle: Double
    }

    private struct TextColours: Encodable {
        let darkText: Bool
        let text: String
        let secondary: String
        let warning: String
        let hoverWash: Double
    }

    private struct Sample: Encodable {
        let phases: [String: Int]
        let accents: [String: String]
        let marks: [String: Style]
        /// Only for no sessions and one in every phase: a menu line reads a lamp, not a count.
        let menuMarks: [String: Style]?
        let cells: [Cell]
    }

    private struct Cell: Encodable {
        let attention: String
        let count: Int
        let accent: String
        let breathDepth: Double
        let cycle: Double
        let fadeTo: String?
    }

    private func decisions(_ look: WidgetTheme.Look, dark: Bool, timing: WidgetTheme.Timing) -> RecordedLook {
        let saved = (ThemeInUse.look, ThemeInUse.timing)
        ThemeInUse.look = look
        ThemeInUse.timing = timing
        defer { (ThemeInUse.look, ThemeInUse.timing) = saved }

        let attentions = SessionAttention.allCases
        let background = look.widgetBackground
        let textBackground = look.widgetMaterial.drawn(reducesTransparency: false).textBackground(for: look, dark: dark)
        let phaseSamples: [[SessionPhase: Int]] =
            look.dependsOnSessionPhases ? Self.phaseSamples : [[:]]
        return RecordedLook(
            lamps: Dictionary(
                uniqueKeysWithValues: SessionPhase.allCases.map { ($0.rawValue, style(look.lampScheme.style(for: $0))) }
            ),
            roles: Dictionary(
                uniqueKeysWithValues: WidgetTheme.Role.allCases.map { ($0.rawValue, hex(look.color($0))) }),
            ownAccents: Dictionary(
                uniqueKeysWithValues: attentions.map { ($0.rawValue, hex(look.ownAccent(for: $0))) }),
            sources: Dictionary(
                uniqueKeysWithValues: attentions.map { attention in
                    let source =
                        switch look.colourSource(for: attention) {
                        case .own: "own"
                        case .mostSessions: "mostSessions"
                        case let .lamp(phase): phase.rawValue
                        }
                    return (attention.rawValue, source)
                }),
            followsLamps: look.followsLamps,
            dependsOnSessionPhases: look.dependsOnSessionPhases,
            background: hex(background.color),
            backgroundTakesDarkText: background.isLight,
            material: look.widgetMaterial.rawValue,
            opacity: Double(look.widgetOpacity),
            sphere: look.sphereMotion,
            textBackground: hex(textBackground.color),
            text: TextColours(
                darkText: textBackground.isLight, text: hex(textBackground.foregroundColor),
                secondary: hex(textBackground.secondaryForegroundColor), warning: hex(textBackground.warningColor),
                hoverWash: Double(textBackground.hoverColor.alphaComponent)),
            samples: phaseSamples.enumerated().map { index, phases in
                Sample(
                    phases: Dictionary(uniqueKeysWithValues: phases.map { ($0.key.rawValue, $0.value) }),
                    accents: Dictionary(
                        uniqueKeysWithValues: attentions.map {
                            ($0.rawValue, hex(look.accent(for: $0, phases: phases)))
                        }),
                    marks: Dictionary(
                        uniqueKeysWithValues: SessionAttention.counted.map {
                            ($0.rawValue, style(look.markStyle(for: $0, phases: phases)))
                        }),
                    menuMarks: index < 2
                        ? Dictionary(
                            uniqueKeysWithValues: SessionPhase.allCases.map {
                                ($0.rawValue, style(look.menuMarkStyle(for: $0, phases: phases)))
                            }) : nil,
                    cells: MenuBarIconCell.cells(
                        for: SessionAttentionCounts(needsPerson: 1, working: 2, done: 0, quiet: 3), look: look,
                        phases: phases
                    ).map {
                        Cell(
                            attention: $0.attention.rawValue, count: $0.count, accent: hex($0.accent),
                            breathDepth: Double($0.breathDepth), cycle: $0.cycle, fadeTo: $0.fadeTo.map(hex))
                    })
            })
    }

    /// No sessions; one in every phase; and for each phase, two there and one in every other —
    /// so each phase wins once, and the ties fall to the lead phase.
    private static let phaseSamples: [[SessionPhase: Int]] =
        [[:], Dictionary(uniqueKeysWithValues: SessionPhase.allCases.map { ($0, 1) })]
        + SessionPhase.allCases.map { winner in
            Dictionary(uniqueKeysWithValues: SessionPhase.allCases.map { ($0, $0 == winner ? 2 : 1) })
        }

    private func style(_ style: LampStyle) -> Style {
        Style(
            color: hex(style.color), motion: style.motion.rawValue, fadeTo: hex(style.gradientColor),
            cycle: style.animationCycle)
    }

    private func hex(_ colour: NSColor) -> String {
        colour.srgbHexWithAlpha ?? "not sRGB"
    }

    // MARK: - Text on a background

    private struct Background: Encodable {
        let background: String
        /// The colour Swift draws for it: the default background when the spelling is not one.
        let drawn: String
        let darkText: Bool
    }

    /// Every grey, the boundary's neighbours in colour, and spellings that are not colours.
    private static var backgrounds: [Background] {
        let greys = (0...255).map { String(format: "#%02X%02X%02X", $0, $0, $0) }
        let others = [
            "#FFFFFF", "#000000", "#006996", "#E3EAF2", "#82828200", "#838383FF", "#FF0000", "#00FF00", "#0000FF",
            "#FFFF00", "#00FFFF", "#FF00FF", "#9A7A9A", "#7A9A7A", "#B05050", "#50A050", "#2CA0FF", "#ff9f0a",
            "838383", "red", "", "#-FFFFF",
        ]
        return (greys + others).map { spelling in
            let look = WidgetTheme.Look(background: spelling, lamps: [:])
            let background = look.widgetBackground
            return Background(
                background: spelling, drawn: background.color.srgbHexWithAlpha ?? "not sRGB",
                darkText: background.isLight)
        }
    }

    // MARK: - Folders

    private struct FolderCase: Encodable {
        let name: String
        let files: [FolderFile]
        /// The themes offered, in order, under their names.
        let themes: [String]
        /// Which theme each file became.
        let fileOf: [String: String]
        /// The files that are not themes.
        let problems: [String]
    }

    private struct FolderFile: Encodable {
        let file: String
        let text: String
    }

    private static func named(_ name: String) -> String {
        let data = try? JSONEncoder().encode(["name": name])
        return data.map { String(decoding: $0, as: UTF8.self) } ?? "{}"
    }

    private static let folders: [(name: String, files: [(String, String)])] = [
        (
            "file-order",
            [
                ("b.json", named("B")), ("a.json", named("A")), ("a2.json", named("A2")),
                ("a10.json", named("A10")), ("notes.txt", named("Notes")), (".json", named("Bare")),
                ("x.JSON", named("Upper extension")), ("y.json.bak", named("Backup")), ("_.json", named("Underscore")),
                ("-.json", named("Dash")), ("0.json", named("Zero")),
            ]
        ),
        (
            "names",
            [
                ("01.json", named("Default")), ("02.json", named("")), ("03.json", named("  Spaced  ")),
                ("04.json", named("\nNewline\n")), ("05.json", named("\u{00A0}No-break\u{00A0}")),
                ("06.json", named("\u{2028}Line separator\u{2029}")), ("07.json", named("\u{3000}Ideographic")),
                ("08.json", named("\u{200B}Zero width")), ("09.json", named("\u{FEFF}Byte order mark")),
                ("10.json", named("\u{85}Next line")), ("11.json", named("Dup")), ("12.json", named("Dup")),
                ("13.json", named("Dup")), ("14.json", named("Dup 2")), ("15.json", "{}"),
                ("16.json", named("Untitled Theme")), ("17.json", named("Default (file)")),
                ("18.json", named("\u{00E9}t\u{00E9}")), ("19.json", named("e\u{0301}te\u{0301}")),
                ("20.json", named(" \t")),
            ]
        ),
        (
            "problems",
            [
                ("a.json", named("Good")), ("b.json", "{"), ("c.json", #"{"dark": null}"#),
                ("d.json", #"{"light": {"opacity": "high"}}"#), ("e.json", named("Also good")),
            ]
        ),
    ]

    private func folderCase(_ folder: (name: String, files: [(String, String)])) throws -> FolderCase {
        let url = FileManager.default.temporaryDirectory
            .appendingPathComponent("AgentWatchThemeFixture.\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: url, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: url) }
        for (file, text) in folder.files {
            try Data(text.utf8).write(to: url.appendingPathComponent(file))
        }
        let store = ThemeStore(preferences: try isolatedPreferences(), folder: url)
        let fileOf = Dictionary(
            uniqueKeysWithValues: store.customThemes.compactMap { theme in
                store.file(of: theme.name).map { ($0.lastPathComponent, theme.name) }
            })
        return FolderCase(
            name: folder.name, files: folder.files.map { FolderFile(file: $0.0, text: $0.1) },
            themes: store.themes.map(\.name), fileOf: fileOf,
            problems: store.problems.map { String($0.prefix { $0 != ":" }) })
    }

    // MARK: - Files

    private func compare(_ bytes: Data, with name: String) throws {
        try FixtureFile.assertRecorded(bytes, at: Self.fixtures.appendingPathComponent(name), of: Self.self, name)
    }
}
