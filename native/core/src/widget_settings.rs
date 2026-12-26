//! The settings of the widget, the menu and the icon that are not about colour, as the settings
//! file keeps them: the key of each, the value a fresh install is given, how each is read back —
//! a value out of range or of a kind this version does not know included — and what each
//! change writes.
//!
//! The Swift app's `WidgetSettingsStore`, with `ResourceMonitor`'s `resources.*` and
//! `AppUpdater`'s update check beside it. Which settings follow up a change, and how, is the
//! shell's; the one thing said here is which kind of setting a written key is.

use std::collections::BTreeMap;

use crate::json::JsonValue;
use crate::ordering::{SessionBlock, SessionOrder};
use crate::session::SessionAttention;
use crate::settings_file::{flag, number, string, strings};
use crate::spelling::spelled;
use crate::wire::AgentSource;

/// The keys of the settings file these settings are kept under.
pub mod key {
    pub const LOCKS_POSITION: &str = "lockWidgetPosition";
    pub const LOCKS_SIZE: &str = "lockWidgetSize";
    pub const CLOSED_SESSION_RETENTION: &str = "closedSessionRetentionSeconds";
    pub const TRANSCRIPT_POLL_INTERVAL: &str = "transcriptPollIntervalSeconds";
    pub const SCALE: &str = "widgetScale";
    pub const TOGGLE_SHORTCUT: &str = "toggleWidgetShortcut";
    pub const MENU_BAR_ICON_STYLE: &str = "menuBarIconStyle";
    pub const MENU_BAR_ICON_ATTENTIONS: &str = "menuBarIconAttentions";
    pub const LISTS_SESSIONS_IN_MENU: &str = "listsSessionsInMenu";
    pub const MENU_SESSION_ATTENTIONS: &str = "menuSessionAttentions";
    pub const MENU_SESSIONS_BEFORE_SCROLLING: &str = "menuSessionsBeforeScrolling";
    pub const SHOWS_USAGE_LIMITS_IN_MENU: &str = "showsUsageLimitsInMenu";
    pub const SHOWS_MACHINE_RESOURCES_IN_MENU: &str = "showsMachineResourcesInMenu";
    pub const SESSION_ORDER: &str = "sessionOrder";
    pub const SESSION_BLOCK_ORDER: &str = "sessionBlockOrder";
    pub const SHOWS_WIDGET: &str = "showsWidget";
    pub const SHOWS_FULL_SCREEN_DOT: &str = "showsFullScreenDot";
    pub const WAITING_BEACON_SCOPE: &str = "waitingBeaconScope";
    pub const SHOWS_HEADLESS_RUNS: &str = "showsHeadlessRuns";
    pub const CLAUDE_FOLDERS: &str = "claudeFolders";
    pub const CODEX_FOLDERS: &str = "codexFolders";
    /// Which program of the agent the app starts (`agent_program`). Absent until a person chooses.
    pub const CLAUDE_PROGRAM: &str = "claudeProgram";
    pub const CODEX_PROGRAM: &str = "codexProgram";
    pub const RESOURCES_ENABLED: &str = "resources.enabled";
    pub const RESOURCES_IN_MENU: &str = "resources.showsInMenu";
    pub const RESOURCES_IN_CARD: &str = "resources.showsInCard";
    pub const CHECKS_FOR_UPDATES_ON_LAUNCH: &str = "checkForUpdatesOnLaunch";
}

spelled! {
    /// What the status item draws, in the order the menu offers them. Spelled as the settings
    /// file names it.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
    pub enum MenuBarIconStyle {
        /// One sphere, each state shown that holds anything a patch of its colour on it.
        Sphere = "sphere",
        /// A mark and a number for each state shown.
        Counts = "counts",
    }
}

impl MenuBarIconStyle {
    /// Its name where a person chooses it.
    pub const fn title(self) -> &'static str {
        match self {
            Self::Sphere => "Sphere",
            Self::Counts => "Counts",
        }
    }
}

