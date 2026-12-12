import AgentWatchCore
import Foundation

/// What the event log says about sessions, asked of the core (`supervisor_log`). Each answer is
/// `nil` when the core refused, and the caller then keeps its own words.
public enum SupervisorLogCore {
    /// One line about a session. A session goes over as its identifier: every line names it by
    /// its label alone.
    public enum Note: Encodable {
        case withheld(source: AgentSource, sessionLabel: String, withheld: RowChange.Withholding?)
        case continued(id: String, inBackground: Bool, foldedOwnRow: Bool)
        case released(id: String, copyCount: Int, rowWasClosed: Bool)
        case unnamedCopy(id: String)
        case terminalClosed(id: String)
        case viewerGone(id: String)
        case viewerFound(id: String)
        case refused(source: AgentSource, error: any Error)
        case transcriptFact(id: String, fact: TranscriptFact)
        case refusedFact(sessionID: String, fact: TranscriptFact)
        case fault(id: String, fault: MonitoringFault?, detail: String?)

        private enum Keys: String, CodingKey {
            case kind, source, sessionLabel, withheld, id, inBackground, foldedOwnRow, copyCount, rowWasClosed
            case refusal, fact, sessionID, fault, detail
        }

        public func encode(to encoder: any Encoder) throws {
            var container = encoder.container(keyedBy: Keys.self)
            switch self {
            case let .withheld(source, sessionLabel, withheld):
                try container.encode("withheld", forKey: .kind)
                try container.encode(source, forKey: .source)
                try container.encode(sessionLabel, forKey: .sessionLabel)
                try container.encodeIfPresent(withheld.map(Self.name), forKey: .withheld)
            case let .continued(id, inBackground, foldedOwnRow):
                try container.encode("continued", forKey: .kind)
                try container.encode(id, forKey: .id)
                try container.encode(inBackground, forKey: .inBackground)
                try container.encode(foldedOwnRow, forKey: .foldedOwnRow)
            case let .released(id, copyCount, rowWasClosed):
                try container.encode("released", forKey: .kind)
                try container.encode(id, forKey: .id)
                try container.encode(copyCount, forKey: .copyCount)
                try container.encode(rowWasClosed, forKey: .rowWasClosed)
            case let .unnamedCopy(id):
                try container.encode("unnamedCopy", forKey: .kind)
                try container.encode(id, forKey: .id)
            case let .terminalClosed(id):
                try container.encode("terminalClosed", forKey: .kind)
                try container.encode(id, forKey: .id)
            case let .viewerGone(id):
                try container.encode("viewerGone", forKey: .kind)
                try container.encode(id, forKey: .id)
            case let .viewerFound(id):
                try container.encode("viewerFound", forKey: .kind)
                try container.encode(id, forKey: .id)
            case let .refused(source, error):
                try container.encode("refused", forKey: .kind)
                try container.encode(source, forKey: .source)
                try container.encode(Refusal(error), forKey: .refusal)
            case let .transcriptFact(id, fact):
                try container.encode("transcriptFact", forKey: .kind)
                try container.encode(id, forKey: .id)
                try container.encode(fact, forKey: .fact)
            case let .refusedFact(sessionID, fact):
                try container.encode("refusedFact", forKey: .kind)
                try container.encode(sessionID, forKey: .sessionID)
                try container.encode(fact, forKey: .fact)
            case let .fault(id, fault, detail):
                try container.encode("fault", forKey: .kind)
                try container.encode(id, forKey: .id)
                try container.encodeIfPresent(fault, forKey: .fault)
                try container.encodeIfPresent(detail, forKey: .detail)
            }
        }

        private static func name(_ withholding: RowChange.Withholding) -> String {
            switch withholding {
            case .announcedItself: "announcedItself"
            case .endedWithoutWorking: "endedWithoutWorking"
            case .endedAfterItsRowWasDismissed: "endedAfterItsRowWasDismissed"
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
