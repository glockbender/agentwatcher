import Foundation

/// What a person can still do about a row, and when.
///
/// The rule that gives the answer — which sessions can be cleared at once, and after how long
/// a silence the rest can — is the Rust core's (`native/core/src/presence.rs`), asked through
/// `RowCore` in `AgentWatchCoreBridge`. Its cases are checked there, in `presence.rs`'s tests,
/// and against what the Swift rule answered in `Fixtures/WidgetText/decisions.json`.
///
/// Three answers rather than two, and the third is the one a `Bool` could not give: a row
/// that is over but still held says so, with the moment its `×` starts working. Hiding the
/// button instead answered a question nobody asked — "is there a button?" — in place of the
/// one a person actually asks, which is "why can I not close this?".
public enum RowDismissal: Equatable, Sendable {
    /// By hand, now.
    case now
    /// Offered, and greyed until this moment: the session has stopped, and the row is kept
    /// in case it speaks again.
    case notYet(at: Date)
    /// Not offered at all until this moment. The session is at work or waiting for a person,
    /// and there is nothing here to dismiss — a button for it, greyed or not, would promise
    /// otherwise. Long enough silence still ends it, which is what the date says.
    case notOffered(until: Date)

    /// When this row's `×` starts working, or `nil` because it already does.
    ///
    /// Carried on the answer so that a caller who has to wake up for the moment takes it from
    /// here rather than working it out again. The same arithmetic in two places is how a
    /// threshold changed in one of them leaves a timer firing at the wrong moment, with
    /// nothing to notice.
    public var becomesDismissibleAt: Date? {
        switch self {
        case .now: nil
        case .notYet(let at), .notOffered(let at): at
        }
    }
}