spelled! {
    /// Where the beacon of a session waiting for a person shows. Spelled as the settings file
    /// names it.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
    pub enum WaitingBeaconScope {
        FullScreenOnly = "fullScreenOnly",
        AllModes = "allModes",
    }
}

impl WaitingBeaconScope {
    /// Its name where a person chooses it.
    pub const fn title(self) -> &'static str {
        match self {
            Self::FullScreenOnly => "Full screen only",
            Self::AllModes => "All modes",
        }
    }
}

/// What happens to a session once the app knows it is over.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ClosedSessionRetention {
    /// Kept until the person dismisses it with `×`.
    Manual,
    /// Removed this many seconds after it closed.
    After(f64),
}

impl ClosedSessionRetention {
    /// What the file holds for it: the seconds, and `0` for keeping it.
    pub const fn seconds(self) -> f64 {
        match self {
            Self::Manual => 0.0,
            Self::After(seconds) => seconds,
        }
    }

    /// The retention a stored number of seconds stands for: none above zero is keeping it.
    pub fn from_seconds(seconds: f64) -> Self {
        if seconds > 0.0 {
            Self::After(seconds)
        } else {
            Self::Manual
        }
    }

    /// Its name where a person chooses it.
    #[expect(
        clippy::cast_possible_truncation,
        reason = "Swift's Int(_:) of an offered retention, a whole number of seconds"
    )]
    pub fn title(self) -> String {
        match self {
            Self::Manual => "Keep until dismissed".to_owned(),
            Self::After(seconds) if seconds < 120.0 => {
                format!("Remove after {} seconds", seconds as i64)
            }
            Self::After(seconds) => format!("Remove after {} minutes", (seconds / 60.0) as i64),
        }
    }
}

pub const DEFAULT_CLOSED_SESSION_RETENTION: f64 = 120.0;
pub const OFFERED_CLOSED_SESSION_RETENTIONS: [ClosedSessionRetention; 3] = [
    ClosedSessionRetention::After(120.0),
    ClosedSessionRetention::After(600.0),
    ClosedSessionRetention::Manual,
];

/// Five seconds: the slowest that still reads as the widget keeping up, and every read costs a
/// scan of a growing file.
pub const DEFAULT_TRANSCRIPT_POLL_INTERVAL: f64 = 5.0;
/// `None` is off. Below three seconds a read costs more than the delay it saves, above ten the
/// widget stops feeling live.
pub const OFFERED_TRANSCRIPT_POLL_INTERVALS: [Option<f64>; 4] =
    [Some(3.0), Some(5.0), Some(10.0), None];

pub const MINIMUM_SCALE: f64 = 0.5;
pub const MAXIMUM_SCALE: f64 = 2.0;
/// What a widget nobody has touched is drawn at: the middle of the range, not its floor.
pub const DEFAULT_SCALE: f64 = 1.0;
/// How far apart the sizes on offer are, in percent.
pub const SCALE_STEP_PERCENT: u32 = 5;

/// What the file holds when a person has cleared the shortcut: a state of its own, because a
/// missing key is what a fresh install looks like, and that one is given the default.
pub const NO_TOGGLE_SHORTCUT: &str = "";

/// Something waiting for the person, and something finished for them to look at.
pub const DEFAULT_MENU_SESSION_ATTENTIONS: [SessionAttention; 2] =
    [SessionAttention::NeedsPerson, SessionAttention::Done];
/// The most lines the menu showed before its list could scroll.
pub const DEFAULT_MENU_SESSIONS_BEFORE_SCROLLING: usize = 8;
/// Three is the fewest that still reads as a list; twenty fit a laptop's screen with the rest of
/// the menu.
pub const MENU_SESSIONS_BEFORE_SCROLLING: std::ops::RangeInclusive<usize> = 3..=20;

