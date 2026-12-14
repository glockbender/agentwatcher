//! What the settings window says and decides that is not drawing: the Rows page's list of parts
//! and what is said beside each, and the Order page's names of the orders and blocks and the
//! made-up list it plays.
//!
//! The Swift app's `RowPartList` and `RowPartText`, the template's one write of
//! `RowLayoutStore.setLayout`, the window's texts of the row's parts and of
//! the counted kinds of work, the order texts of `OrderPreviewPlayer`, `SessionOrderDemo`, and
//! the reset of the Order page in `SettingsModel`, and the session the sample rows show
//! (`SampleSession`, `SampleRowsPreview.pair`). The pages themselves, how a sample row is drawn,
//! the timer that plays the list and the rows that slide are the shell's.

use std::collections::BTreeSet;
use std::time::Duration;

use crate::ordering::{SessionBlock, SessionOrder};
use crate::session::{
    ActivityKind, MonitoringFault, SessionActivity, SessionContextTelemetry, SessionPhase,
    SessionSnapshot, SessionThreadKind,
};
use crate::time::Moment;
use crate::widget_row::{
    ContextStyle, ModelStyle, NameStyle, ResourceStyle, RowLayout, RowLayoutChange, RowPart,
    row_layout_key, row_layout_settings,
};
use crate::widget_settings::{SettingWrite, set_session_block_order, set_session_order};
use crate::wire::{AgentSource, SessionClientKind};

// MARK: - The Rows page

/// Every part in the order a person arranged them: the row's own first, then the ones left out.
pub fn listed_parts(layout: &RowLayout) -> Vec<RowPart> {
    let mut listed = layout.parts().to_vec();
    listed.extend(RowPart::ALL.into_iter().filter(|part| !layout.shows(*part)));
    listed
}

/// The row's parts in the list's order: a part switched on takes its place in the list.
pub fn parts_from_listed(listed: &[RowPart], layout: &RowLayout) -> Vec<RowPart> {
    listed
        .iter()
        .copied()
        .filter(|part| layout.shows(*part))
        .collect()
}

/// The row's parts once `part` is switched on or off, in the list's order.
pub fn parts_switching(
    listed: &[RowPart],
    layout: &RowLayout,
    part: RowPart,
    is_on: bool,
) -> Vec<RowPart> {
    listed
        .iter()
        .copied()
        .filter(|listed| {
            if *listed == part {
                is_on
            } else {
                layout.shows(*listed)
            }
        })
        .collect()
}

/// `items` with the one at `from` dragged to `to`: it lands in the place the item at `to` held,
/// the rest shifting to make room, as Swift's `Reorder.moving` puts an item onto another; the
/// end when `to` is past it. None for a `from` outside the list. One rule for the Rows page and
/// the Order page.
pub fn moving<T: Copy>(items: &[T], from: usize, to: usize) -> Option<Vec<T>> {
    let item = *items.get(from)?;
    let mut rest: Vec<T> = items
        .iter()
        .enumerate()
        .filter(|(index, _)| *index != from)
        .map(|(_, item)| *item)
        .collect();
    rest.insert(to.min(rest.len()), item);
    Some(rest)
}

/// The template once the list is reordered: the row's parts in the list's new order, the ones
/// switched off left out.
pub fn reordered(listed: &[RowPart], layout: &RowLayout) -> RowLayout {
    layout.changing(RowLayoutChange {
        parts: Some(parts_from_listed(listed, layout)),
        ..RowLayoutChange::default()
    })
}

/// The list read again from the row when the two disagree — the row was changed from somewhere
/// else — and kept when they agree, which keeps the switched-off parts where a drag put them.
pub fn synced_listed_parts(listed: &[RowPart], layout: &RowLayout) -> Vec<RowPart> {
    if listed.is_empty() || parts_from_listed(listed, layout) != layout.parts() {
        listed_parts(layout)
    } else {
        listed.to_vec()
    }
}

/// A row has to draw something, so the last part in it stays.
pub fn is_last_part(part: RowPart, layout: &RowLayout) -> bool {
    layout.shows(part)
        && layout
            .parts()
            .iter()
            .filter(|part| **part != RowPart::Gap)
            .count()
            == 1
}

