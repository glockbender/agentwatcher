import AgentWatchCore
import AgentWatchCoreBridge
import Foundation
import XCTest

/// The folders each agent keeps its files in, and how the two sides of the socket agree on
/// which one an event came from without a path ever crossing it.
final class AgentFoldersTests: XCTestCase {
    private let home = URL(fileURLWithPath: "/Users/someone", isDirectory: true)

    func testEachAgentHasItsDefaultFolderFirst() {
        let folders = AgentFolders(
            home: home, extra: [.codex: ["/Users/someone/.codex-work", "/Users/someone/.codex-personal"]])

        XCTAssertEqual(
            folders.folders(for: .codex).map(\.path),
            ["/Users/someone/.codex", "/Users/someone/.codex-work", "/Users/someone/.codex-personal"])
        XCTAssertEqual(folders.folders(for: .claude).map(\.path), ["/Users/someone/.claude"])
    }

    /// The same folder twice would mean the same hooks installed twice and two rows arguing
    /// about one file; a relative path says nothing about where it is.
    func testAFolderIsListedOnceAndOnlyWhenItIsAnAbsolutePath() {
        let folders = AgentFolders(
            home: home,
            extra: [
                .codex: [
                    "/Users/someone/.codex", "/Users/someone/.codex-work", "/Users/someone/.codex-work/",
                    ".codex-relative", "",
                ]
            ])

        XCTAssertEqual(folders.extraFolders(for: .codex).map(\.path), ["/Users/someone/.codex-work"])
    }

    /// The sender starts from the path the agent wrote under and the app from the path a person
    /// picked. `/tmp` is a link, so the same folder reaches the two sides spelled two ways. A
    /// real folder, because both spellings meet only for a folder that is there — and an agent
    /// writes only into one that is.
    func testOneFolderSpelledTwoWaysHasOneLabel() throws {
        let picked = URL(fileURLWithPath: "/tmp/agent-watch-folder-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: picked, withIntermediateDirectories: true)
        addTeardownBlock { try? FileManager.default.removeItem(at: picked) }
        let written = URL(fileURLWithPath: "/private" + picked.path, isDirectory: true)

        XCTAssertEqual(AgentFolders.label(of: picked), AgentFolders.label(of: written))
        XCTAssertNotEqual(AgentFolders.label(of: picked), AgentFolders.label(of: home))
    }

    func testAListedFolderIsNotTheDefault() {
        let work = URL(fileURLWithPath: "/Users/someone/.codex-work", isDirectory: true)
        let folders = AgentFolders(home: home, extra: [.codex: [work.path]])

        XCTAssertTrue(folders.isDefault(URL(fileURLWithPath: "/Users/someone/.codex/"), for: .codex))
        XCTAssertFalse(folders.isDefault(work, for: .codex))
    }

}