/// Every size on offer, the floor to the ceiling in `SCALE_STEP_PERCENT` steps, counted in whole
/// percents: 0.05 is not a number a double holds, and the last stop has to be the ceiling itself.
pub fn offered_scales() -> Vec<f64> {
    (50..=200)
        .step_by(SCALE_STEP_PERCENT as usize)
        .map(|percent: u32| f64::from(percent) / 100.0)
        .collect()
}

/// What a fresh install is given, every key at once: the file says what the app is going to do
/// rather than leaving it to the source. `toggle_shortcut` is the shortcut's text as the caller
/// stores it — the Swift app's is a macOS key code, and its development build has none.
pub fn default_values(toggle_shortcut: &str) -> BTreeMap<String, JsonValue> {
    let attentions = |attentions: &[SessionAttention]| {
        JsonValue::Array(
            stored_attentions(attentions)
                .into_iter()
                .map(JsonValue::string)
                .collect(),
        )
    };
    let values = [
        (key::LOCKS_POSITION, JsonValue::Bool(false)),
        (key::LOCKS_SIZE, JsonValue::Bool(false)),
        (
            key::CLOSED_SESSION_RETENTION,
            JsonValue::Number(DEFAULT_CLOSED_SESSION_RETENTION),
        ),
        (
            key::TRANSCRIPT_POLL_INTERVAL,
            JsonValue::Number(DEFAULT_TRANSCRIPT_POLL_INTERVAL),
        ),
        (key::SCALE, JsonValue::Number(DEFAULT_SCALE)),
        (key::TOGGLE_SHORTCUT, JsonValue::string(toggle_shortcut)),
        (
            key::MENU_BAR_ICON_STYLE,
            JsonValue::string(MenuBarIconStyle::Sphere.name()),
        ),
        (
            key::MENU_BAR_ICON_ATTENTIONS,
            attentions(&SessionAttention::COUNTED),
        ),
        (key::LISTS_SESSIONS_IN_MENU, JsonValue::Bool(true)),
        (key::SHOWS_USAGE_LIMITS_IN_MENU, JsonValue::Bool(false)),
        (key::SHOWS_MACHINE_RESOURCES_IN_MENU, JsonValue::Bool(false)),
        (
            key::MENU_SESSION_ATTENTIONS,
            attentions(&DEFAULT_MENU_SESSION_ATTENTIONS),
        ),
        (key::MENU_SESSIONS_BEFORE_SCROLLING, JsonValue::Number(8.0)),
        (
            key::SESSION_ORDER,
            JsonValue::string(SessionOrder::Arrival.name()),
        ),
        (
            key::SESSION_BLOCK_ORDER,
            JsonValue::Array(
                SessionBlock::DEFAULT_ORDER
                    .into_iter()
                    .map(|block| JsonValue::string(block.name()))
                    .collect(),
            ),
        ),
        (key::SHOWS_WIDGET, JsonValue::Bool(true)),
        (key::SHOWS_FULL_SCREEN_DOT, JsonValue::Bool(false)),
        (
            key::WAITING_BEACON_SCOPE,
            JsonValue::string(WaitingBeaconScope::FullScreenOnly.name()),
        ),
        (key::SHOWS_HEADLESS_RUNS, JsonValue::Bool(false)),
        (key::CLAUDE_FOLDERS, JsonValue::Array(Vec::new())),
        (key::CODEX_FOLDERS, JsonValue::Array(Vec::new())),
    ];
    values
        .into_iter()
        .map(|(key, value)| (key.to_owned(), value))
        .collect()
}

/// What a fresh install is given for the resources page: not watched until asked, and shown in
/// the menu and the card once it is.
pub fn resource_default_values() -> BTreeMap<String, JsonValue> {
    [
        (key::RESOURCES_ENABLED, false),
        (key::RESOURCES_IN_MENU, true),
        (key::RESOURCES_IN_CARD, true),
    ]
    .into_iter()
    .map(|(key, value)| (key.to_owned(), JsonValue::Bool(value)))
    .collect()
}

