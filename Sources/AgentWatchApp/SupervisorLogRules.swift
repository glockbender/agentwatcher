import AgentWatchCore
import AgentWatchCoreBridge
import Foundation

/// What the event log says about sessions: the name every line about a session starts with, and
/// the lines the engine's decisions are told in — a row withheld, a copy let go, an event
/// refused, a fact read from a transcript, a reading fault, a terminal gone.
///
/// The lines that tell what the app did to a process or a window — a signal sent, a tab asked
/// for, a row removed — stay at the place that did it, in `SessionSupervisor`.
enum SupervisorLogRules {
    /// Set while the app's own rules are to answer instead of the core: what the fixture records
    /// and what the core is compared with.
    @TaskLocal static var usesSwiftRules = false

    static func label(_ snapshot: SessionSnapshot) -> String {
        label(sessionID: snapshot.id)
    }

    static func label(sessionID id: String) -> String {
        usesSwiftRules
            ? Swift.label(sessionID: id) : SupervisorLogCore.label(sessionID: id) ?? Swift.label(sessionID: id)
    }

    static func withheldNote(for event: EventEnvelope, withheld: RowChange.Withholding?) -> String {
        line(.withheld(source: event.source, sessionLabel: event.sessionID, withheld: withheld)) {
            Swift.withheldNote(for: event, withheld: withheld)
        }
    }

    static func continuedNote(for snapshot: SessionSnapshot, inBackground: Bool, foldedOwnRow: Bool) -> String {
        line(.continued(id: snapshot.id, inBackground: inBackground, foldedOwnRow: foldedOwnRow)) {
            Swift.continuedNote(for: snapshot, inBackground: inBackground, foldedOwnRow: foldedOwnRow)
        }
    }

    static func releaseNote(for snapshot: SessionSnapshot, copyCount: Int, rowWasClosed: Bool) -> String {
        line(.released(id: snapshot.id, copyCount: copyCount, rowWasClosed: rowWasClosed)) {
            Swift.releaseNote(for: snapshot, copyCount: copyCount, rowWasClosed: rowWasClosed)
        }
    }

    static func unnamedCopyNote(for snapshot: SessionSnapshot) -> String {
        line(.unnamedCopy(id: snapshot.id)) { Swift.unnamedCopyNote(for: snapshot) }
    }

    static func refusedNote(source: AgentSource, error: Error) -> String {
        line(.refused(source: source, error: error)) { Swift.refusedNote(source: source, error: error) }
    }

    static func transcriptFactNote(for snapshot: SessionSnapshot, fact: TranscriptFact) -> String {
        line(.transcriptFact(id: snapshot.id, fact: fact)) { Swift.transcriptFactNote(for: snapshot, fact: fact) }
    }

    static func refusedFactNote(sessionID: String, fact: TranscriptFact) -> String {
        line(.refusedFact(sessionID: sessionID, fact: fact)) { Swift.refusedFactNote(sessionID: sessionID, fact: fact) }
    }

    static func faultNote(for snapshot: SessionSnapshot, fault: MonitoringFault?, detail: String?) -> String {
        line(.fault(id: snapshot.id, fault: fault, detail: detail)) {
            Swift.faultNote(for: snapshot, fault: fault, detail: detail)
        }
    }

    static func terminalClosedNote(for snapshot: SessionSnapshot) -> String {
        line(.terminalClosed(id: snapshot.id)) { Swift.terminalClosedNote(for: snapshot) }
    }

    static func viewerGoneNote(for snapshot: SessionSnapshot) -> String {
        line(.viewerGone(id: snapshot.id)) { Swift.viewerGoneNote(for: snapshot) }
    }

    static func viewerFoundNote(for snapshot: SessionSnapshot) -> String {
        line(.viewerFound(id: snapshot.id)) { Swift.viewerFoundNote(for: snapshot) }
    }

    /// The core's line, or the app's own when the core refused or is not to be asked: a log line
    /// is never worth losing what it tells.
    private static func line(_ note: SupervisorLogCore.Note, else swift: () -> String) -> String {
        usesSwiftRules ? swift() : SupervisorLogCore.line(note) ?? swift()
    }

    /// The core's answers alone, `nil` where it refused: for a test that proves the core answered
    /// rather than the app's rules standing in for it.
    enum Core {
        static func label(sessionID id: String) -> String? { SupervisorLogCore.label(sessionID: id) }
        static func line(_ note: SupervisorLogCore.Note) -> String? { SupervisorLogCore.line(note) }
    }

    /// The rules as the app had them before they moved to the core (`supervisor_log`).
    enum Swift {
        /// The prefix every line about one session carries: the agent, then the session.
        ///
        /// One place rather than a copy per call site. A log where some lines name the session
        /// and some do not is worse than either habit — the unnamed ones read as though they
        /// were about no session in particular, and with two sessions running that is the only
        /// question worth asking. The identifier is the hashed label that crossed the wire.
        static func label(_ snapshot: SessionSnapshot) -> String {
            label(sessionID: snapshot.id)
        }

        /// The same prefix from the identifier alone, for a row that is already gone. The
        /// identifier carries its source in front of the colon — `SessionSnapshot.id(source:sessionLabel:)`.
        static func label(sessionID id: String) -> String {
            let source = id.prefix { $0 != ":" }
            return "\(source.capitalized) · \(id)"
        }

