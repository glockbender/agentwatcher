//! The order a list of sessions is shown in, and the blocks it can be cut into.

use std::collections::{BTreeMap, BTreeSet};

use crate::presence;
use crate::session::{SessionAttention, SessionPhase, SessionSnapshot};
use crate::time::Moment;

/// The four blocks a list of sessions can be cut into, top to bottom as a person arranges
/// them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SessionBlock {
    /// Alive, in any phase, and either at work at some point or new enough to still be.
    Active,
    /// Nothing is happening and nothing is expected: the app has no signal from it, or it
    /// never had a turn and has been silent long enough to say nobody is coming to give it
    /// one.
    Inactive,
    /// Stopped by something going wrong: a failed turn, or a terminal closed under a running
    /// agent.
    Broken,
    /// Over.
    Closed,
}

impl SessionBlock {
    /// The order a fresh install shows them in: what a person is working with, then what is
    /// just sitting there, then what went wrong, then what is finished.
    pub const DEFAULT_ORDER: [Self; 4] = [Self::Active, Self::Inactive, Self::Broken, Self::Closed];

    /// The word a stored order names this block by.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Inactive => "inactive",
            Self::Broken => "broken",
            Self::Closed => "closed",
        }
    }

    /// The block a stored word names, when this version knows the word.
    pub fn named(name: &str) -> Option<Self> {
        Self::DEFAULT_ORDER
            .into_iter()
            .find(|block| block.name() == name)
    }

    /// The block a session is in at this moment.
    ///
    /// The silence that drops a session that never worked out of the active ones is the one
    /// its `×` waits for, from the same function: one rule, and one moment keeps whoever
    /// shows the list to one timer.
    pub fn of(snapshot: &SessionSnapshot, now: Moment) -> Self {
        match snapshot.phase {
            SessionPhase::SessionClosed => return Self::Closed,
            // A failed turn is also what the icon counts as needing a person. In blocks it
            // goes with the other thing that went wrong.
            SessionPhase::Failed | SessionPhase::TerminalClosed => return Self::Broken,
            // The app not hearing, not the session going wrong: after a restart every
            // remembered session is here until it speaks.
            SessionPhase::Disconnected | SessionPhase::RateLimited => return Self::Inactive,
            SessionPhase::Idle
            | SessionPhase::Planning
            | SessionPhase::Executing
            | SessionPhase::WaitingForUser
            | SessionPhase::WaitingForChildren
            | SessionPhase::Completed => {}
        }
        if !snapshot.has_worked() && now >= presence::silence_ends(snapshot) {
            Self::Inactive
        } else {
            Self::Active
        }
    }

    /// Every block exactly once, in the stored order where the stored words give one.
    ///
    /// A name this version does not know, or one given twice, is skipped; a block the stored
    /// order leaves out goes back in at its place in the default order. Leaving it out would
    /// take its sessions out of the list, and a sort must never do that.
    pub fn normalized<S: AsRef<str>>(stored: &[S]) -> Vec<Self> {
        let mut blocks: Vec<Self> = Vec::new();
        for block in stored.iter().filter_map(|name| Self::named(name.as_ref())) {
            if !blocks.contains(&block) {
                blocks.push(block);
            }
        }
        for block in Self::DEFAULT_ORDER {
            if !blocks.contains(&block) {
                blocks.push(block);
            }
        }
        blocks
    }
}

/// How a list of sessions is ordered.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SessionOrder {
    /// In the order the app first saw them, closed ones last. Rows never move by themselves.
    Arrival,
    /// By the icon's groups — needs you, working, done, idle, closed — and within a group the
    /// session that joined it last first.
    Attention,
    /// Whatever was heard from last first, closed ones last. The busiest list of the four.
    RecentActivity,
    /// By `SessionBlock`, in the order a person arranged the blocks, and within a block the
    /// session that joined it last first.
    Blocks,
}

impl SessionOrder {
    pub const ALL: [Self; 4] = [
        Self::Arrival,
        Self::Attention,
        Self::RecentActivity,
        Self::Blocks,
    ];

    /// The word a stored setting names this order by.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Arrival => "arrival",
            Self::Attention => "attention",
            Self::RecentActivity => "recentActivity",
            Self::Blocks => "blocks",
        }
    }

    /// The order a stored word names, when this version knows the word.
    pub fn named(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|order| order.name() == name)
    }
}

/// Which group a session was last seen in, and when it was seen joining it.
#[derive(Debug, Clone, Copy)]
struct Membership {
    group: &'static str,
    sequence: u64,
}