/// What a fresh install is given for the update check: on, except in a build that is never
/// updated.
pub fn update_default_values(is_development_build: bool) -> BTreeMap<String, JsonValue> {
    BTreeMap::from([(
        key::CHECKS_FOR_UPDATES_ON_LAUNCH.to_owned(),
        JsonValue::Bool(!is_development_build),
    )])
}

// MARK: - Reading

/// A flag of this file, or `default` when the key holds no flag.
fn flag_or(settings: &BTreeMap<String, JsonValue>, key: &str, default: bool) -> bool {
    flag(settings, key).unwrap_or(default)
}

pub fn locks_position(settings: &BTreeMap<String, JsonValue>) -> bool {
    flag_or(settings, key::LOCKS_POSITION, false)
}

pub fn locks_size(settings: &BTreeMap<String, JsonValue>) -> bool {
    flag_or(settings, key::LOCKS_SIZE, false)
}

pub fn closed_session_retention(settings: &BTreeMap<String, JsonValue>) -> ClosedSessionRetention {
    number(settings, key::CLOSED_SESSION_RETENTION).map_or(
        ClosedSessionRetention::After(DEFAULT_CLOSED_SESSION_RETENTION),
        ClosedSessionRetention::from_seconds,
    )
}

/// How often each working session's transcript is read, or `None` when it is not.
///
/// A stored value out of range is off rather than clamped: the only way one gets there is an
/// edited file, and reading a file every tenth of a second because a number was mistyped is
/// worse than not reading it.
pub fn transcript_poll_interval(settings: &BTreeMap<String, JsonValue>) -> Option<f64> {
    let Some(stored) = number(settings, key::TRANSCRIPT_POLL_INTERVAL) else {
        return Some(DEFAULT_TRANSCRIPT_POLL_INTERVAL);
    };
    (1.0..=60.0).contains(&stored).then_some(stored)
}

/// How much larger than its tuned size the widget draws itself: clamped and moved to the nearest
/// size on offer rather than refused, because a scale out of range still means larger or
/// smaller.
pub fn scale(settings: &BTreeMap<String, JsonValue>) -> f64 {
    number(settings, key::SCALE).map_or(DEFAULT_SCALE, normalized_scale)
}

/// The nearest size on offer, counted in percent — `scale * 100 / 5`, not `scale / 0.05` — so
/// that a size already on offer comes back as itself.
pub fn normalized_scale(scale: f64) -> f64 {
    let clamped = scale.clamp(MINIMUM_SCALE, MAXIMUM_SCALE);
    let step = f64::from(SCALE_STEP_PERCENT);
    (clamped * 100.0 / step).round() * step / 100.0
}

/// A length tuned at the standard size, drawn at `scale`: rounded to a whole point, as Swift's
/// `WidgetStyle.points`, because half a point is a blurred edge — at 125% a 19-point row is
/// 23.75, and a layout places a label on that half point rather than snap it.
pub fn points(base: f64, scale: f64) -> f64 {
    (base * scale).round()
}

/// The shortcut's text as the file holds it, `NO_TOGGLE_SHORTCUT` when a person cleared it, or
/// `None` when the file holds none — which the caller reads as its own default. What the text
/// means is the caller's: the Swift app's names a macOS key code.
pub fn toggle_shortcut_text(settings: &BTreeMap<String, JsonValue>) -> Option<&str> {
    string(settings, key::TOGGLE_SHORTCUT)
}

/// The sphere unless a person picks otherwise — including a style this version no longer has.
pub fn menu_bar_icon_style(settings: &BTreeMap<String, JsonValue>) -> MenuBarIconStyle {
    string(settings, key::MENU_BAR_ICON_STYLE)
        .and_then(MenuBarIconStyle::named)
        .unwrap_or(MenuBarIconStyle::Sphere)
}

