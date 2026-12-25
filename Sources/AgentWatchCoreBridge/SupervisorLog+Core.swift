import AgentWatchCore
import Foundation

/// What the event log says about sessions, asked of the core (`supervisor_log`). Each answer is
/// `nil` when the core refused.
public enum SupervisorLogCore {
    /// One line about a session. A session goes over as its identifier: every line names it by
    /// its label alone.
    public enum Note: Encodable {
        case terminalClosed(id: String)
        case viewerGone(id: String)
        case viewerFound(id: String)
        case refused(source: AgentSource, error: any Error)
        /// The person took the row away.
        case removed(id: String)
        case endedAsAsked(id: String)
        case beaconReset(id: String)
        case dialogGone(id: String)
        case noSignal(id: String)
        case desktopAppClosed(source: AgentSource, sessions: Int)
        case restored(restored: Int, remembered: Int)
        /// The name an unreadable settings file was kept under.
        case settingsKept(name: String)

        private enum Keys: String, CodingKey {
            case kind, source, id, refusal, sessions, restored, remembered, name
        }

        public func encode(to encoder: any Encoder) throws {
            var container = encoder.container(keyedBy: Keys.self)
            switch self {
            case .terminalClosed(let id): try name("terminalClosed", id)
            case .viewerGone(let id): try name("viewerGone", id)
            case .viewerFound(let id): try name("viewerFound", id)
            case .removed(let id): try name("removed", id)
            case .endedAsAsked(let id): try name("endedAsAsked", id)
            case .beaconReset(let id): try name("beaconReset", id)
            case .dialogGone(let id): try name("dialogGone", id)
            case .noSignal(let id): try name("noSignal", id)
            case let .refused(source, error):
                try container.encode("refused", forKey: .kind)
                try container.encode(source, forKey: .source)
                try container.encode(Refusal(error), forKey: .refusal)
            case let .desktopAppClosed(source, sessions):
                try container.encode("desktopAppClosed", forKey: .kind)
                try container.encode(source, forKey: .source)
                try container.encode(sessions, forKey: .sessions)
            case let .restored(restored, remembered):
                try container.encode("restored", forKey: .kind)
                try container.encode(restored, forKey: .restored)
                try container.encode(remembered, forKey: .remembered)
            case let .settingsKept(file):
                try container.encode("settingsKept", forKey: .kind)
                try container.encode(file, forKey: .name)
            }
            func name(_ kind: String, _ id: String) throws {
                try container.encode(kind, forKey: .kind)
                try container.encode(id, forKey: .id)
            }
        }
    }

    /// The name every line about the session `id` starts with.
    public static func label(sessionID id: String) -> String? {
        RustCore.ask(Label(id: id), answering: String.self)
    }

    public static func line(_ note: Note) -> String? {
        RustCore.ask(Question(note: note), answering: String.self)
    }

    private struct Label: Encodable {
        let op = "sessionLabel"
        let id: String
    }

    private struct Question: Encodable {
        let op = "sessionNote"
        let note: Note
    }

    /// A refusal in the form the core's refused answer spells it (`RustCore.event(for:observedAt:)`
    /// reads the same form the other way), `ingestion` for the engine's own, `other` for an error
    /// neither side can name.
    private struct Refusal: Encodable {
        var kind = "other"
        var version: Int?
        var source: AgentSource?
        var name: String?

        init(_ error: any Error) {
            switch error {
            case let HookIngressError.unsupportedSchemaVersion(version):
                kind = "unsupportedSchemaVersion"
                self.version = version
            case let EventIngestionError.unsupportedSchemaVersion(version):
                kind = "ingestion"
                self.version = version
            case HookCaptureError.expectedJSONObject: kind = "expectedJSONObject"
            case HookCaptureError.unsupportedDeclaredEvent: kind = "unsupportedDeclaredEvent"
            case let EventNormalizationError.unsupportedEvent(source, name):
                kind = "unsupportedEvent"
                self.source = source
                self.name = name
            case EventNormalizationError.missingSessionID: kind = "missingSessionID"
            case EventNormalizationError.missingActivityID: kind = "missingActivityID"
            default: break
            }
        }
    }
}