/// Orders sessions, and remembers what the order needs to: when each joined its group.
///
/// "The latest to join a group comes first" needs a memory, because a snapshot does not say
/// when its phase changed — only when it was last heard from. So each session's group is kept
/// together with a number that grows with every change seen, and a list is ordered by those.
/// Numbers rather than times: two sessions can never tie, and a change is placed by when this
/// saw it, which is what the list on screen did.
///
/// One value, ordered from wherever the list is shown, keeps every place that shows it in one
/// order. Asking again with the same sessions changes nothing.
///
/// A group is remembered by its name, and the two grouped orders share the memory: `closed`
/// is the same word in both, so a closed session keeps its place when the order is switched.
#[derive(Debug, Clone, Default)]
pub struct SessionOrdering {
    memberships: BTreeMap<String, Membership>,
    next_sequence: u64,
}

impl SessionOrdering {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn order<'a>(
        &mut self,
        sessions: impl IntoIterator<Item = &'a SessionSnapshot>,
        mode: SessionOrder,
        blocks: &[SessionBlock],
        now: Moment,
    ) -> Vec<&'a SessionSnapshot> {
        let mut sessions: Vec<&SessionSnapshot> = sessions.into_iter().collect();
        match mode {
            SessionOrder::Arrival => {
                sessions.sort_by_key(|snapshot| snapshot.arrival_index);
                closed_last(sessions)
            }
            SessionOrder::RecentActivity => {
                sessions.sort_by(|left, right| {
                    right
                        .last_observed_at
                        .cmp(&left.last_observed_at)
                        .then(left.arrival_index.cmp(&right.arrival_index))
                });
                closed_last(sessions)
            }
            SessionOrder::Attention => {
                let groups: Vec<&'static str> = SessionAttention::ALL
                    .into_iter()
                    .map(attention_name)
                    .collect();
                self.grouped(
                    sessions,
                    &groups,
                    now,
                    |snapshot, _| attention_name(snapshot.attention()),
                    likely_joined_attention,
                )
            }
            SessionOrder::Blocks => {
                let groups: Vec<&'static str> = blocks.iter().map(|block| block.name()).collect();
                self.grouped(
                    sessions,
                    &groups,
                    now,
                    |snapshot, now| SessionBlock::of(snapshot, now).name(),
                    likely_joined_block,
                )
            }
        }
    }

    /// The order a list already on screen keeps while a person is pointing at it.
    ///
    /// Rows shown before keep their places relative to each other; a session that has arrived
    /// since goes to the end, where it moves nothing; one that is gone simply leaves. Whoever
    /// shows the list asks for this while the pointer is over it, and the real order once it
    /// leaves.
    pub fn holding_places<'a, S: AsRef<str>>(
        shown_ids: &[S],
        ordered: &[&'a SessionSnapshot],
    ) -> Vec<&'a SessionSnapshot> {
        let mut place: BTreeMap<&str, usize> = BTreeMap::new();
        for (index, id) in shown_ids.iter().enumerate() {
            place.entry(id.as_ref()).or_insert(index);
        }
        let mut kept: Vec<(usize, &SessionSnapshot)> = ordered
            .iter()
            .filter_map(|snapshot| place.get(snapshot.id()).map(|index| (*index, *snapshot)))
            .collect();
        kept.sort_by_key(|(index, _)| *index);
        kept.into_iter()
            .map(|(_, snapshot)| snapshot)
            .chain(
                ordered
                    .iter()
                    .filter(|snapshot| !place.contains_key(snapshot.id()))
                    .copied(),
            )
            .collect()
    }

    /// Groups in the order given, and within a group by when each session joined it, latest
    /// first.
    ///
    /// A group is remembered by its name, not by where it stands: moving a block in the list
    /// changes where its sessions are shown, not when each of them joined it.
    fn grouped<'a>(
        &mut self,
        sessions: Vec<&'a SessionSnapshot>,
        groups: &[&'static str],
        now: Moment,
        group: impl Fn(&SessionSnapshot, Moment) -> &'static str,
        joined: impl Fn(&SessionSnapshot, Moment) -> Moment,
    ) -> Vec<&'a SessionSnapshot> {
        let members: Vec<(&SessionSnapshot, &'static str)> = sessions
            .into_iter()
            .map(|snapshot| (snapshot, group(snapshot, now)))
            .collect();
        self.record(&members, now, joined);
        let mut placed: Vec<(usize, u64, &SessionSnapshot)> = members
            .into_iter()
            .map(|(snapshot, name)| {
                let rank = groups
                    .iter()
                    .position(|known| *known == name)
                    .unwrap_or(groups.len());
                let sequence = self
                    .memberships
                    .get(snapshot.id())
                    .map_or(0, |membership| membership.sequence);
                (rank, sequence, snapshot)
            })
            .collect();
        placed.sort_by(|left, right| left.0.cmp(&right.0).then(right.1.cmp(&left.1)));
        placed
            .into_iter()
            .map(|(_, _, snapshot)| snapshot)
            .collect()
    }

    /// Notes every session whose group is not the one it was last seen in, and forgets the
    /// sessions that are gone.
    ///
    /// Several found in a new group at once are numbered by when each most likely got there,
    /// which the order's own rule answers — so sessions that changed while nobody was looking
    /// still come out in the order they changed.
    fn record(
        &mut self,
        members: &[(&SessionSnapshot, &'static str)],
        now: Moment,
        likely_joined: impl Fn(&SessionSnapshot, Moment) -> Moment,
    ) {
        let present: BTreeSet<&str> = members.iter().map(|(snapshot, _)| snapshot.id()).collect();
        self.memberships
            .retain(|id, _| present.contains(id.as_str()));
        let mut joined: Vec<(Moment, &SessionSnapshot, &'static str)> = members
            .iter()
            .filter(|(snapshot, group)| {
                self.memberships
                    .get(snapshot.id())
                    .is_none_or(|membership| membership.group != *group)
            })
            .map(|(snapshot, group)| (likely_joined(snapshot, now), *snapshot, *group))
            .collect();
        joined.sort_by(|left, right| {
            left.0
                .cmp(&right.0)
                .then(left.1.arrival_index.cmp(&right.1.arrival_index))
        });
        for (_, snapshot, group) in joined {
            self.memberships.insert(
                snapshot.id().to_owned(),
                Membership {
                    group,
                    sequence: self.next_sequence,
                },
            );
            self.next_sequence += 1;
        }
    }
}

/// The word an attention group is remembered by. `closed` is deliberately the word
/// `SessionBlock::Closed` uses.
const fn attention_name(attention: SessionAttention) -> &'static str {
    match attention {
        SessionAttention::NeedsPerson => "needsPerson",
        SessionAttention::Working => "working",
        SessionAttention::Done => "done",
        SessionAttention::Quiet => "quiet",
        SessionAttention::Closed => "closed",
    }
}

/// When a session most likely got into the block it is in now.
///
/// Three answers, because a snapshot's date means the moment the session spoke, and two kinds
/// of change are not the session speaking. A drop by silence happened when the silence ran
/// out. A lost signal and a closed terminal are the app's findings: the reducer dates the
/// first at the last thing heard, and the second keeps its silence, so either date would
/// place a session that has only just been found below one that failed long before. They
/// joined when the list first saw them. Everything else joined at its event.
fn likely_joined_block(snapshot: &SessionSnapshot, now: Moment) -> Moment {
    if let Some(found) = likely_found(snapshot, now) {
        return found;
    }
    // A limit is inactive from its own event; only a session that never worked gets there by
    // silence.
    let dropped_by_silence = snapshot.phase != SessionPhase::RateLimited
        && SessionBlock::of(snapshot, now) == SessionBlock::Inactive;
    if dropped_by_silence {
        presence::silence_ends(snapshot)
    } else {
        snapshot.last_observed_at
    }
}

/// When a session most likely got into the attention group it is in now.
///
/// Two of the block rule's three answers. Silence moves nobody between these groups — a
/// session that never worked is as quiet before its half hour as after it — so a date the
/// silence gives would place it by a change that did not happen here.
fn likely_joined_attention(snapshot: &SessionSnapshot, now: Moment) -> Moment {
    likely_found(snapshot, now).unwrap_or(snapshot.last_observed_at)
}

/// The list's own moment for the phases the app finds rather than the session reports.
fn likely_found(snapshot: &SessionSnapshot, now: Moment) -> Option<Moment> {
    match snapshot.phase {
        SessionPhase::Disconnected | SessionPhase::TerminalClosed => Some(now),
        SessionPhase::Idle
        | SessionPhase::Planning
        | SessionPhase::Executing
        | SessionPhase::WaitingForUser
        | SessionPhase::WaitingForChildren
        | SessionPhase::Completed
        | SessionPhase::Failed
        | SessionPhase::RateLimited
        | SessionPhase::SessionClosed => None,
    }
}

/// A closed session is finished, and retention is about to remove it anyway.
fn closed_last(sessions: Vec<&SessionSnapshot>) -> Vec<&SessionSnapshot> {
    let (closed, open): (Vec<_>, Vec<_>) = sessions
        .into_iter()
        .partition(|snapshot| snapshot.phase == SessionPhase::SessionClosed);
    open.into_iter().chain(closed).collect()
}
