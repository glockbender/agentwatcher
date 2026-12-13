import Foundation

/// When a session's quiet is worth reading its transcript for.
///
/// Whether that quiet is a fault — the work ended, or the monitor has lost track — is a
/// different question, and the core answers it (`silence::fault` in `native/core`) after every
/// read. The two are not the same question, which took a stuck row to learn.
public enum SessionSilence {
    /// True when the quiet might end with no hook announcing it — the reason a transcript is
    /// read at all.
    ///
    /// A session claiming work can be interrupted, and a call of its can succeed, with no
    /// registered hook saying so. A session waiting for a person can lose its dialog the same
    /// way: measured, Esc on a permission prompt writes `[Request interrupted by user for tool
    /// use]` into the transcript and fires nothing — not `Stop`, not `PermissionDenied`. The
    /// row read nothing while it waited, so it kept asking for an approval that had long been
    /// withdrawn. Its quiet is still no fault, and still worth a look.
    ///
    /// Everything else — at rest, completed, failed, lost, closed — changes only by a hook, and
    /// reading its file would be polling in the resting state.
    public static func mayEndWithoutAHook(_ snapshot: SessionSnapshot) -> Bool {
        snapshot.phase.claimsWork || snapshot.phase == .waitingForUser
    }
}