/// What is said beside a part's switch: why the last one cannot be switched off, that the
/// figures are off while nothing is watched, or else when the part appears.
pub fn part_note(part: RowPart, layout: &RowLayout, watches_resources: bool) -> &'static str {
    if is_last_part(part, layout) {
        return "stays: a row has to draw something";
    }
    if part == RowPart::Resources && !watches_resources {
        return "off: turn on watching in Resources";
    }
    part_appears_when_briefly(part)
}

/// The template with `kind` counted or not.
pub fn counting(layout: &RowLayout, kind: ActivityKind, is_counted: bool) -> RowLayout {
    let mut kinds = layout.counter_kinds().clone();
    if is_counted {
        kinds.insert(kind);
    } else {
        kinds.remove(&kind);
    }
    layout.changing(RowLayoutChange {
        counter_kinds: Some(kinds),
        ..RowLayoutChange::default()
    })
}

/// The counter block's menu title: how many kinds it counts.
pub fn counter_kinds_title(kinds: &BTreeSet<ActivityKind>) -> String {
    let all = ActivityKind::ALL.len();
    if kinds.len() == all {
        "All kinds".to_owned()
    } else {
        format!("{} of {all} kinds", kinds.len())
    }
}

/// Which of `part_variant_titles(part)` the template has chosen.
pub fn variant_index(part: RowPart, layout: &RowLayout) -> usize {
    match part {
        RowPart::Name => usize::from(layout.name_style() == NameStyle::Title),
        RowPart::Model => usize::from(layout.model_style() == ModelStyle::Effort),
        RowPart::Context => match layout.context_style() {
            ContextStyle::Percent => 0,
            ContextStyle::Tokens => 1,
            ContextStyle::Both => 2,
        },
        RowPart::Resources => match layout.resource_style() {
            ResourceStyle::Memory => 0,
            ResourceStyle::Processor => 1,
            ResourceStyle::Both => 2,
        },
        _ => 0,
    }
}

/// The template with the `index`th variant of `part` chosen, and nothing else changed. An index
/// past either end is the nearest variant.
pub fn choosing_variant(layout: &RowLayout, index: usize, part: RowPart) -> RowLayout {
    let nearest = |count: usize| index.min(count - 1);
    let context = [
        ContextStyle::Percent,
        ContextStyle::Tokens,
        ContextStyle::Both,
    ];
    let resource = [
        ResourceStyle::Memory,
        ResourceStyle::Processor,
        ResourceStyle::Both,
    ];
    layout.changing(RowLayoutChange {
        name_style: (part == RowPart::Name).then_some(if index == 1 {
            NameStyle::Title
        } else {
            NameStyle::Fallback
        }),
        model_style: (part == RowPart::Model).then_some(if index == 1 {
            ModelStyle::Effort
        } else {
            ModelStyle::Plain
        }),
        context_style: (part == RowPart::Context)
            .then(|| context.get(nearest(context.len())).copied())
            .flatten(),
        resource_style: (part == RowPart::Resources)
            .then(|| resource.get(nearest(resource.len())).copied())
            .flatten(),
        ..RowLayoutChange::default()
    })
}

/// The whole template as one write of every key, as Swift's `RowLayoutStore.setLayout`: the
/// file never holds half of one template and half of another.
pub fn row_layout_writes(layout: &RowLayout) -> Vec<SettingWrite> {
    let mut values = row_layout_settings(layout);
    row_layout_key::ALL
        .into_iter()
        .filter_map(|key| values.remove(key).map(|value| SettingWrite { key, value }))
        .collect()
}

/// A part's name in the window.
pub const fn part_settings_name(part: RowPart) -> &'static str {
    match part {
        RowPart::Timer => "Elapsed",
        RowPart::Lamp => "Lamp",
        RowPart::Agent => "Agent",
        RowPart::Fault => "Problem",
        RowPart::Name => "Name",
        RowPart::Project => "Project",
        RowPart::Branch => "Branch",
        RowPart::Model => "Model",
        RowPart::Host => "Runs in",
        RowPart::Thread => "Thread",
        RowPart::Counters => "Counters",
        RowPart::Context => "Context",
        RowPart::Resources => "Memory & CPU",
        RowPart::Gap => "Gap",
    }
}

