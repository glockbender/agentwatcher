import AgentWatchCore
import AgentWatchCoreBridge
import Foundation
import XCTest

@testable import AgentWatchApp

final class PreferenceFileTests: XCTestCase {
    func testHasNoValueBeforeAnythingIsWritten() throws {
        let preferences = PreferenceFile(directoryURL: try makeDirectory())

        XCTAssertNil(preferences.string(forKey: "widgetBackground"))
        XCTAssertNil(preferences.number(forKey: "widgetBackgroundOpacity"))
        XCTAssertNil(preferences.flag(forKey: "lockWidgetSize"))
    }

    func testAValueSurvivesIntoTheNextLaunch() throws {
        let directory = try makeDirectory()
        let preferences = PreferenceFile(directoryURL: directory)

        preferences.set("slate", forKey: "widgetBackground")
        preferences.set(0.54, forKey: "widgetBackgroundOpacity")
        preferences.set(true, forKey: "lockWidgetSize")

        let reopened = PreferenceFile(directoryURL: directory)
        XCTAssertEqual(reopened.string(forKey: "widgetBackground"), "slate")
        XCTAssertEqual(reopened.number(forKey: "widgetBackgroundOpacity"), 0.54)
        XCTAssertEqual(reopened.flag(forKey: "lockWidgetSize"), true)
    }

    func testAListOfWordsSurvivesIntoTheNextLaunch() throws {
        let directory = try makeDirectory()

        PreferenceFile(directoryURL: directory).set(["needsPerson", "done"], forKey: "menuSessionAttentions")

        let reopened = PreferenceFile(directoryURL: directory)
        XCTAssertEqual(reopened.strings(forKey: "menuSessionAttentions"), ["needsPerson", "done"])
    }

    /// A person may edit the file by hand. What is not a word in a list is not read as one, and
    /// the words beside it still are.
    func testAListKeepsItsWordsAndDropsWhatIsNotAWord() throws {
        let preferences = PreferenceFile(directoryURL: try makeDirectory())

        preferences.replace(["menuSessionAttentions": .array([.string("done"), .number(1), .null])])
        preferences.set("done", forKey: "notAList")

        XCTAssertEqual(preferences.strings(forKey: "menuSessionAttentions"), ["done"])
        XCTAssertNil(preferences.strings(forKey: "notAList"), "a single word is not a list of one")
    }

    /// `docs/guide/customizing.md` invites a person to edit this file. A file the app cannot read was read as
    /// empty, and the next write — the defaults, at launch — went straight over it: the whole
    /// lamp scheme gone for a typo, or for a write that was cut short. Kept aside instead, the
    /// way the tooling installer keeps a file it is about to change.
    func testAFileThatCannotBeReadIsKeptAsideRatherThanOverwritten() throws {
        let directory = try makeDirectory()
        let fileURL = directory.appendingPathComponent("settings.json")
        let broken = #"{"widgetBackground": "slate", "lockWidgetSize": tru"#
        try broken.write(to: fileURL, atomically: true, encoding: .utf8)

        let preferences = PreferenceFile(directoryURL: directory)
        XCTAssertNil(preferences.string(forKey: "widgetBackground"), "unreadable is not a value")
        preferences.set("graphite", forKey: "widgetBackground")

        let kept = try XCTUnwrap(preferences.unreadableFileKeptAt, "the person's own file has to survive")
        XCTAssertEqual(try String(contentsOf: kept, encoding: .utf8), broken)
        XCTAssertEqual(kept.deletingLastPathComponent().standardizedFileURL, directory.standardizedFileURL)
        XCTAssertNotNil(
            kept.lastPathComponent.range(
                of:
                    #"^settings\.json\.unreadable-\d{4}-\d\d-\d\dT\d\d-\d\d-\d\dZ-[0-9A-F]{8}(-[0-9A-F]{4}){3}-[0-9A-F]{12}$"#,
                options: .regularExpression), kept.lastPathComponent)
        XCTAssertEqual(PreferenceFile(directoryURL: directory).string(forKey: "widgetBackground"), "graphite")
    }

