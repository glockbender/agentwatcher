import AgentWatchCore
import AgentWatchCoreBridge
import Foundation

/// What one row draws, decided before any view exists.
///
/// It is what tells a rebuild from a redraw: two models that compare equal mean the row on
/// screen is already right and must not be touched, so an event about one session leaves
/// every other row — and whatever the pointer was resting on — alone.
///
/// Everything that depends on the clock is reduced here to the thresholds that are actually
/// visible. A row does not change because a second passed; it changes when the session
/// crosses into being dismissible. The elapsed time itself is deliberately absent: the row
/// restates that once a second on its own (`HUDSessionRowView.refreshTimer`), and a model
/// carrying it would compare unequal every tick and rebuild the whole list for a changed
/// digit.
struct HUDRowModel: Equatable {
    let snapshot: SessionSnapshot
    /// The template this row is drawn from.
    ///
    /// Carried on the model rather than read at drawing time so that changing the template
    /// is a change to every row: two templates can produce the same name and the same
    /// dismissal — one with the branch and one without — and a model holding only those
    /// would compare equal, leaving the list with the rows it already had.
    let layout: RowLayout
    /// What the part that gives way says, measured and inserted after the rest of the row.
    ///
    /// The name while the name is that part, which is every row until somebody changes it —
    /// and something else entirely afterwards. Kept beside `name` rather than instead of it
    /// because both can be in one row: with the branch giving way, the name is still drawn,
    /// at its own full width.
    let flexibleText: String?
    /// Whether the row offers a `×`, and if it does but cannot work yet, from when it will.
    /// From the clock, by a threshold: a session left silent long enough gains a working
    /// button without an event of its own, which is why `now` is an input. The date inside
    /// `notYet` does not move between ticks, so a row does not rebuild for holding one.
    let dismissal: RowDismissal
    /// Whether the row draws its memory and CPU part. Only whether, never the figures: those
    /// change every five seconds and are restated in place, while this changes when watching is
    /// switched, and then the row is rebuilt once.
    let showsResources: Bool
    /// What the row says in words: each part's text, the counters and the context. Asked of the
    /// core for every row of a render at once (`models(of:)`), and a function of the snapshot and
    /// the template alone, so it adds nothing to the equality those two do not already decide.
    let texts: RowTextCore.Row

    var id: String {
        snapshot.id
    }

    init(snapshot: SessionSnapshot, now: Date, layout: RowLayout, watchesResources: Bool = false) {
        self.init(
            snapshot: snapshot, now: now, layout: layout, watchesResources: watchesResources,
            texts: layout.texts(of: [snapshot])[0])
    }

    private init(
        snapshot: SessionSnapshot, now: Date, layout: RowLayout, watchesResources: Bool, texts: RowTextCore.Row
    ) {
        self.snapshot = snapshot
        self.layout = layout
        self.texts = texts
        flexibleText = layout.flexible.flatMap { texts.parts[$0.rawValue] }
        dismissal = SessionPresence.dismissal(of: snapshot, now: now)
        showsResources = watchesResources && layout.shows(.resources) && WidgetResources.canMeasure(snapshot)
    }

    /// The models of a whole list, with one question to the core for all their words — or none,
    /// when `words` already holds the answer for these sessions and this template.
    static func models(
        of snapshots: [SessionSnapshot], now: Date, layout: RowLayout, watchesResources: Bool,
        words: inout RowWordsCache
    ) -> [HUDRowModel] {
        zip(snapshots, words.texts(of: snapshots, layout: layout)).map { snapshot, texts in
            HUDRowModel(
                snapshot: snapshot, now: now, layout: layout, watchesResources: watchesResources, texts: texts)
        }
    }
}
