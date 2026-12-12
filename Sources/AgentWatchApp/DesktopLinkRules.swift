import AgentWatchCore
import AgentWatchCoreBridge
import Foundation

/// The links the app's own routes send a click to, asked of the core first
/// (`docs/rust-core-decisions.md`, «Что даёт щелчок по строке»). If the core refuses, a release
/// build falls back on `DesktopSessionLink`, and a debug build stops, as on any refusal of the
/// bridge. `AgentWatchLookup` keeps `DesktopSessionLink`: it goes into the hook's own binary,
/// which does not link the core.
enum DesktopLinkRules {
    /// ChatGPT.app's link to the thread a transcript is named after, when that is the row's own.
    static func codex(transcript: URL, sessionLabel: String) -> URL? {
        let question = DesktopLinkCore.Question.codex(
            transcriptStem: transcript.deletingPathExtension().lastPathComponent, sessionLabel: sessionLabel)
        guard let answer = DesktopLinkCore.link(question) else {
            return DesktopSessionLink.codex(transcript: transcript, sessionLabel: sessionLabel)
        }
        return answer.link.flatMap(URL.init(string:))
    }
}