    /// The core's `an_unreadable_settings_file_is_kept_under_a_name_of_its_moment`.
    func testAnUnreadableSettingsFileIsKeptUnderANameOfItsMoment() throws {
        let moment = Date(timeIntervalSince1970: 1_796_610_449.9)
        let id = try XCTUnwrap(UUID(uuidString: "00010203-0405-0607-0809-ABCDEF0D0EFF"))
        let expected = "settings.json.unreadable-2026-12-07T02-27-29Z-00010203-0405-0607-0809-ABCDEF0D0EFF"
        XCTAssertEqual(WidgetSettingsCore.unreadableFileName("settings.json", at: moment, id: id), expected)
    }

    /// The moment in that name at the edges of a second and of a day, in the span the core holds a
    /// moment in (1678–2261): rounded to the millisecond, then cut to the second, as
    /// `ISO8601DateFormatter` spells it (measured on macOS 27.2).
    func testAKeptFilesNameSaysItsMomentToTheSecond() throws {
        let stamps: [(second: TimeInterval, stamp: String)] = [
            (0, "1970-01-01T00-00-00Z"), (-0.0004, "1970-01-01T00-00-00Z"), (-0.5, "1969-12-31T23-59-59Z"),
            (-1, "1969-12-31T23-59-59Z"), (0.4994, "1970-01-01T00-00-00Z"), (0.4995, "1970-01-01T00-00-00Z"),
            (0.5, "1970-01-01T00-00-00Z"), (0.9994, "1970-01-01T00-00-00Z"), (0.9995, "1970-01-01T00-00-01Z"),
            (0.9999, "1970-01-01T00-00-01Z"), (86_399.9996, "1970-01-02T00-00-00Z"),
            (1_796_610_449.9, "2026-12-07T02-27-29Z"), (1_796_610_449.999_5, "2026-12-07T02-27-30Z"),
            (-2_208_988_800, "1900-01-01T00-00-00Z"), (9_214_646_399.999_9, "2262-01-01T00-00-00Z"),
        ]
        let id = try XCTUnwrap(UUID(uuidString: "FFFFFFFF-0000-1111-2222-ABCDEF012345"))
        for (second, stamp) in stamps {
            XCTAssertEqual(
                WidgetSettingsCore.unreadableFileName(
                    "settings.json", at: Date(timeIntervalSince1970: second), id: id),
                "settings.json.unreadable-\(stamp)-FFFFFFFF-0000-1111-2222-ABCDEF012345", "\(second)")
        }
    }

    /// A file that is simply not there is not a file anybody wrote, so nothing is kept aside.
    func testAMissingFileIsNotKeptAside() throws {
        let preferences = PreferenceFile(directoryURL: try makeDirectory())

        preferences.set("slate", forKey: "widgetBackground")

        XCTAssertNil(preferences.unreadableFileKeptAt)
    }

    /// The one thing about the format that cannot be settled by reading the code: whether a
    /// number comes back as a flag. `false` and `0` mean the same thing to a property list
    /// and different things here, and a setting that reads `0` as "off" by accident would be
    /// right until the day someone stored a zero that meant zero.
    func testAValueKeepsItsKindRatherThanItsShape() throws {
        let directory = try makeDirectory()
        let preferences = PreferenceFile(directoryURL: directory)

        preferences.set(0, forKey: "aNumber")
        preferences.set(false, forKey: "aFlag")

        let reopened = PreferenceFile(directoryURL: directory)
        XCTAssertEqual(reopened.number(forKey: "aNumber"), 0)
        XCTAssertNil(reopened.flag(forKey: "aNumber"), "a stored number is not a flag")
        XCTAssertEqual(reopened.flag(forKey: "aFlag"), false)
        XCTAssertNil(reopened.number(forKey: "aFlag"), "a stored flag is not a number")
    }

    func testFailedBackupPreservesSettingsAndIsRetried() throws {
        let directory = try makeDirectory()
        let fileURL = directory.appendingPathComponent("settings.json")
        let original = Data("invalid JSON".utf8)
        try original.write(to: fileURL)
        let files = BackupFileManager()
        let preferences = PreferenceFile(fileManager: files, directoryURL: directory)

        preferences.set("mint", forKey: "widgetBackground")

        XCTAssertNil(preferences.unreadableFileKeptAt)
        XCTAssertEqual(try Data(contentsOf: fileURL), original)

        files.blocksCopy = false
        preferences.set("graphite", forKey: "widgetBackground")

        XCTAssertEqual(try Data(contentsOf: XCTUnwrap(preferences.unreadableFileKeptAt)), original)
        XCTAssertEqual(PreferenceFile(directoryURL: directory).string(forKey: "widgetBackground"), "graphite")
    }