/// Shown on a fresh install, then as it was left.
pub fn shows_widget(settings: &BTreeMap<String, JsonValue>) -> bool {
    flag_or(settings, key::SHOWS_WIDGET, true)
}

pub fn shows_full_screen_dot(settings: &BTreeMap<String, JsonValue>) -> bool {
    flag_or(settings, key::SHOWS_FULL_SCREEN_DOT, false)
}

pub fn waiting_beacon_scope(settings: &BTreeMap<String, JsonValue>) -> WaitingBeaconScope {
    string(settings, key::WAITING_BEACON_SCOPE)
        .and_then(WaitingBeaconScope::named)
        .unwrap_or(WaitingBeaconScope::FullScreenOnly)
}

/// Off until asked: a program starts headless runs, and the session that started one usually
/// has a row of its own already (ADR-0021).
pub fn shows_headless_runs(settings: &BTreeMap<String, JsonValue>) -> bool {
    flag_or(settings, key::SHOWS_HEADLESS_RUNS, false)
}

/// The states the icon counts, in reading order. All four until a person takes some away, and
/// never none: an empty list read from the file is all four, since a blank icon is the worse of
/// the two readings. A name this version does not know, and `closed`, are left out.
pub fn menu_bar_icon_attentions(settings: &BTreeMap<String, JsonValue>) -> Vec<SessionAttention> {
    let Some(stored) = strings(settings, key::MENU_BAR_ICON_ATTENTIONS) else {
        return SessionAttention::COUNTED.to_vec();
    };
    let named = counted_among(&stored);
    if named.is_empty() {
        SessionAttention::COUNTED.to_vec()
    } else {
        named
    }
}

pub fn shows_usage_limits_in_menu(settings: &BTreeMap<String, JsonValue>) -> bool {
    flag_or(settings, key::SHOWS_USAGE_LIMITS_IN_MENU, false)
}

pub fn shows_machine_resources_in_menu(settings: &BTreeMap<String, JsonValue>) -> bool {
    flag_or(settings, key::SHOWS_MACHINE_RESOURCES_IN_MENU, false)
}

/// Whether the menu lists sessions at all. On, because a feature that exists to be seen is not
/// served by a switch nobody would find.
pub fn lists_sessions_in_menu(settings: &BTreeMap<String, JsonValue>) -> bool {
    flag_or(settings, key::LISTS_SESSIONS_IN_MENU, true)
}

/// The states whose sessions the menu lists, in reading order, kept while the list itself is
/// off. Only counted states: a closed session is never listed (ADR-0002). Unlike the icon's, an
/// empty list is none.
pub fn menu_session_attentions(settings: &BTreeMap<String, JsonValue>) -> Vec<SessionAttention> {
    strings(settings, key::MENU_SESSION_ATTENTIONS).map_or_else(
        || DEFAULT_MENU_SESSION_ATTENTIONS.to_vec(),
        |stored| counted_among(&stored),
    )
}

/// How many sessions the menu shows before its list scrolls: clamped rather than refused, before
/// it becomes a whole number, which a huge one could not be.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "clamped to 3...20 and rounded before the cast"
)]
pub fn menu_sessions_before_scrolling(settings: &BTreeMap<String, JsonValue>) -> usize {
    let Some(stored) = number(settings, key::MENU_SESSIONS_BEFORE_SCROLLING) else {
        return DEFAULT_MENU_SESSIONS_BEFORE_SCROLLING;
    };
    let (lowest, highest) = (
        *MENU_SESSIONS_BEFORE_SCROLLING.start(),
        *MENU_SESSIONS_BEFORE_SCROLLING.end(),
    );
    #[expect(clippy::cast_precision_loss, reason = "the bounds are 3 and 20")]
    let clamped = stored.clamp(lowest as f64, highest as f64);
    clamped.round() as usize
}

