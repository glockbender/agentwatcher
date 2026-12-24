import AgentWatchCore
import AgentWatchCoreBridge
import Foundation

/// The link a click on a row sends to a desktop client, asked of the core
/// (`docs/rust-core-decisions.md`, «Маршрут до вкладки»). `DesktopSessionLink` lives in
/// `AgentWatchCore`; the project window, through `AgentWatchLookup`, still asks it directly rather
/// than the core.
enum DesktopLinkRules {
    /// ChatGPT.app's link to the thread a transcript is named after, when that is the row's own.
    static func codex(transcript: URL, sessionLabel: String) -> URL? {
        let question = DesktopLinkCore.Question.codex(
            transcriptStem: transcript.deletingPathExtension().lastPathComponent, sessionLabel: sessionLabel)
        return DesktopLinkCore.link(question)?.link.flatMap(URL.init(string:))
    }
}
