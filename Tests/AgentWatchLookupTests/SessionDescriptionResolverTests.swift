import AgentWatchCore
import Foundation
import XCTest

@testable import AgentWatchLookup

/// The on-disk shapes parsed here are undocumented internals of Claude Code and Codex.
/// These tests pin what today's files look like so a future format change fails loudly
/// in CI rather than silently dropping the topic from the widget.
final class SessionDescriptionResolverTests: XCTestCase {
    func testReadsTheCurrentClaudeTitleFromATranscriptTail() {
        let tail = lines([
            #"{"type":"user","message":{"role":"user"}}"#,
            #"{"type":"ai-title","aiTitle":"Первый заголовок","sessionId":"abc"}"#,
            #"{"type":"assistant","message":{"role":"assistant"}}"#,
            #"{"type":"ai-title","aiTitle":"AGENTS.md интеграция в CLAUDE.md","sessionId":"abc"}"#,
        ])

        XCTAssertEqual(
            SessionDescriptionResolver.claudeDescription(inTranscriptTail: tail).title,
            "AGENTS.md интеграция в CLAUDE.md",
            "Claude rewrites the title as the topic evolves, so the last one wins"
        )
    }

    func testATruncatedFirstLineDoesNotAbortTheScan() {
        let tail = Data(
            (#"aiTitle":"обрезанный мусор"}"# + "\n"
                + #"{"type":"ai-title","aiTitle":"Целый заголовок","sessionId":"abc"}"# + "\n").utf8
        )

        XCTAssertEqual(SessionDescriptionResolver.claudeDescription(inTranscriptTail: tail).title, "Целый заголовок")
    }

    func testATranscriptWithoutATitleYieldsNothing() {
        let tail = lines([#"{"type":"user","message":{"role":"user"}}"#])

        XCTAssertNil(SessionDescriptionResolver.claudeDescription(inTranscriptTail: tail).title)
    }

    func testANameThePersonGaveOutranksClaudesOwn() {
        // The order Claude Code 2.1.284 re-appends its metadata in: the name a person gave
        // comes before its own title, so the newer record is not the one that wins.
        let tail = lines([
            #"{"type":"ai-title","aiTitle":"Сгенерированный заголовок","sessionId":"abc"}"#,
            #"{"type":"last-prompt","lastPrompt":"продолжай","sessionId":"abc"}"#,
            #"{"type":"custom-title","customTitle":"Релиз 0.3","sessionId":"abc"}"#,
            #"{"type":"ai-title","aiTitle":"Сгенерированный заголовок","sessionId":"abc"}"#,
        ])

        XCTAssertEqual(SessionDescriptionResolver.claudeDescription(inTranscriptTail: tail).title, "Релиз 0.3")
    }

    func testASessionNamedAtLaunchHasANameWithoutAnAITitle() {
        // What `claude -p --name aw-name-probe` wrote, measured on Claude Code 2.1.284: no
        // `ai-title` at all, which is also every session of a person whose Claude Code
        // generates no titles.
        let tail = lines([
            #"{"type":"custom-title","customTitle":"aw-name-probe","sessionId":"abc"}"#,
            #"{"type":"agent-name","agentName":"aw-name-probe","sessionId":"abc"}"#,
            #"{"type":"user","message":{"role":"user"}}"#,
            #"{"type":"assistant","message":{"role":"assistant"}}"#,
            #"{"type":"custom-title","customTitle":"aw-name-probe","sessionId":"abc"}"#,
            #"{"type":"agent-name","agentName":"aw-name-probe","sessionId":"abc"}"#,
        ])

        XCTAssertEqual(SessionDescriptionResolver.claudeDescription(inTranscriptTail: tail).title, "aw-name-probe")
    }

    func testANameTakenBackLeavesClaudesOwnTitle() {
        for cleared in [#""""#, #""   ""#] {
            let tail = lines([
                #"{"type":"custom-title","customTitle":"Старое имя","sessionId":"abc"}"#,
                #"{"type":"custom-title","customTitle":\#(cleared),"sessionId":"abc"}"#,
                #"{"type":"ai-title","aiTitle":"Сгенерированный заголовок","sessionId":"abc"}"#,
            ])

            XCTAssertEqual(
                SessionDescriptionResolver.claudeDescription(inTranscriptTail: tail).title,
                "Сгенерированный заголовок",
                "the newest name decides, and an empty one means there is none: \(cleared)"
            )
        }
    }

    func testAPromptThatReadsLikeTheRecordDoesNotHideTheName() {
        // A prompt that is exactly the word passes the text match unescaped; only the decoded
        // type tells it apart, and it must not stand in for the newest name.
        let tail = lines([
            #"{"type":"custom-title","customTitle":"Релиз 0.3","sessionId":"abc"}"#,
            #"{"type":"ai-title","aiTitle":"Сгенерированный заголовок","sessionId":"abc"}"#,
            #"{"type":"user","message":{"role":"user","content":"custom-title"}}"#,
        ])

        XCTAssertEqual(SessionDescriptionResolver.claudeDescription(inTranscriptTail: tail).title, "Релиз 0.3")
    }

    // MARK: - Everything else a description carries

    func testReadsTheTitleAndBranchFromTheSameTail() throws {
        let tail = lines([
            #"{"type":"user","cwd":"/Users/x/CommonProjects/agent-watch","gitBranch":"main"}"#,
            #"{"type":"ai-title","aiTitle":"Заголовок"}"#,
        ])

        let description = SessionDescriptionResolver.claudeDescription(inTranscriptTail: tail)

        XCTAssertEqual(description.title, "Заголовок")
        XCTAssertEqual(description.gitBranch, "main")
    }

    // MARK: - The real file read

    func testTheLiveReadReturnsOnlyTheTailOfALongFile() throws {
        let url = try makeTemporaryFile(contents: String(repeating: "a", count: 500) + "TAIL")

        let data = TitleFileSystem.live.readTail(url.path, 16)

        XCTAssertEqual(data.map { String(decoding: $0, as: UTF8.self) }, "aaaaaaaaaaaaTAIL")
    }

    func testTheLiveReadReturnsAShortFileWhole() throws {
        let url = try makeTemporaryFile(contents: "короткий")

        let data = TitleFileSystem.live.readTail(url.path, 64 * 1024)

        XCTAssertEqual(data.map { String(decoding: $0, as: UTF8.self) }, "короткий")
    }

    func testTheLiveReadHandlesAnEmptyFileAndAMissingOne() throws {
        let url = try makeTemporaryFile(contents: "")

        // `readToEnd` reports nothing rather than empty data at EOF; either way there is
        // no title to find, which is all the caller needs.
        XCTAssertTrue(TitleFileSystem.live.readTail(url.path, 1_024)?.isEmpty ?? true)
        XCTAssertNil(TitleFileSystem.live.readTail("/nonexistent/session_index.jsonl", 1_024))
        XCTAssertNil(TitleFileSystem.live.readTail(url.path, 0))
    }

    private func makeTemporaryFile(contents: String) throws -> URL {
        let url = FileManager.default.temporaryDirectory
            .appendingPathComponent("agent-watch-title-\(UUID().uuidString).jsonl")
        try Data(contents.utf8).write(to: url)
        addTeardownBlock { try? FileManager.default.removeItem(at: url) }
        return url
    }

    private func lines(_ values: [String]) -> Data {
        Data((values.joined(separator: "\n") + "\n").utf8)
    }
}