/// The order sessions arrived in until a person picks another: the one where no row moves by
/// itself.
pub fn session_order(settings: &BTreeMap<String, JsonValue>) -> SessionOrder {
    string(settings, key::SESSION_ORDER)
        .and_then(SessionOrder::named)
        .unwrap_or(SessionOrder::Arrival)
}

/// The blocks top to bottom: every block once, whatever the file holds.
pub fn session_block_order(settings: &BTreeMap<String, JsonValue>) -> Vec<SessionBlock> {
    SessionBlock::normalized(&strings(settings, key::SESSION_BLOCK_ORDER).unwrap_or_default())
}

/// The folders a person added beside the agent's default one, as paths, in the order added.
pub fn extra_agent_folders(
    settings: &BTreeMap<String, JsonValue>,
    source: AgentSource,
) -> Vec<String> {
    strings(settings, folder_key(source))
        .unwrap_or_default()
        .into_iter()
        .map(str::to_owned)
        .collect()
}

pub const fn folder_key(source: AgentSource) -> &'static str {
    match source {
        AgentSource::Claude => key::CLAUDE_FOLDERS,
        AgentSource::Codex => key::CODEX_FOLDERS,
    }
}

/// The program of the agent a person chose, as the file holds it, or `None` when the app takes the
/// first there is. `agent_program` says what it means.
pub fn agent_program(settings: &BTreeMap<String, JsonValue>, source: AgentSource) -> Option<&str> {
    settings
        .get(program_key(source))
        .and_then(JsonValue::as_str)
        .filter(|stored| !stored.is_empty())
}

const fn program_key(source: AgentSource) -> &'static str {
    match source {
        AgentSource::Claude => key::CLAUDE_PROGRAM,
        AgentSource::Codex => key::CODEX_PROGRAM,
    }
}

/// Whether the agents' processes are watched at all.
pub fn watches_resources(settings: &BTreeMap<String, JsonValue>) -> bool {
    flag_or(settings, key::RESOURCES_ENABLED, false)
}

pub fn shows_resources_in_menu(settings: &BTreeMap<String, JsonValue>) -> bool {
    flag_or(settings, key::RESOURCES_IN_MENU, true)
}

pub fn shows_resources_in_card(settings: &BTreeMap<String, JsonValue>) -> bool {
    flag_or(settings, key::RESOURCES_IN_CARD, true)
}

/// Whether the app looks for an update at launch: never in a build that is never updated.
pub fn checks_for_updates_on_launch(
    settings: &BTreeMap<String, JsonValue>,
    is_development_build: bool,
) -> bool {
    !is_development_build && flag_or(settings, key::CHECKS_FOR_UPDATES_ON_LAUNCH, true)
}

/// The counted states among `names`, in reading order.
fn counted_among(names: &[&str]) -> Vec<SessionAttention> {
    SessionAttention::COUNTED
        .into_iter()
        .filter(|attention| names.contains(&attention.name()))
        .collect()
}

/// States as the file keeps them: by name, in the order the icon reads them, so the file does
/// not reorder itself with every click.
fn stored_attentions(attentions: &[SessionAttention]) -> Vec<&'static str> {
    SessionAttention::COUNTED
        .into_iter()
        .filter(|attention| attentions.contains(attention))
        .map(SessionAttention::name)
        .collect()
}

// MARK: - Writing

/// One value to put into the file.
#[derive(Debug, Clone, PartialEq)]
pub struct SettingWrite {
    pub key: &'static str,
    pub value: JsonValue,
}

impl SettingWrite {
    pub(crate) fn new(key: &'static str, value: JsonValue) -> Self {
        Self { key, value }
    }
}

/// A new scale, as the nearest size on offer, or nothing when the widget is at that size
/// already: the slider fires on every frame of a drag, and each write rebuilds every row.
pub fn set_scale(settings: &BTreeMap<String, JsonValue>, scale: f64) -> Option<SettingWrite> {
    let normalized = normalized_scale(scale);
    #[expect(
        clippy::float_cmp,
        reason = "both sides come out of the same arithmetic, as Swift compares them"
    )]
    let unchanged = normalized == self::scale(settings);
    (!unchanged).then(|| SettingWrite::new(key::SCALE, JsonValue::Number(normalized)))
}

