import Foundation
import XCTest

@testable import AgentWatchApp

extension XCTestCase {
    /// A settings file of this test's own, in a folder removed when the test ends.
    ///
    /// This replaced a `UserDefaults` suite, and the reason is worth keeping: `cfprefsd`
    /// writes a file per suite into `~/Library/Preferences` and nothing a test can call takes
    /// it away again — `removePersistentDomain`, `removeSuite` and deleting the file by hand
    /// all leave one behind, the last because the daemon writes it back at exit. Over 2500 of
    /// them had collected in the running person's home folder. A file in the temporary folder
    /// is deleted by asking, needs no cross-process lock, and cannot outlive the test.
    /// - Parameter text: what the file holds, as a person's own hand left it.
    func isolatedPreferences(holding text: String? = nil) throws -> PreferenceFile {
        let scratch = ProcessInfo.processInfo.environment["AGENT_WATCH_TEST_SCRATCH"]
        let parent = scratch.map { URL(fileURLWithPath: $0) } ?? FileManager.default.temporaryDirectory
        let directory =
            parent
            .appendingPathComponent("AgentWatchPreferences.\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        addTeardownBlock {
            try? FileManager.default.removeItem(at: directory)
        }
        try text.map { try Data($0.utf8).write(to: directory.appendingPathComponent("settings.json")) }
        return PreferenceFile(directoryURL: directory)
    }
}
