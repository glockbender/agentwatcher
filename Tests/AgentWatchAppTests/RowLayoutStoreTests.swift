import AgentWatchCore
import AgentWatchCoreBridge
import XCTest

@testable import AgentWatchApp

/// The template as it is kept between launches.
///
/// Flat keys, the way the lamp colours were kept one per phase: `PreferenceFile` takes a string, a
/// number or a flag and nothing else, and the order reads as a line a person can correct by
/// hand. The tests here are about what a hand-corrected — or older, or newer — file does.
final class RowLayoutStoreTests: XCTestCase {
    func testAFileThatSaysNothingGivesTheRowTheAppAlwaysDrew() throws {
        let store = RowLayoutStore(preferences: try isolatedPreferences())

        XCTAssertEqual(store.layout, .standard)
    }

    func testAnOrderWrittenToTheFileIsTheOrderRead() throws {
        let preferences = try isolatedPreferences()
        preferences.set("lamp,name,gap,timer", forKey: "rowLayout.parts")
        let store = RowLayoutStore(preferences: preferences)

        XCTAssertEqual(store.layout.parts, [.lamp, .name, .gap, .timer])
    }

    /// The file is meant to be corrected by hand, and a hand writes `timer, lamp` rather than
    /// `timer,lamp`. Costing nothing to allow, and the alternative is a part silently missing
    /// from somebody's row with the file in front of them saying it is there.
    func testAnOrderWrittenByHandWithSpacesIsReadTheSame() throws {
        let preferences = try isolatedPreferences()
        preferences.set("timer, lamp, name, gap", forKey: "rowLayout.parts")
        preferences.set("shell, tool", forKey: "rowLayout.counterKinds")
        let store = RowLayoutStore(preferences: preferences)

        XCTAssertEqual(store.layout.parts, [.timer, .lamp, .name, .gap])
        XCTAssertEqual(store.layout.counterKinds, [.shell, .tool])
    }

    /// The file lists the kinds to count, so a kind added to the app after the file was
    /// written is not counted until somebody ticks it — the reason `TROUBLESHOOTING.md` has an
    /// entry for the MCP server's question. A file written whole is never rewritten behind its
    /// owner's back; see the seeding test below.
    func testAKindAddedAfterTheFileWasWrittenIsNotCountedUntilTicked() throws {
        let preferences = try isolatedPreferences()
        preferences.set("shell,subagent,backgroundTask,compaction,advisor,tool", forKey: "rowLayout.counterKinds")
        preferences.set("timer,lamp,agent,fault,name,gap,counters,context", forKey: "rowLayout.parts")
        let store = RowLayoutStore(preferences: preferences)

        XCTAssertFalse(store.layout.counterKinds.contains(.elicitation))
        XCTAssertTrue(RowLayout.standard.counterKinds.contains(.elicitation), "a fresh install counts it")
    }

    /// A file written by a later version names parts this one has never heard of. Dropping
    /// them quietly is the same fail-open rule monitoring follows: a row missing one part is
    /// worth more than no row at all, and refusing the file would leave the widget empty.
    func testAPartThisVersionDoesNotKnowIsDropped() throws {
        let preferences = try isolatedPreferences()
        preferences.set("timer,usageLimits,name,gap", forKey: "rowLayout.parts")
        let store = RowLayoutStore(preferences: preferences)

        XCTAssertEqual(store.layout.parts, [.timer, .name, .gap])
    }

    func testATemplateWrittenByTheWindowIsTheOneReadBack() throws {
        let preferences = try isolatedPreferences()
        let store = RowLayoutStore(preferences: preferences)
        let chosen = RowLayout(
            parts: [.lamp, .name, .gap, .branch, .resources],
            flexible: .branch,
            counterKinds: [.shell],
            nameStyle: .title,
            contextStyle: .both,
            resourceStyle: .processor,
            reservesDismissColumn: true
        )

        store.setLayout(chosen)

        XCTAssertEqual(RowLayoutStore(preferences: preferences).layout, chosen)
    }

    // MARK: - What a launch writes

