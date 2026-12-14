import AgentWatchCore
import AgentWatchCoreBridge
import Foundation

/// What has to happen to the list of rows so that it shows a new set of models.
///
/// Stated over the models and applied afterwards, so the decision can be read and tested
/// without a window. For an ordinary event — one session said something — the answer is one
/// name in `rebuilt` and nothing else, which is the whole point: every other row, including
/// the one the pointer is resting on, is left exactly as it is.
struct RowListUpdate: Equatable {
    /// Sessions that left the list. Their rows go.
    var removed: [String] = []
    /// Sessions still here whose row now draws something different.
    var rebuilt: [String] = []
    /// Sessions that were not here before.
    var inserted: [String] = []
    /// Every session, in the order the rows must end up in.
    var order: [String] = []
    /// Whether the list on screen is already right. The commonest answer by far — a sweep
    /// that found nothing publishes the whole set again — and the one that keeps the row
    /// under the pointer alive.
    var changesNothing = true
}

/// Compares two sets of row models by session, as the Rust core does (`row_list_update`, asked
/// through `RowCore.listUpdate`): a row is rebuilt when its fingerprint changed.
///
/// By session and not by position: a closed session sinks below the live ones
/// (`orderedForDisplay`), and a comparison by position would call that a change to every row
/// it moved past.
///
/// Fails open. A row the core gave no fingerprint — its `rows` answer failed as a whole — is
/// named by what Swift drew it from instead, so that it is rebuilt when that changes and not at
/// every render, where it would lose the pointer and its `×` once a second. When the comparison
/// itself fails, every row is rebuilt: the list draws what it was given.
func rowListUpdate(from old: [HUDRowModel], to new: [HUDRowModel]) -> RowListUpdate {
    let listed = { (models: [HUDRowModel]) in
        models.map { (id: $0.id, fingerprint: $0.texts.fingerprint ?? unansweredFingerprint(of: $0)) }
    }
    guard let update = RowCore.listUpdate(from: listed(old), to: listed(new)) else {
        return RowListUpdate(
            removed: old.map(\.id), rebuilt: [], inserted: new.map(\.id), order: new.map(\.id), changesNothing: false)
    }
    return RowListUpdate(
        removed: update.removed, rebuilt: update.rebuilt, inserted: update.inserted, order: update.order,
        changesNothing: update.changesNothing)
}

/// A name for a row the core did not answer for: the session and the template as Swift holds
/// them, never equal to a core fingerprint. `nil`, and the row rebuilt, if even that cannot be
/// written.
private func unansweredFingerprint(of model: HUDRowModel) -> String? {
    struct Drawn: Encodable {
        let snapshot: SessionSnapshot
        let template: RowTemplateCore.Spelling
    }
    let encoder = JSONEncoder()
    encoder.outputFormatting = .sortedKeys
    return (try? encoder.encode(Drawn(snapshot: model.snapshot, template: model.layout.spelling)))
        .map { "unanswered:" + String(decoding: $0, as: UTF8.self) }
}
