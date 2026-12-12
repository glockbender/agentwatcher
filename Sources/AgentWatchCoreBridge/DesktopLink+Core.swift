import Foundation

/// A desktop client's link to one of its own sessions, asked of the core
/// (`desktop_session_link`). Each answer is `nil` when the core refused; an answer with no link
/// is the core saying the client has none to give.
public enum DesktopLinkCore {
    public enum Question: Encodable {
        /// Claude.app's link, from its own name for the session, `local_…`.
        case claude(desktopSessionID: String)
        /// ChatGPT.app's link, from the name of the transcript found for the row — the file's
        /// name without its extension. The name carries the thread's raw identifier, which never
        /// leaves this process (ADR-0001).
        case codex(transcriptStem: String, sessionLabel: String)

        private enum Keys: String, CodingKey { case client, desktopSessionID, stem, sessionLabel }

        public func encode(to encoder: any Encoder) throws {
            var container = encoder.container(keyedBy: Keys.self)
            switch self {
            case let .claude(desktopSessionID):
                try container.encode("claude", forKey: .client)
                try container.encode(desktopSessionID, forKey: .desktopSessionID)
            case let .codex(transcriptStem, sessionLabel):
                try container.encode("codex", forKey: .client)
                try container.encode(transcriptStem, forKey: .stem)
                try container.encode(sessionLabel, forKey: .sessionLabel)
            }
        }
    }

    public struct Answer: Decodable, Equatable {
        /// The link as text, or `nil` when the client has none for this session.
        public let link: String?
    }

    public static func link(_ question: Question) -> Answer? {
        RustCore.ask(Envelope(link: question), answering: Answer.self)
    }

    private struct Envelope: Encodable {
        let op = "desktopLink"
        let link: Question
    }
}