/// When a row has anything to draw in this part. Some parts are in every row and some in
/// almost none, and the name alone does not say which.
pub const fn part_appears_when(part: RowPart) -> &'static str {
    match part {
        RowPart::Timer | RowPart::Lamp | RowPart::Agent => "In every row.",
        RowPart::Gap => {
            "In every row. Everything after it sits at the right edge, and a row has exactly one."
        }
        RowPart::Fault => {
            "Only when this app has lost track of the session — rare, and the mark that says the \
             row may be out of date."
        }
        RowPart::Name => {
            "Whenever the agent has named the session. Until it does, the row falls back to the \
             project, unless you choose Name only."
        }
        RowPart::Project => "Whenever the session is working in a directory.",
        RowPart::Branch => "Only in a git repository.",
        RowPart::Model => "Once the session's transcript names the model.",
        RowPart::Host => {
            "Once the session says where it runs — a terminal, the desktop app, or the background."
        }
        RowPart::Thread => {
            "Only a Codex subagent or a review thread. A person's own session says nothing here."
        }
        RowPart::Counters => "Only while the session has work to count.",
        RowPart::Context => "Only when the agent reports how much of its context is used.",
        RowPart::Resources => {
            "Only while Agent Watch watches what agents use (Resources), and only while the \
             session's process runs. Counts the agent and everything it started."
        }
    }
}

/// The same answer in a few words, for the column beside the checkbox: given the sentence, the
/// column squeezed it to nothing.
pub const fn part_appears_when_briefly(part: RowPart) -> &'static str {
    match part {
        RowPart::Timer | RowPart::Lamp | RowPart::Agent | RowPart::Gap => "always",
        RowPart::Fault => "only with a problem",
        RowPart::Name => "once it is named",
        RowPart::Project | RowPart::Host => "almost always",
        RowPart::Branch => "only in a git repo",
        RowPart::Model => "once it is known",
        RowPart::Thread => "only a subagent",
        RowPart::Counters => "only while at work",
        RowPart::Context => "when reported",
        RowPart::Resources => "while its process runs",
    }
}

/// What this part can be asked to show, and what each choice is called; empty where there is
/// nothing to choose. The counter block has a list of its own: `activity_settings_name`.
pub const fn part_variant_titles(part: RowPart) -> &'static [&'static str] {
    match part {
        RowPart::Name => &["Name, else project", "Name only"],
        RowPart::Model => &["Name", "Name · effort"],
        RowPart::Context => &["Percent", "Tokens", "Percent · tokens"],
        RowPart::Resources => &["Memory", "CPU", "Memory · CPU"],
        RowPart::Timer
        | RowPart::Lamp
        | RowPart::Agent
        | RowPart::Fault
        | RowPart::Project
        | RowPart::Branch
        | RowPart::Host
        | RowPart::Thread
        | RowPart::Counters
        | RowPart::Gap => &[],
    }
}

/// A kind of work the counter block counts, in the plural and without a number: a person
/// choosing what to count is choosing a kind, not looking at one session.
pub const fn activity_settings_name(kind: ActivityKind) -> &'static str {
    match kind {
        ActivityKind::Shell => "Shell commands",
        ActivityKind::Subagent => "Subagents",
        ActivityKind::BackgroundTask => "Background tasks",
        ActivityKind::Compaction => "Compacting context",
        ActivityKind::Advisor => "Asking the advisor",
        ActivityKind::Elicitation => "MCP server questions",
        ActivityKind::Tool => "Tool calls",
    }
}

// MARK: - The Order page

pub const fn order_title(order: SessionOrder) -> &'static str {
    match order {
        SessionOrder::Arrival => "Arrival",
        SessionOrder::RecentActivity => "Recent activity",
        SessionOrder::Attention => "By state",
        SessionOrder::Blocks => "By blocks",
    }
}

/// What the order does, said beside its button: the four are chosen between by reading them.
pub const fn order_explanation(order: SessionOrder) -> &'static str {
    match order {
        SessionOrder::Arrival => "In the order sessions arrived. A row never moves by itself.",
        SessionOrder::RecentActivity => {
            "Whatever was heard from last goes on top. The busiest of the four."
        }
        SessionOrder::Attention => {
            "Needs you, working, done, idle, closed — the latest to join a group on top."
        }
        SessionOrder::Blocks => {
            "Blocks in the order you arrange below — the latest to join a block on top."
        }
    }
}

