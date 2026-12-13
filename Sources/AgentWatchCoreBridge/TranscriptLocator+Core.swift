import AgentWatchCore
import Foundation

/// Which file is a session's transcript, asked of the core (`transcript_locator`). The caller
/// walks the folders and resolves links; the core says which names are transcripts and of
/// which session, and which root a resolved file belongs to.
public enum TranscriptLocatorCore {
    /// Which of `names`, by their place in the list, are the transcript of the session with this
    /// label; `nil` is no answer.
    public static func matching(_ label: String, among names: [String], source: AgentSource) -> [Int]? {
        RustCore.ask(
            Envelope(rule: Rule(rule: "matching", source: source.rawValue, label: label, names: names)),
            answering: [Int].self)
    }

    /// Which of `roots` holds `file`, each given as the components of its canonical path, the
    /// system's root first. The outer `nil` is no answer.
    public static func root(containing file: [String], source: AgentSource, among roots: [[String]]) -> Int?? {
        RustCore.ask(
            Envelope(rule: Rule(rule: "rootContaining", source: source.rawValue, file: file, roots: roots)),
            answering: Int?.self)
    }

    private struct Envelope: Encodable {
        let op = "transcriptLocatorRule"
        let rule: Rule
    }

    private struct Rule: Encodable {
        let rule: String
        let source: String
        var label: String?
        var names: [String]?
        var file: [String]?
        var roots: [[String]]?
    }
}
