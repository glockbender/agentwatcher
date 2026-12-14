import AgentWatchCore
import Foundation

/// Orders sessions through the Rust core (`native/core/src/ordering.rs`), which remembers what
/// the order needs to: when each session joined its group.
///
/// One value, ordered from wherever the list is shown, keeps the widget and the menu in one
/// order. Asking again with the same sessions changes nothing.
///
/// A call that fails answers with the sessions as given, so the list still shows every row; the
/// debug build stops on it. Not `Sendable`: a copy of this value orders through the same memory
/// as the original.
public struct SessionOrdering {
    private let engine = Engine()

    public init() {}

    public mutating func order(
        _ sessions: [SessionSnapshot],
        mode: SessionOrder,
        blocks: [SessionBlock],
        now: Date
    ) -> [SessionSnapshot] {
        let command = Order(sessions: sessions, mode: mode.rawValue, blocks: blocks.map(\.rawValue), now: now)
        return Self.arranged(sessions, by: engine.ask(command, answering: [Int].self))
    }

    /// The order a list already on screen keeps while a person is pointing at it.
    ///
    /// Rows shown before keep their places relative to each other; a session that has arrived
    /// since goes to the end, where it moves nothing; one that is gone simply leaves. The
    /// widget asks for this while the pointer is over it, and the real order once it leaves.
    public static func holdingPlaces(of shownIDs: [String], in ordered: [SessionSnapshot]) -> [SessionSnapshot] {
        let question = HoldingPlaces(shownIDs: shownIDs, ordered: ordered)
        return arranged(ordered, by: RustCore.ask(question, answering: [Int].self))
    }

    /// The sessions at the places the core gave, each once, or as given when it gave none.
    private static func arranged(_ sessions: [SessionSnapshot], by places: [Int]?) -> [SessionSnapshot] {
        guard let places else { return sessions }
        guard places.count == sessions.count, Set(places) == Set(sessions.indices) else {
            assertionFailure("The core placed \(sessions.count) sessions at \(places)")
            return sessions
        }
        return places.map { sessions[$0] }
    }
}

extension SessionBlock {
    /// The block a session is in at this moment (`SessionBlock::of` in the core).
    ///
    /// A call that fails answers `active`, where a session stays in sight; the debug build
    /// stops on it.
    public static func of(_ snapshot: SessionSnapshot, now: Date) -> SessionBlock {
        guard let name = RustCore.ask(Block(session: snapshot, now: now), answering: String.self) else {
            return .active
        }
        guard let block = SessionBlock(rawValue: name) else {
            assertionFailure("The core named a block this version does not know: \(name)")
            return .active
        }
        return block
    }
}

// MARK: - Commands, under the labels the core reads

private struct Order: Encodable {
    let op = "order"
    let sessions: [SessionSnapshot]
    let mode: String
    let blocks: [String]
    let now: Date
}

private struct HoldingPlaces: Encodable {
    let op = "holdingPlaces"
    let shownIDs: [String]
    let ordered: [SessionSnapshot]
}

private struct Block: Encodable {
    let op = "block"
    let session: SessionSnapshot
    let now: Date
}
