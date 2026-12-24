import Foundation

/// What a session brings back from a previous launch of the app.
///
/// The app learns of a session only from a hook, so after a restart the widget is empty
/// until every session happens to do something. Remembering the sessions closes that gap —
/// but only for the half of a session that is still true when nobody was watching. Which half
/// that is, and whether a remembered wait still holds, are the core's rules (`history`); these
/// are the forms a wait crosses the bridge in.
public enum SessionHistory {
    /// A wait a session was remembered in, held back until the session's own file can say
    /// whether it still holds.
    public struct RememberedWait: Codable, Equatable, Sendable {
        /// Every dialog the session was waiting on, oldest first — who was asked, about
        /// which call, and what was being asked. All of them rather than one, because the
        /// wait is over only when the last of them is answered.
        public let dialogs: [AwaitedDialog]
        /// When the session was last heard from, used to reject older interruptions.
        public let observedAt: Date

        public let codexQuestions: [String: Date]

        public init(dialogs: [AwaitedDialog], observedAt: Date, codexQuestions: [String: Date] = [:]) {
            self.codexQuestions = codexQuestions
            self.dialogs = dialogs
            self.observedAt = observedAt
        }
    }

    /// What a session's own transcript says about the wait it was remembered in.
    ///
    /// The awaited call ending or a current interruption retracts the wait. Unrelated calls
    /// can finish while a permission dialog stays open, so their dates prove nothing about it.
    public struct RememberedWaitEvidence: Codable, Equatable, Sendable {
        /// One remembered dialog and what the tail says about it.
        public struct DialogEvidence: Codable, Equatable, Sendable {
            public let dialog: AwaitedDialog
            /// The newest ending of the call this dialog is about, `nil` when the tail has
            /// none. Per dialog and not per wait: one subagent's call reporting back says
            /// nothing about the question another subagent is still holding.
            public let callEndedAt: Date?

            public init(dialog: AwaitedDialog, callEndedAt: Date?) {
                self.dialog = dialog
                self.callEndedAt = callEndedAt
            }
        }

        /// The remembered dialogs, each with its own ending.
        public let dialogs: [DialogEvidence]
        /// A stop of the whole turn, by the person or by an error, judged against the age of the
        /// remembered wait.
        /// Late observations of calls starting preserve a wait, just as they do live.
        public let newestInterruptionAt: Date?
        public private(set) var openCodexQuestions: Set<String> = []

        public init(dialogs: [DialogEvidence], newestInterruptionAt: Date?, openCodexQuestions: Set<String> = []) {
            self.openCodexQuestions = openCodexQuestions
            self.dialogs = dialogs
            self.newestInterruptionAt = newestInterruptionAt
        }
    }
}