pub const fn block_title(block: SessionBlock) -> &'static str {
    match block {
        SessionBlock::Active => "Active",
        SessionBlock::Inactive => "Inactive",
        SessionBlock::Broken => "Broken",
        SessionBlock::Closed => "Closed",
    }
}

pub const fn block_explanation(block: SessionBlock) -> &'static str {
    match block {
        SessionBlock::Active => "alive, in any state",
        SessionBlock::Inactive => "limit reached, no signal, or never used for half an hour",
        SessionBlock::Broken => "its turn failed, or its terminal was closed under it",
        SessionBlock::Closed => "finished",
    }
}

/// What Restore Defaults on the Order page writes: the arrival order, and the blocks in their
/// first order.
pub fn restore_order_defaults() -> [SettingWrite; 2] {
    [
        set_session_order(SessionOrder::Arrival),
        set_session_block_order(&SessionBlock::DEFAULT_ORDER),
    ]
}

/// Who changes, and into what — eight steps that bring every session back where it began.
pub const ORDER_DEMO_SCRIPT: [(usize, SessionPhase); 8] = [
    (2, SessionPhase::Executing),
    (0, SessionPhase::Completed),
    (1, SessionPhase::Executing),
    (4, SessionPhase::Executing),
    (2, SessionPhase::Completed),
    (1, SessionPhase::WaitingForUser),
    (0, SessionPhase::Executing),
    (4, SessionPhase::Failed),
];

/// A made-up list that plays through the kind of day the widget sees, for the Order page to show
/// what an order does with it.
///
/// A loop: every session ends the eight steps in the phase it started in, so the list can play
/// forever without a jump back. Each step changes one session. Seven sessions, one per thing an
/// order has to place, so that every block has something in it.
#[derive(Debug, Clone, PartialEq)]
pub struct OrderDemo {
    sessions: Vec<SessionSnapshot>,
    now: Moment,
    step: usize,
}

impl Default for OrderDemo {
    fn default() -> Self {
        Self::new(Moment::from_unix_seconds(1_000_000))
    }
}

impl OrderDemo {
    pub fn new(now: Moment) -> Self {
        let heard = |seconds: u64| now.before(Duration::from_secs(seconds));
        let sessions = vec![
            demo_session(
                0,
                Some("Fix the flaky login test"),
                SessionPhase::Executing,
                heard(4),
                true,
            ),
            demo_session(
                1,
                Some("Port the probe to the new API"),
                SessionPhase::WaitingForUser,
                heard(30),
                true,
            ),
            demo_session(
                2,
                Some("Review the release notes"),
                SessionPhase::Completed,
                heard(90),
                true,
            ),
            // Opened long enough ago to have dropped out of the active ones, and never asked a
            // thing — the row names its project, the way a real one does.
            demo_session(3, None, SessionPhase::Idle, heard(7_200), false),
            demo_session(
                4,
                Some("Refactor the ingress"),
                SessionPhase::Failed,
                heard(240),
                true,
            ),
            demo_session(
                5,
                Some("Update the dependencies"),
                SessionPhase::SessionClosed,
                heard(600),
                true,
            ),
            demo_session(
                6,
                Some("Tidy the changelog"),
                SessionPhase::Disconnected,
                heard(2_400),
                true,
            ),
        ];
        Self {
            sessions,
            now,
            step: 0,
        }
    }

    /// A list that was at `step` with `sessions` at `now`: a shell that keeps the list itself
    /// hands it back this way.
    pub const fn resumed(sessions: Vec<SessionSnapshot>, now: Moment, step: usize) -> Self {
        Self {
            sessions,
            now,
            step,
        }
    }

    pub fn sessions(&self) -> &[SessionSnapshot] {
        &self.sessions
    }

    /// How many steps the list has played.
    pub const fn step(&self) -> usize {
        self.step
    }

    pub const fn now(&self) -> Moment {
        self.now
    }

    /// Whether the window plays the list for this order: only where rows move by themselves.
    pub const fn plays(order: SessionOrder) -> bool {
        match order {
            SessionOrder::RecentActivity | SessionOrder::Attention => true,
            SessionOrder::Arrival | SessionOrder::Blocks => false,
        }
    }