/// The icon counting `attention` or not, or nothing when that would leave it counting none: the
/// menu greys the last state, but the menu is not the only writer.
pub fn set_menu_bar_icon_shows(
    settings: &BTreeMap<String, JsonValue>,
    attention: SessionAttention,
    is_shown: bool,
) -> Option<SettingWrite> {
    let shown = toggled(&menu_bar_icon_attentions(settings), attention, is_shown);
    (!shown.is_empty()).then(|| SettingWrite::new(key::MENU_BAR_ICON_ATTENTIONS, words(&shown)))
}

/// The menu listing `attention`'s sessions or not. Any set may be stored, none included.
pub fn set_menu_lists(
    settings: &BTreeMap<String, JsonValue>,
    attention: SessionAttention,
    is_listed: bool,
) -> SettingWrite {
    let listed = toggled(&menu_session_attentions(settings), attention, is_listed);
    SettingWrite::new(key::MENU_SESSION_ATTENTIONS, words(&listed))
}

/// The sessions before the menu's list scrolls, clamped into range.
#[expect(
    clippy::cast_precision_loss,
    reason = "clamped to 3...20 before the cast"
)]
pub fn set_menu_sessions_before_scrolling(count: usize) -> SettingWrite {
    let clamped = count.clamp(
        *MENU_SESSIONS_BEFORE_SCROLLING.start(),
        *MENU_SESSIONS_BEFORE_SCROLLING.end(),
    );
    SettingWrite::new(
        key::MENU_SESSIONS_BEFORE_SCROLLING,
        JsonValue::Number(clamped as f64),
    )
}

/// The blocks top to bottom, every block once.
pub fn set_session_block_order(blocks: &[SessionBlock]) -> SettingWrite {
    let names: Vec<&str> = blocks.iter().map(|block| block.name()).collect();
    SettingWrite::new(
        key::SESSION_BLOCK_ORDER,
        JsonValue::Array(
            SessionBlock::normalized(&names)
                .into_iter()
                .map(|block| JsonValue::string(block.name()))
                .collect(),
        ),
    )
}

/// A switch of these settings turned on or off: the locks, the widget shown, the menu's
/// details, the full-screen beacon, headless runs and the resources page.
pub fn set_flag(key: &'static str, is_on: bool) -> SettingWrite {
    SettingWrite::new(key, JsonValue::Bool(is_on))
}

/// The update check at launch turned on or off, or nothing in a build that is never updated.
pub fn set_checks_for_updates_on_launch(
    is_on: bool,
    is_development_build: bool,
) -> Option<SettingWrite> {
    (!is_development_build).then(|| set_flag(key::CHECKS_FOR_UPDATES_ON_LAUNCH, is_on))
}

/// The transcript read every `interval` seconds, or not at all, stored as `0`.
pub fn set_transcript_poll_interval(interval: Option<f64>) -> SettingWrite {
    SettingWrite::new(
        key::TRANSCRIPT_POLL_INTERVAL,
        JsonValue::Number(interval.unwrap_or(0.0)),
    )
}

pub fn set_closed_session_retention(retention: ClosedSessionRetention) -> SettingWrite {
    SettingWrite::new(
        key::CLOSED_SESSION_RETENTION,
        JsonValue::Number(retention.seconds()),
    )
}

/// The shortcut's text as the caller stores it, or `NO_TOGGLE_SHORTCUT` for none.
pub fn set_toggle_shortcut(text: Option<&str>) -> SettingWrite {
    SettingWrite::new(
        key::TOGGLE_SHORTCUT,
        JsonValue::string(text.unwrap_or(NO_TOGGLE_SHORTCUT)),
    )
}

