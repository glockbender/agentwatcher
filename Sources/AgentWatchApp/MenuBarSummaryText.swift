import AgentWatchCore
import AgentWatchCoreBridge

/// The same state the icon shows, in words.
///
/// The icon is four numbers beside four marks, which is fast to read and impossible to read
/// aloud. This line is what the menu puts at the top, what the item's tooltip says, and what
/// a screen reader is given — one sentence, so the three cannot drift apart.
enum MenuBarSummaryText {
    /// Cells holding nothing are left out, unlike in the icon.
    ///
    /// A zero earns its place in the drawing: the four cells keep fixed positions only if
    /// none of them disappears, and a reader who has learnt where "working" sits should not
    /// have to find it again. In a sentence it earns nothing — "0 done" is a word about
    /// something that did not happen.
    static func line(for counts: SessionAttentionCounts) -> String {
        // The core writes it (`summary_line`). Without its answer the counts still read, in the
        // icon's own order.
        MenuCore.summary(counts)
            ?? [counts.needsPerson, counts.working, counts.done, counts.quiet].map(String.init).joined(separator: " · ")
    }
}