        /// Why an event got no row (ADR-0005).
        static func withheldNote(for event: EventEnvelope, withheld: RowChange.Withholding?) -> String {
            let label = label(sessionID: SessionSnapshot.id(source: event.source, sessionLabel: event.sessionID))
            switch withheld {
            case .endedWithoutWorking:
                return "\(label) · background session ended without taking a turn; it never had a row"
            case .endedAfterItsRowWasDismissed:
                return "\(label) · a removed session reported its end; no row for it"
            case .announcedItself, nil:
                return "\(label) · background session started; no row until it takes a turn"
            }
        }

        /// A copy of the session joined its row, with the copy's own row folded in when it had one.
        static func continuedNote(for snapshot: SessionSnapshot, inBackground: Bool, foldedOwnRow: Bool) -> String {
            let place = inBackground ? "in the background" : "in another process"
            let folding = foldedOwnRow ? "; the copy's own row folded in" : ""
            return "\(label(snapshot)) · continued \(place) by a copy of the session\(folding)"
        }

        /// Two different things, and the difference is the whole news. Either the row has split —
        /// the session and its copy both run — or the copy had ended and closed the row, and the
        /// session behind it turns out to be alive.
        static func releaseNote(for snapshot: SessionSnapshot, copyCount: Int, rowWasClosed: Bool) -> String {
            guard !rowWasClosed else {
                return
                    "\(label(snapshot)) · reopened: the copy that closed this row had ended, and the session itself works on"
            }
            return copyCount == 1
                ? "\(label(snapshot)) · works on beside its copy; the copy is a row of its own from here on"
                : "\(label(snapshot)) · works on beside its copies; they are rows of their own from here on"
        }

        /// A session marked as a copy whose original the sender could not name.
        static func unnamedCopyNote(for snapshot: SessionSnapshot) -> String {
            "\(label(snapshot)) · started as a copy of a session this app cannot name; a row of its own"
        }

        /// Why an event was refused, safe to write into a local log.
        ///
        /// Only the normalisation error carries anything that came off the socket, and it
        /// sanitises that itself. The rest are protocol numbers.
        static func refusal(_ error: Error) -> String {
            switch error {
            case let error as HookCaptureError:
                // The first gate, and the one an unregistered hook name meets: the redactor
                // refuses a name that is not on the allowlist before anything is parsed. It
                // carries nothing off the socket, which is why nothing here is sanitised.
                switch error {
                case .unsupportedDeclaredEvent: "a hook name this app does not handle"
                case .expectedJSONObject: "an event whose payload is not an object"
                }
            case let error as EventNormalizationError:
                error.safeDescription
            case let error as HookIngressError:
                if case let .unsupportedSchemaVersion(version) = error {
                    "an event in protocol version \(version), which this app does not speak"
                } else {
                    "an event this app could not read"
                }
            case let error as EventIngestionError:
                if case let .unsupportedSchemaVersion(version) = error {
                    "an event in protocol version \(version), which this app does not speak"
                } else {
                    "an event this app could not read"
                }
            default:
                "an event this app could not read"
            }
        }

        /// The line about a refused event.
        static func refusedNote(source: AgentSource, error: Error) -> String {
            "\(source.rawValue.capitalized) · refused \(refusal(error))"
        }

        static func factName(_ fact: TranscriptFact) -> String {
            switch fact {
            case .codexQuestionAsked: "Codex question opened"
            case .codexQuestionAnswered: "Codex question answered"
            case .codexTextSubmitted: "text submitted in Codex"
            case let .callStarted(_, kind, _): "\(kind.rawValue) call started"
            case .callReturned: "call ended"
            case .callFailed: "call failed"
            case .workEnded: "background work ended"
            case .turnInterrupted: "turn interrupted"
            case .turnRateLimited: "usage limit reached"
            case .turnFailed: "turn failed"
            }
        }

        /// Same shape as a hook line, because the two kinds are read side by side.
        static func transcriptFactNote(for snapshot: SessionSnapshot, fact: TranscriptFact) -> String {
            "\(label(snapshot)) · transcript · \(factName(fact))"
        }

        /// A fact about a session that is gone, thrown away. No session means no agent to name
        /// it by, so the line carries the id the read was scheduled under.
        static func refusedFactNote(sessionID: String, fact: TranscriptFact) -> String {
            "\(sessionID) · transcript · refused \(factName(fact)) — no such session"
        }

        /// A session's reading fault came or went. The detail only ever comes with a fault, and
        /// only from a read that failed at a named step — a silence fault has none, and says all
        /// there is to say without one.
        static func faultNote(for snapshot: SessionSnapshot, fault: MonitoringFault?, detail: String?) -> String {
            let name = label(snapshot)
            return fault.map { fault in
                [name, monitoringFaultSummary(for: fault), detail].compactMap { $0 }.joined(separator: " · ")
            } ?? "\(name) · monitoring recovered"
        }

        static func terminalClosedNote(for snapshot: SessionSnapshot) -> String {
            "\(label(snapshot)) · terminal closed; its agent hangs without it"
        }

        static func viewerGoneNote(for snapshot: SessionSnapshot) -> String {
            "\(label(snapshot)) · its terminal is gone; a click now opens it with `claude attach`"
        }

        static func viewerFoundNote(for snapshot: SessionSnapshot) -> String {
            "\(label(snapshot)) · on screen in the terminal that sent it to the background; a click goes there"
        }
    }
}