pub fn set_menu_bar_icon_style(style: MenuBarIconStyle) -> SettingWrite {
    SettingWrite::new(key::MENU_BAR_ICON_STYLE, JsonValue::string(style.name()))
}

pub fn set_waiting_beacon_scope(scope: WaitingBeaconScope) -> SettingWrite {
    SettingWrite::new(key::WAITING_BEACON_SCOPE, JsonValue::string(scope.name()))
}

pub fn set_session_order(order: SessionOrder) -> SettingWrite {
    SettingWrite::new(key::SESSION_ORDER, JsonValue::string(order.name()))
}

pub fn set_extra_folders(source: AgentSource, paths: &[&str]) -> SettingWrite {
    SettingWrite::new(
        folder_key(source),
        JsonValue::Array(paths.iter().map(|path| JsonValue::string(path)).collect()),
    )
}

pub fn set_agent_program(source: AgentSource, stored: &str) -> SettingWrite {
    SettingWrite::new(program_key(source), JsonValue::string(stored))
}

fn toggled(
    current: &[SessionAttention],
    attention: SessionAttention,
    is_on: bool,
) -> Vec<SessionAttention> {
    SessionAttention::COUNTED
        .into_iter()
        .chain([SessionAttention::Closed])
        .filter(|candidate| {
            if *candidate == attention {
                is_on
            } else {
                current.contains(candidate)
            }
        })
        .collect()
}

fn words(attentions: &[SessionAttention]) -> JsonValue {
    JsonValue::Array(
        stored_attentions(attentions)
            .into_iter()
            .map(JsonValue::string)
            .collect(),
    )
}

// MARK: - What a change is about

/// Which kind of setting a written key is, for the one place that knows what to follow each up
/// with — the shell's. One vocabulary across the stores of the settings file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WidgetSetting {
    InteractionLocks,
    ClosedSessionRetention,
    TranscriptPollInterval,
    Theme,
    Scale,
    ToggleShortcut,
    RowLayout,
    MenuBarIcon,
    MenuSessions,
    SessionOrder,
    HeadlessRuns,
    AgentFolders,
}

/// The setting a write of `key` changes, or `None` for a key whose new value is read when it is
/// next needed and needs no follow-up — the widget shown at the next launch, the menu's details
/// on its next opening.
pub fn announced_setting(key: &str) -> Option<WidgetSetting> {
    let setting = match key {
        crate::theme_store::key::THEME | crate::theme_store::key::MODE => WidgetSetting::Theme,
        key::LOCKS_POSITION | key::LOCKS_SIZE => WidgetSetting::InteractionLocks,
        key::CLOSED_SESSION_RETENTION => WidgetSetting::ClosedSessionRetention,
        key::TRANSCRIPT_POLL_INTERVAL => WidgetSetting::TranscriptPollInterval,
        key::SCALE => WidgetSetting::Scale,
        key::TOGGLE_SHORTCUT | crate::virtual_key_shortcut::KEY => WidgetSetting::ToggleShortcut,
        key::MENU_BAR_ICON_STYLE
        | key::MENU_BAR_ICON_ATTENTIONS
        | key::SHOWS_FULL_SCREEN_DOT
        | key::WAITING_BEACON_SCOPE => WidgetSetting::MenuBarIcon,
        key::LISTS_SESSIONS_IN_MENU
        | key::MENU_SESSION_ATTENTIONS
        | key::MENU_SESSIONS_BEFORE_SCROLLING => WidgetSetting::MenuSessions,
        key::SESSION_ORDER | key::SESSION_BLOCK_ORDER => WidgetSetting::SessionOrder,
        key::SHOWS_HEADLESS_RUNS => WidgetSetting::HeadlessRuns,
        key::CLAUDE_FOLDERS | key::CODEX_FOLDERS => WidgetSetting::AgentFolders,
        key if key.starts_with("rowLayout.") => WidgetSetting::RowLayout,
        _ => return None,
    };
    Some(setting)
}