    /// The file says what the widget is going to do rather than leaving it to the source, so
    /// the launch that finds no template writes the app's own out in full.
    func testALaunchWithNoTemplateWritesTheAppsOwnOut() throws {
        let preferences = try isolatedPreferences()
        let store = RowLayoutStore(preferences: preferences)

        preferences.seed(store.defaultValues)

        XCTAssertEqual(store.layout, .standard)
        XCTAssertEqual(
            preferences.string(forKey: "rowLayout.parts"),
            "timer,lamp,agent,fault,name,gap,counters,context"
        )
    }

    /// And a row somebody has arranged survives every launch after it: seeding fills in the
    /// keys a file lacks and touches nothing it already holds.
    func testATemplateInTheFileSurvivesTheNextLaunchsSeeding() throws {
        let preferences = try isolatedPreferences()
        preferences.set("lamp,name,gap", forKey: "rowLayout.parts")
        let store = RowLayoutStore(preferences: preferences)

        preferences.seed(store.defaultValues)

        XCTAssertEqual(store.layout.parts, [.lamp, .name, .gap])
    }

    // MARK: - Cases the Rust core had alone

    func testWithoutAReadableOrderEveryOtherKeyIsPassedOver() throws {
        let unreadable: [(String, (PreferenceFile) -> Void)] = [
            ("a part nobody knows", { $0.set("usageLimits", forKey: "rowLayout.parts") }),
            ("empty", { $0.set("", forKey: "rowLayout.parts") }),
            ("commas and a space", { $0.set(" , ", forKey: "rowLayout.parts") }),
            ("a number", { $0.set(1.0, forKey: "rowLayout.parts") }),
        ]
        for (name, write) in unreadable {
            let preferences = try isolatedPreferences()
            preferences.set("title", forKey: "rowLayout.nameStyle")
            preferences.set("shell", forKey: "rowLayout.counterKinds")
            preferences.set(true, forKey: "rowLayout.reservesDismissColumn")
            write(preferences)

            XCTAssertEqual(RowLayoutStore(preferences: preferences).layout, .standard, name)
        }
    }

    func testCounterKindsThatSayNothingKnownCountThemAll() throws {
        let spellings: [(String, (PreferenceFile) -> Void)] = [
            ("a kind nobody knows", { $0.set("usageLimits", forKey: "rowLayout.counterKinds") }),
            ("empty", { $0.set("", forKey: "rowLayout.counterKinds") }),
            ("a comma", { $0.set(",", forKey: "rowLayout.counterKinds") }),
            ("a flag", { $0.set(true, forKey: "rowLayout.counterKinds") }),
        ]
        for (name, write) in spellings {
            let preferences = try isolatedPreferences()
            preferences.set("counters,gap", forKey: "rowLayout.parts")
            write(preferences)

            XCTAssertEqual(
                RowLayoutStore(preferences: preferences).layout.counterKinds, Set(ActivityKind.allCases), name)
        }
    }

    func testOnlyThePiecesOfAListAreTrimmed() throws {
        let preferences = try isolatedPreferences()
        preferences.set(",,timer,, name ,branch,gap,", forKey: "rowLayout.parts")
        preferences.set(" branch", forKey: "rowLayout.flexible")
        preferences.set("title ", forKey: "rowLayout.nameStyle")
        preferences.set("effort", forKey: "rowLayout.modelStyle")
        preferences.set("Both", forKey: "rowLayout.contextStyle")
        preferences.set("processor", forKey: "rowLayout.resourceStyle")

        let layout = RowLayoutStore(preferences: preferences).layout

        XCTAssertEqual(layout.parts, [.timer, .name, .branch, .gap])
        XCTAssertEqual(layout.flexible, .name, "the choice is matched as written")
        XCTAssertEqual(layout.nameStyle, .fallback)
        XCTAssertEqual(layout.modelStyle, .effort)
        XCTAssertEqual(layout.contextStyle, .percent, "spelled with case")
        XCTAssertEqual(layout.resourceStyle, .processor)
    }

