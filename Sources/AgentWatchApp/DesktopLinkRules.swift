import AgentWatchCore
import AgentWatchCoreBridge
import Foundation

/// The link a click on a row sends to a desktop client, asked of the core first
/// (`docs/rust-core-decisions.md`, «Маршрут до вкладки»). If the core refuses, a release build
/// falls back on `DesktopSessionLink`, and a debug build stops, as on any refusal of the bridge.
/// An answer with no link is final. `DesktopSessionLink` lives in `AgentWatchCore`; the project
/// window, through `AgentWatchLookup`, still asks it directly rather than the core.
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