    func testSavingResumesWhenTheUnpreservedFileIsRemoved() throws {
        let directory = try makeDirectory()
        let fileURL = directory.appendingPathComponent("settings.json")
        let original = Data("invalid JSON".utf8)
        try original.write(to: fileURL)
        let files = BackupFileManager()
        let preferences = PreferenceFile(fileManager: files, directoryURL: directory)

        preferences.set("mint", forKey: "widgetBackground")
        XCTAssertEqual(try Data(contentsOf: fileURL), original)
        try FileManager.default.moveItem(at: fileURL, to: directory.appendingPathComponent("original.json"))
        preferences.set("graphite", forKey: "widgetBackground")

        XCTAssertNil(preferences.unreadableFileKeptAt)
        XCTAssertEqual(PreferenceFile(directoryURL: directory).string(forKey: "widgetBackground"), "graphite")
    }

    /// A file that does not open may hold a person's settings, so it stays where it is, and they
    /// are back as soon as it is opened again: whole, with nothing used meanwhile among them.
    func testAFileThatCannotBeOpenedIsLeftAloneAndComesBack() throws {
        let directory = try makeDirectory()
        let fileURL = directory.appendingPathComponent("settings.json")
        let original = Data(#"{"claudeFolders":["/a"],"widgetBackground":"slate"}"#.utf8)
        try original.write(to: fileURL)
        func allow(_ permissions: Int) throws {
            try FileManager.default.setAttributes([.posixPermissions: permissions], ofItemAtPath: fileURL.path)
        }
        try allow(0)
        guard (try? Data(contentsOf: fileURL)) == nil else { throw XCTSkip("The runner can read mode 000 files") }

        let preferences = PreferenceFile(directoryURL: directory)
        preferences.seed(["widgetBackground": .string("graphite"), "widgetSizeFollowsSessions": .bool(true)])
        XCTAssertFalse(preferences.isSaved)
        XCTAssertFalse(preferences.set(.string("mint"), forKey: "widgetBackground"))
        XCTAssertEqual(preferences.string(forKey: "widgetBackground"), "mint", "until the app quits")
        XCTAssertNil(preferences.unreadableFileKeptAt)
        XCTAssertEqual(try FileManager.default.contentsOfDirectory(atPath: directory.path), ["settings.json"])
        XCTAssertFalse(preferences.openAgain())

        try allow(0o600)
        XCTAssertFalse(preferences.set(.array([.string("/b")]), forKey: "claudeFolders"), "no write opens it")
        XCTAssertEqual(try Data(contentsOf: fileURL), original)
        XCTAssertTrue(preferences.openAgain())
        XCTAssertTrue(preferences.isSaved)
        XCTAssertFalse(preferences.openAgain(), "nothing to open again")
        for file in [preferences, PreferenceFile(directoryURL: directory)] {
            XCTAssertEqual(
                file.allValues,
                ["claudeFolders": .array([.string("/a")]), "widgetBackground": .string("slate")])
        }
        XCTAssertTrue(preferences.set(.string("mint"), forKey: "widgetBackground"))
        XCTAssertEqual(PreferenceFile(directoryURL: directory).string(forKey: "widgetBackground"), "mint")
    }

    /// A file behind a link that does not parse is kept beside itself, and the link goes on
    /// leading to the settings.
    func testAFileBehindALinkThatDoesNotParseIsKeptBesideItself() throws {
        let directory = try makeDirectory()
        let fileURL = directory.appendingPathComponent("settings.json")
        let other = directory.appendingPathComponent("other", isDirectory: true)
        let target = other.appendingPathComponent("mine.json")
        try FileManager.default.createDirectory(at: other, withIntermediateDirectories: true)
        try Data("{,}".utf8).write(to: target)
        try FileManager.default.createSymbolicLink(at: fileURL, withDestinationURL: target)

        let preferences = PreferenceFile(directoryURL: directory)
        XCTAssertTrue(preferences.set(.string("mint"), forKey: "widgetBackground"))
        XCTAssertEqual(try FileManager.default.destinationOfSymbolicLink(atPath: fileURL.path), target.path)
        XCTAssertTrue(try String(contentsOf: target, encoding: .utf8).contains("mint"))
        let kept = try XCTUnwrap(preferences.unreadableFileKeptAt)
        XCTAssertEqual(try String(contentsOf: kept, encoding: .utf8), "{,}")
        XCTAssertEqual(kept.deletingLastPathComponent().lastPathComponent, "other")
        XCTAssertEqual(try FileManager.default.contentsOfDirectory(atPath: directory.path).count, 2)
    }

    /// People keep the file on another disk behind a link; without the disk the link stays.
    func testALinkToADiskThatIsAwayIsNotReplaced() throws {
        let directory = try makeDirectory()
        let fileURL = directory.appendingPathComponent("settings.json")
        let away = directory.appendingPathComponent("away/settings.json")
        try FileManager.default.createSymbolicLink(at: fileURL, withDestinationURL: away)
        let preferences = PreferenceFile(directoryURL: directory)

        XCTAssertFalse(preferences.set(.string("mint"), forKey: "widgetBackground"))
        XCTAssertEqual(try FileManager.default.destinationOfSymbolicLink(atPath: fileURL.path), away.path)

        try FileManager.default.createDirectory(
            at: away.deletingLastPathComponent(), withIntermediateDirectories: true)
        try Data(#"{"widgetBackground":"slate"}"#.utf8).write(to: away)
        XCTAssertTrue(preferences.openAgain())
        XCTAssertEqual(preferences.string(forKey: "widgetBackground"), "slate")
        XCTAssertTrue(preferences.set(.string("graphite"), forKey: "widgetBackground"))
        XCTAssertEqual(try FileManager.default.destinationOfSymbolicLink(atPath: fileURL.path), away.path)
        XCTAssertTrue(try String(contentsOf: away, encoding: .utf8).contains("graphite"), "written behind the link")

        // The disk goes while the app runs.
        try FileManager.default.removeItem(at: away.deletingLastPathComponent())
        XCTAssertFalse(preferences.set(.string("mint"), forKey: "widgetBackground"))
        XCTAssertEqual(try FileManager.default.destinationOfSymbolicLink(atPath: fileURL.path), away.path)
    }

    /// Opening the settings window tries the file again without a change to write.
    func testAFileThatOpensAgainIsTakenWithoutAChange() throws {
        let directory = try makeDirectory()
        let fileURL = directory.appendingPathComponent("settings.json")
        // A folder in the file's place does not open as a file either.
        try FileManager.default.createDirectory(at: fileURL, withIntermediateDirectories: true)
        let preferences = PreferenceFile(directoryURL: directory)
        XCTAssertFalse(preferences.openAgain())
        XCTAssertFalse(preferences.isSaved)

        try FileManager.default.removeItem(at: fileURL)
        try Data(#"{"widgetBackground":"slate"}"#.utf8).write(to: fileURL)
        XCTAssertTrue(preferences.openAgain())
        XCTAssertTrue(preferences.isSaved)
        XCTAssertEqual(preferences.string(forKey: "widgetBackground"), "slate")
    }

    func testWritesIntoAFolderThatDoesNotExistYet() throws {
        let directory = try makeDirectory().appendingPathComponent("not-created-yet", isDirectory: true)
        let preferences = PreferenceFile(directoryURL: directory)

        preferences.set("mint", forKey: "widgetBackground")

        XCTAssertEqual(PreferenceFile(directoryURL: directory).string(forKey: "widgetBackground"), "mint")
    }

    func testAForgottenValueStaysForgotten() throws {
        let directory = try makeDirectory()
        let preferences = PreferenceFile(directoryURL: directory)
        preferences.set(298, forKey: "widgetWidth")

        preferences.removeValue(forKey: "widgetWidth")

        XCTAssertNil(PreferenceFile(directoryURL: directory).number(forKey: "widgetWidth"))
    }

    /// Why the app builds exactly one of these and hands it round.
    ///
    /// Each write puts the whole document on disk from the instance's own copy of it, so two
    /// instances over one file each hold a copy that the other's writes do not reach — and
    /// the second write to land erases the first. The stores are given the file rather than
    /// making their own so that cannot be arranged by accident.
    func testStoresSharingOneFileKeepEachOthersValues() throws {
        let directory = try makeDirectory()
        let preferences = PreferenceFile(directoryURL: directory)

        ThemeStore(preferences: preferences, folder: nil).select(ThemeMode.dark)
        WidgetSettingsStore(preferences: preferences).setLocksPosition(true)

        let reopened = PreferenceFile(directoryURL: directory)
        XCTAssertEqual(ThemeStore(preferences: reopened, folder: nil).mode, .dark)
        XCTAssertTrue(WidgetSettingsStore(preferences: reopened).locksPosition)
    }

    func testSeedingFillsOnlyWhatIsMissing() throws {
        let directory = try makeDirectory()
        let preferences = PreferenceFile(directoryURL: directory)
        preferences.set("slate", forKey: "widgetBackground")

        preferences.seed([
            "widgetBackground": .string("graphite"),
            "widgetBackgroundOpacity": .number(0.96),
            "lockWidgetSize": .bool(false),
        ])

        let reopened = PreferenceFile(directoryURL: directory)
        XCTAssertEqual(reopened.string(forKey: "widgetBackground"), "slate", "a choice already made stands")
        XCTAssertEqual(reopened.number(forKey: "widgetBackgroundOpacity"), 0.96)
        XCTAssertEqual(reopened.flag(forKey: "lockWidgetSize"), false)
    }

    /// Seeding runs at every launch, so running it again must be a no-op — including for a
    /// value a person has since set back to what the default happens to be.
    func testSeedingTwiceChangesNothingTheSecondTime() throws {
        let directory = try makeDirectory()
        let preferences = PreferenceFile(directoryURL: directory)
        let defaults: [String: JSONValue] = ["widgetBackgroundOpacity": .number(0.96)]

        preferences.seed(defaults)
        preferences.set(0.4, forKey: "widgetBackgroundOpacity")
        preferences.seed(defaults)

        XCTAssertEqual(PreferenceFile(directoryURL: directory).number(forKey: "widgetBackgroundOpacity"), 0.4)
    }

    func testReplacingOverwritesWhateverIsThere() throws {
        let directory = try makeDirectory()
        let preferences = PreferenceFile(directoryURL: directory)
        preferences.set(0.4, forKey: "widgetBackgroundOpacity")

        preferences.replace(["widgetBackgroundOpacity": .number(0.96)])

        XCTAssertEqual(PreferenceFile(directoryURL: directory).number(forKey: "widgetBackgroundOpacity"), 0.96)
    }

    private func makeDirectory() throws -> URL {
        let directory = FileManager.default.temporaryDirectory
            .appendingPathComponent("AgentWatchPreferenceTests.\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        addTeardownBlock {
            try? FileManager.default.removeItem(at: directory)
        }
        return directory
    }

    /// The guide says the file is a person's to edit, and the app holds it in memory: the next change
    /// used to write the memory over the edit. A write takes in every key edited since, and its own
    /// key wins.
    func testAnEditMadeByHandSurvivesTheNextChange() throws {
        let directory = try makeDirectory()
        let fileURL = directory.appendingPathComponent("settings.json")
        let preferences = PreferenceFile(directoryURL: directory)
        var told = 0
        preferences.onEditedByHand = { told += 1 }
        preferences.replace([
            "widgetBackground": .string("slate"), "lockWidgetSize": .bool(true), "widgetScale": .number(1),
        ])
        preferences.set(false, forKey: "showsWidget")
        XCTAssertEqual(told, 0, "the app's own writes are not a person's")

        let changes: [(name: String, make: () -> Void)] = [
            ("set", { preferences.set(1.5, forKey: "widgetScale") }),
            ("replace", { preferences.replace(["widgetScale": .number(1.75), "mine0": .bool(true)]) }),
            ("seed", { preferences.seed(["widgetScale": .number(1.5)]) }),
            ("remove", { preferences.removeValue(forKey: "absent") }),
        ]
        for (index, change) in changes.enumerated() {
            let revision = preferences.revision
            // One value changed, one key added, `lockWidgetSize` or the key added before taken out.
            try Data(#"{"widgetBackground":"mint\#(index)","widgetScale":2,"mine\#(index)":true}"#.utf8).write(
                to: fileURL)
            change.make()

            let scale: JSONValue = .number([1.5, 1.75, 2, 2][index])
            for file in [preferences, PreferenceFile(directoryURL: directory)] {
                XCTAssertEqual(
                    file.allValues,
                    ["widgetBackground": .string("mint\(index)"), "widgetScale": scale, "mine\(index)": .bool(true)],
                    change.name)
            }
            XCTAssertEqual(told, index + 1, change.name)
            XCTAssertGreaterThan(preferences.revision, revision, change.name)
        }

        // The same values in another order, or the file deleted, are no edit.
        try Data(#"{"widgetScale":2,"mine3":true,"widgetBackground":"mint3"}"#.utf8).write(to: fileURL)
        preferences.set("slate", forKey: "widgetBackground")
        try FileManager.default.removeItem(at: fileURL)
        preferences.set("graphite", forKey: "widgetBackground")
        XCTAssertEqual(told, changes.count)
        XCTAssertEqual(PreferenceFile(directoryURL: directory).number(forKey: "widgetScale"), 2)
    }

    /// A store writes its whole group of keys for one change: a key it only repeats is not a change,
    /// and an edit of it stays. The Rows page, for one, writes the template whole.
    func testAGroupWrittenForOneChangeKeepsAnEditOfAnotherKey() throws {
        let directory = try makeDirectory()
        let fileURL = directory.appendingPathComponent("settings.json")
        let preferences = PreferenceFile(directoryURL: directory)
        let rows = RowLayoutStore(preferences: preferences)
        rows.setLayout(RowLayout(parts: [.lamp, .gap, .timer], reservesDismissColumn: false))
        var edited = preferences.allValues
        edited["rowLayout.reservesDismissColumn"] = .bool(true)
        try XCTUnwrap(WidgetSettingsCore.file(holding: edited)).write(to: fileURL)

        rows.setLayout(RowLayout(parts: [.lamp, .gap], reservesDismissColumn: false))

        let stored = RowLayoutStore(preferences: PreferenceFile(directoryURL: directory)).layout
        XCTAssertEqual(stored, RowLayout(parts: [.lamp, .gap], reservesDismissColumn: true))
    }

    /// Coming to the settings window takes an edit in without a change to write, and writes what the
    /// disk refused before.
    func testComingToTheSettingsTakesAnEditIn() throws {
        let directory = try makeDirectory()
        let fileURL = directory.appendingPathComponent("settings.json")
        let preferences = PreferenceFile(directoryURL: directory)
        preferences.set("slate", forKey: "widgetBackground")
        let edited = Data(#"{"widgetBackground":"mint"}"#.utf8)
        try edited.write(to: fileURL)

        preferences.lookAgain()
        XCTAssertEqual(preferences.string(forKey: "widgetBackground"), "mint")
        XCTAssertEqual(try Data(contentsOf: fileURL), edited, "a look writes nothing")
        XCTAssertEqual(preferences.takeEditedKeys(), ["widgetBackground"])
        XCTAssertEqual(preferences.takeEditedKeys(), [], "applied once")

        try FileManager.default.setAttributes([.posixPermissions: 0o500], ofItemAtPath: directory.path)
        preferences.set("graphite", forKey: "widgetBackground")
        let refused = !preferences.isSaved
        try FileManager.default.setAttributes([.posixPermissions: 0o700], ofItemAtPath: directory.path)
        try XCTSkipUnless(refused, "The runner writes into a read-only folder")
        preferences.lookAgain()
        XCTAssertTrue(preferences.isSaved)
        XCTAssertEqual(PreferenceFile(directoryURL: directory).string(forKey: "widgetBackground"), "graphite")
    }

    /// An edit with a slip in it is kept beside the file, and the settings in force stay.
    func testAnEditThatDoesNotParseIsKeptAsideAndTheSettingsStay() throws {
        let directory = try makeDirectory()
        let fileURL = directory.appendingPathComponent("settings.json")
        let preferences = PreferenceFile(directoryURL: directory)
        var kept: [URL] = []
        preferences.onKeptAside = { kept.append($0) }
        preferences.onEditedByHand = { XCTFail("nothing was taken from it") }
        preferences.replace(["widgetBackground": .string("slate"), "widgetScale": .number(1.5)])

        let broken = #"{"widgetBackground": "mint",, }"#
        try Data(broken.utf8).write(to: fileURL)
        preferences.lookAgain()
        XCTAssertEqual(kept.count, 1, "a look is enough: the window has to say it")
        preferences.set("graphite", forKey: "widgetBackground")
        preferences.set("iris", forKey: "widgetBackground")

        XCTAssertEqual(kept.count, 1, "once, not at every write after it")
        XCTAssertEqual(preferences.unreadableFileKeptAt, kept.first)
        XCTAssertEqual(try String(contentsOf: XCTUnwrap(kept.first), encoding: .utf8), broken)
        XCTAssertEqual(
            PreferenceFile(directoryURL: directory).allValues,
            ["widgetBackground": .string("iris"), "widgetScale": .number(1.5)])
    }

    /// A file that stops opening while the app runs may have been edited first, so nobody writes
    /// over it.
    func testAFileThatStopsOpeningIsLeftAlone() throws {
        let directory = try makeDirectory()
        let fileURL = directory.appendingPathComponent("settings.json")
        let preferences = PreferenceFile(directoryURL: directory)
        preferences.set("slate", forKey: "widgetBackground")
        let edited = Data(#"{"widgetBackground":"mint"}"#.utf8)
        try edited.write(to: fileURL)
        try FileManager.default.setAttributes([.posixPermissions: 0], ofItemAtPath: fileURL.path)
        guard (try? Data(contentsOf: fileURL)) == nil else { throw XCTSkip("The runner can read mode 000 files") }

        preferences.set("graphite", forKey: "widgetBackground")
        XCTAssertFalse(preferences.isSaved)

        try FileManager.default.setAttributes([.posixPermissions: 0o600], ofItemAtPath: fileURL.path)
        XCTAssertEqual(try Data(contentsOf: fileURL), edited)
        XCTAssertTrue(preferences.openAgain())
        XCTAssertEqual(preferences.string(forKey: "widgetBackground"), "mint")
    }

    /// A change the disk refused is still in force, and an edit made by hand to another key does not
    /// drop it.
    func testAnEditKeepsAChangeTheDiskRefused() throws {
        let directory = try makeDirectory()
        let fileURL = directory.appendingPathComponent("settings.json")
        let preferences = PreferenceFile(directoryURL: directory)
        preferences.replace(["widgetBackground": .string("slate"), "widgetScale": .number(1)])
        try FileManager.default.setAttributes([.posixPermissions: 0o500], ofItemAtPath: directory.path)
        preferences.set("graphite", forKey: "widgetBackground")
        let refused = !preferences.isSaved
        try FileManager.default.setAttributes([.posixPermissions: 0o700], ofItemAtPath: directory.path)
        try XCTSkipUnless(refused, "The runner writes into a read-only folder")

        try Data(#"{"widgetBackground":"slate","widgetScale":2}"#.utf8).write(to: fileURL)
        preferences.set(true, forKey: "lockWidgetSize")

        XCTAssertEqual(
            PreferenceFile(directoryURL: directory).allValues,
            ["widgetBackground": .string("graphite"), "widgetScale": .number(2), "lockWidgetSize": .bool(true)])
    }

    /// The core's `the_window_names_the_file_that_was_kept_aside`.
    func testTheSettingsWindowNamesTheFileKeptAside() {
        XCTAssertEqual(
            WidgetSettingsCore.keptAsideText("settings.json.unreadable-1"),
            "The settings file could not be read, so Agent Watch kept it as “settings.json.unreadable-1” "
                + "and started a new one.")
    }

    /// A list of folders that did not reach the disk is not reported as saved, and gets no row:
    /// hooks installed there would outlive it.
    func testAChangeTheDiskDidNotTakeIsNotSaved() throws {
        let blocked = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        addTeardownBlock { try? FileManager.default.removeItem(at: blocked) }
        try Data().write(to: blocked)
        let preferences = PreferenceFile(directoryURL: blocked)
        let settings = WidgetSettingsStore(preferences: preferences)
        XCTAssertFalse(settings.setExtraFolders(["/work"], for: .claude))
        XCTAssertEqual(settings.extraAgentFolders[.claude], [])

        try FileManager.default.removeItem(at: blocked)
        XCTAssertTrue(preferences.openAgain())
        XCTAssertTrue(settings.setExtraFolders(["/work"], for: .claude))
        XCTAssertEqual(settings.extraAgentFolders[.claude], ["/work"])
    }
}

private final class BackupFileManager: FileManager, @unchecked Sendable {
    var blocksCopy = true

    override func copyItem(at source: URL, to destination: URL) throws {
        if blocksCopy { throw CocoaError(.fileWriteNoPermission) }
        try super.copyItem(at: source, to: destination)
    }
}