    /// `.whitespaces` takes the tab and the space separators, the zero-width space with them,
    /// and no line break. Measured on macOS 27.2: `Fixtures/RowLayout/whitespaces.json` holds
    /// every scalar it takes.
    func testAPieceIsTrimmedOfSpacesAndTabsButNotOfLineBreaks() throws {
        let preferences = try isolatedPreferences()
        preferences.set("\ttimer\u{A0},\u{3000}lamp\u{2009},\u{200B}agent,name\n,\rgap", forKey: "rowLayout.parts")

        XCTAssertEqual(RowLayoutStore(preferences: preferences).layout.parts, [.timer, .lamp, .agent, .gap])
    }

    func testOnlyABooleanHoldsTheDismissColumnOpen() throws {
        let read = { (write: (PreferenceFile) -> Void) throws -> Bool in
            let preferences = try self.isolatedPreferences()
            preferences.set("lamp,gap", forKey: "rowLayout.parts")
            write(preferences)
            return RowLayoutStore(preferences: preferences).layout.reservesDismissColumn
        }

        XCTAssertTrue(try read { $0.set(true, forKey: "rowLayout.reservesDismissColumn") })
        XCTAssertFalse(try read { $0.set(false, forKey: "rowLayout.reservesDismissColumn") })
        XCTAssertFalse(try read { $0.set(1.0, forKey: "rowLayout.reservesDismissColumn") })
        XCTAssertFalse(try read { $0.set("true", forKey: "rowLayout.reservesDismissColumn") })
    }

    func testTheStandardTemplateIsWrittenAsTheseValues() throws {
        XCTAssertEqual(
            RowLayoutStore(preferences: try isolatedPreferences()).defaultValues,
            [
                "rowLayout.parts": .string("timer,lamp,agent,fault,name,gap,counters,context"),
                "rowLayout.flexible": .string("name"),
                "rowLayout.nameStyle": .string("fallback"),
                "rowLayout.modelStyle": .string("plain"),
                "rowLayout.contextStyle": .string("percent"),
                "rowLayout.resourceStyle": .string("memory"),
                "rowLayout.counterKinds": .string("shell,subagent,backgroundTask,compaction,advisor,elicitation,tool"),
                "rowLayout.reservesDismissColumn": .bool(false),
            ])
    }

    func testAChosenTemplateIsWrittenAsTheseValues() throws {
        let preferences = try isolatedPreferences()
        let chosen = RowLayout(parts: [.lamp, .gap, .context]).changing(
            counterKinds: [.tool, .shell], nameStyle: .title, modelStyle: .effort, contextStyle: .tokens,
            resourceStyle: .both, reservesDismissColumn: true)

        RowLayoutStore(preferences: preferences).setLayout(chosen)

        XCTAssertEqual(preferences.string(forKey: "rowLayout.parts"), "lamp,gap,context")
        XCTAssertEqual(preferences.string(forKey: "rowLayout.flexible"), "")
        XCTAssertEqual(preferences.string(forKey: "rowLayout.nameStyle"), "title")
        XCTAssertEqual(preferences.string(forKey: "rowLayout.modelStyle"), "effort")
        XCTAssertEqual(preferences.string(forKey: "rowLayout.contextStyle"), "tokens")
        XCTAssertEqual(preferences.string(forKey: "rowLayout.resourceStyle"), "both")
        XCTAssertEqual(preferences.string(forKey: "rowLayout.counterKinds"), "shell,tool")
        XCTAssertEqual(preferences.flag(forKey: "rowLayout.reservesDismissColumn"), true)
    }

    /// A value of another type is no value: it cannot cost the row its parts, not even one as deep
    /// as a settings file may hold. Such a file can still be written.
    func testAValueNestedDeepByHandLeavesThePartsAsWritten() throws {
        let deep = String(repeating: "[", count: 124) + String(repeating: "]", count: 124)
        let preferences = try isolatedPreferences(
            holding: #"{"rowLayout.parts": "lamp,name,gap", "rowLayout.nameStyle": \#(deep)}"#)

        let layout = RowLayoutStore(preferences: preferences).layout

        XCTAssertEqual(layout.parts, [.lamp, .name, .gap])
        XCTAssertEqual(layout.nameStyle, .fallback)
        XCTAssertNotNil(WidgetSettingsCore.file(holding: preferences.allValues))
    }
}