    /// The next step, `step` later: the session that changed is the one heard from last. How long
    /// a step is, is the theme's timing and the caller's to hand in.
    pub fn advance(&mut self, step: Duration) {
        let Some((index, phase)) = ORDER_DEMO_SCRIPT
            .get(self.step % ORDER_DEMO_SCRIPT.len())
            .copied()
        else {
            return;
        };
        self.now = self.now.after(step);
        if let Some(session) = self.sessions.get_mut(index) {
            session.phase = phase;
            session.last_observed_at = self.now;
            if phase.means_the_session_has_worked() {
                session.worked_once = Some(true);
            }
        }
        self.step += 1;
    }
}

fn demo_session(
    index: i64,
    title: Option<&str>,
    phase: SessionPhase,
    heard: Moment,
    worked: bool,
) -> SessionSnapshot {
    let source = if index % 2 == 0 {
        AgentSource::Claude
    } else {
        AgentSource::Codex
    };
    let mut session = SessionSnapshot::new(&format!("demo:session-{index}"), source, index, heard);
    session.title = title.map(str::to_owned);
    session.project_name = Some("agent-watch".to_owned());
    session.phase = phase;
    session.client_kind = Some(SessionClientKind::Cli);
    session.worked_once = Some(worked);
    session
}

// MARK: - The sample rows

/// When a sample session was last heard from, and when its two calls began: Swift's
/// `Date(timeIntervalSinceReferenceDate: 0)`, the first moment of 2001.
pub const SAMPLE_HEARD_AT: Moment = Moment::from_unix_seconds(978_307_200);

/// How long after it was last heard from a sample row is drawn, as Swift draws it.
pub const SAMPLE_SHOWN_AFTER: Duration = Duration::from_secs(4);

/// One session that has something for every part, so every part can be seen and placed: a
/// Codex subagent with a title, project, branch, model and effort, two calls running, its context
/// telemetry and a transcript that was not found.
pub fn sample_session(id: &str, phase: SessionPhase) -> SessionSnapshot {
    let mut sample = SessionSnapshot::new(id, AgentSource::Codex, 0, SAMPLE_HEARD_AT);
    sample.title = Some("Port the probe to the new API".to_owned());
    sample.project_name = Some("agent-watch".to_owned());
    sample.git_branch = Some("row-format".to_owned());
    sample.phase = phase;
    sample.activities = vec![
        SessionActivity::new("a", ActivityKind::Shell, SAMPLE_HEARD_AT),
        SessionActivity::new("b", ActivityKind::Tool, SAMPLE_HEARD_AT),
    ];
    sample.client_kind = Some(SessionClientKind::Cli);
    sample.model_name = Some("gpt-5-codex".to_owned());
    sample.reasoning_effort = Some("high".to_owned());
    sample.thread_kind = Some(SessionThreadKind::Subagent);
    sample.thread_nickname = Some("Darwin".to_owned());
    sample.monitoring_fault = Some(MonitoringFault::TranscriptNotFound);
    sample.context_telemetry = Some(SessionContextTelemetry {
        total_input_tokens: 212_000,
        used_percentage: Some(63.0),
    });
    sample
}

/// A lamp of each kind a person meets most — waiting, working, done — for the Appearance page,
/// as Swift's `SampleRowsPreview.phases`: the sample session in each of `SAMPLE_PHASES`, and
/// whether its row offers the `×`, which only the finished one does.
pub fn sample_phases() -> [(SessionSnapshot, bool); 3] {
    crate::theme_editor::SAMPLE_PHASES.map(|phase| {
        (
            sample_session(&format!("theme:{}", phase.name()), phase),
            phase == SessionPhase::Completed,
        )
    })
}

/// The same session at work and finished, for the Widget and Rows pages: what a row shows, and
/// the `×` only a finished row has. Each with whether its row offers the `×`.
pub fn sample_pair() -> [(SessionSnapshot, bool); 2] {
    [
        (
            sample_session("codex:sample", SessionPhase::Executing),
            false,
        ),
        (
            sample_session("codex:sample-finished", SessionPhase::Completed),
            true,
        ),
    ]
}
