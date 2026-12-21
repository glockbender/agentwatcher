//! The settings window's words and choices, as the core gives them, put into the window; and what
//! each of its controls writes into the settings file — on the Rows page, the whole template. The window itself is `ui/settings.slint`;
//! opening it, writing and applying a write are `main.rs`'s, which holds the app.

use agent_watch_core::event_log;
use agent_watch_core::menu::attention_name;
use agent_watch_core::ordering::{SessionBlock, SessionOrder};
use agent_watch_core::resources_page;
use agent_watch_core::session::{ActivityKind, SessionAttention};
use agent_watch_core::settings_pages::{
    IconHome, SIDEBAR, SettingsHistory, SettingsPage, appearance, general, menu_bar, order, rows,
    themes, waiting_beacon, widget,
};
use agent_watch_core::settings_window::{
    OrderDemo, activity_settings_name, block_explanation, block_title, choosing_variant,
    counter_kinds_title, counting, is_last_part, moving, order_explanation, order_title, part_note,
    part_settings_name, part_variant_titles, parts_switching, reordered, restore_order_defaults,
    variant_index,
};
use agent_watch_core::theme::{DotTiming, Theme, ThemeMode, ThemeRefusal, TimingField};
use agent_watch_core::theme_editor::{FOLDER_NOTE, corner_title, corner_written, themes_note};
use agent_watch_core::theme_store;
use agent_watch_core::virtual_key_shortcut;
use agent_watch_core::widget_card::{transcript_interval_title, transcript_reading_summary};
use agent_watch_core::widget_frame::{key as frame_key, reset_size};
use agent_watch_core::widget_row::{RowLayout, RowLayoutChange, RowPart};
use agent_watch_core::widget_settings::{
    OFFERED_CLOSED_SESSION_RETENTIONS, OFFERED_TRANSCRIPT_POLL_INTERVALS, SettingWrite,
    WaitingBeaconScope, key, offered_scales, set_closed_session_retention, set_flag,
    set_menu_bar_icon_shows, set_menu_lists, set_scale, set_session_block_order, set_session_order,
    set_transcript_poll_interval, set_waiting_beacon_scope,
};
use agent_watch_core::{JsonValue, ResourceReport};
use agent_watch_windows::theme_files::EditError;
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};

use crate::settings::Settings;
use crate::ui::{
    BeaconField, KindLine, NamedLine, PartLine, ResourceLine, ResourcesShown, SettingsWindow,
    SidebarEntry, StateLine, ThemeLine, VariantSet,
};

/// The app's icon lives in the notification area, so its page is `Tray Icon`.
const ICON_HOME: IconHome = IconHome::Tray;

/// The General page's Updates group, in Swift's `GeneralPane` words. A copy Velopack did not
/// install says it is a development build, as a macOS build that is never updated does.
const UPDATES_HEADING: &str = "Updates";
const VERSION_LABEL: &str = "Version";
const DEVELOPMENT_BUILD: &str = "Development build";
const CHECK_NOW: &str = "Check Now";
const CHECK_AUTOMATICALLY: &str = "Check for updates automatically";

/// The pages Windows draws so far; the others stand greyed in the sidebar, and a link to one
/// is greyed too.
const DRAWN: [SettingsPage; 13] = [
    SettingsPage::General,
    SettingsPage::Tooling,
    SettingsPage::GitProtection,
    SettingsPage::WorktreeDisk,
    SettingsPage::Resources,
    SettingsPage::Diagnostics,
    SettingsPage::Appearance,
    SettingsPage::Themes,
    SettingsPage::MenuBar,
    SettingsPage::WaitingBeacon,
    SettingsPage::Widget,
    SettingsPage::Rows,
    SettingsPage::Order,
];

/// Whether Windows draws `page`.
pub fn is_drawn(page: SettingsPage) -> bool {
    DRAWN.contains(&page)
}

/// Whether `page` shows themes, so that opening it reads their folder again, as Swift's
/// `SettingsModel` does: the Appearance pages and Waiting Beacon.
pub fn shows_themes(page: SettingsPage) -> bool {
    page.parent() == SettingsPage::Appearance || page == SettingsPage::WaitingBeacon
}

/// The page a link opens: 0 Rows and 1 Order from the Widget page, 2 Waiting Beacon from the
/// Menu Bar page, 3 Edit Theme and 4 Your Themes from the Appearance page.
pub const fn link_target(index: i32) -> Option<SettingsPage> {
    match index {
        0 => Some(SettingsPage::Rows),
        1 => Some(SettingsPage::Order),
        2 => Some(SettingsPage::WaitingBeacon),
        3 => Some(SettingsPage::Theme),
        4 => Some(SettingsPage::Themes),
        5 => Some(SettingsPage::Resources),
        _ => None,
    }
}

/// Which page the window's right side shows, as `ui/settings.slint` numbers them.
const fn page_shown(page: SettingsPage) -> i32 {
    match page {
        SettingsPage::Widget => 1,
        SettingsPage::Rows => 2,
        SettingsPage::Order => 3,
        SettingsPage::WaitingBeacon => 4,
        SettingsPage::MenuBar => 5,
        SettingsPage::Appearance => 6,
        SettingsPage::Themes => 7,
        SettingsPage::Diagnostics => 8,
        SettingsPage::Tooling => 9,
        SettingsPage::GitProtection => 10,
        SettingsPage::WorktreeDisk => 11,
        SettingsPage::Resources => 12,
        _ => 0,
    }
}

/// A switch that writes one flag, as the window numbers it: the General page's, the Tray Icon
/// page's list and its PC line, and the Resources page's three.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Switch {
    ShowsWidget,
    LocksPosition,
    LocksSize,
    ShowsHeadlessRuns,
    ShowsBeacon,
    ListsSessions,
    ChecksForUpdates,
    WatchesResources,
    ResourcesInMenu,
    ResourcesInCard,
    MachineInMenu,
}

impl Switch {
    pub const fn from_index(index: i32) -> Option<Self> {
        match index {
            0 => Some(Self::ShowsWidget),
            1 => Some(Self::LocksPosition),
            2 => Some(Self::LocksSize),
            3 => Some(Self::ShowsHeadlessRuns),
            4 => Some(Self::ShowsBeacon),
            5 => Some(Self::ListsSessions),
            6 => Some(Self::ChecksForUpdates),
            7 => Some(Self::WatchesResources),
            8 => Some(Self::ResourcesInMenu),
            9 => Some(Self::ResourcesInCard),
            10 => Some(Self::MachineInMenu),
            _ => None,
        }
    }

    /// What turning it writes. The widget's own switch is `main.rs`'s: it shows or hides the
    /// widget as the icon's menu does, which writes the same key.
    pub fn write(self, is_on: bool) -> SettingWrite {
        let key = match self {
            Self::ShowsWidget => key::SHOWS_WIDGET,
            Self::LocksPosition => key::LOCKS_POSITION,
            Self::LocksSize => key::LOCKS_SIZE,
            Self::ShowsHeadlessRuns => key::SHOWS_HEADLESS_RUNS,
            Self::ShowsBeacon => key::SHOWS_FULL_SCREEN_DOT,
            Self::ListsSessions => key::LISTS_SESSIONS_IN_MENU,
            Self::ChecksForUpdates => key::CHECKS_FOR_UPDATES_ON_LAUNCH,
            Self::WatchesResources => key::RESOURCES_ENABLED,
            Self::ResourcesInMenu => key::RESOURCES_IN_MENU,
            Self::ResourcesInCard => key::RESOURCES_IN_CARD,
            Self::MachineInMenu => key::SHOWS_MACHINE_RESOURCES_IN_MENU,
        };
        set_flag(key, is_on)
    }
}

/// What turning the icon's switch of the state at `index` writes, or nothing when it would
/// leave the icon showing no state: that switch is greyed, and nothing else on the page writes.
pub fn icon_state_write(settings: &Settings, index: i32, is_on: bool) -> Option<SettingWrite> {
    let attention = counted_at(index)?;
    set_menu_bar_icon_shows(settings.values(), attention, is_on)
}

/// What turning the menu's switch of the state at `index` writes.
pub fn menu_state_write(settings: &Settings, index: i32, is_on: bool) -> Option<SettingWrite> {
    let attention = counted_at(index)?;
    Some(set_menu_lists(settings.values(), attention, is_on))
}

/// The counted state at `index`, as both lists of the Menu Bar page order them.
fn counted_at(index: i32) -> Option<SessionAttention> {
    SessionAttention::COUNTED
        .get(usize::try_from(index).ok()?)
        .copied()
}

/// The Menu Bar page's switches of the icon's states: each on while the icon shows it, and the
/// last one shown greyed, as Swift greys it.
pub fn icon_state_lines(settings: &Settings) -> Vec<StateLine> {
    let shown = &settings.icon_attentions;
    SessionAttention::COUNTED
        .iter()
        .map(|attention| StateLine {
            name: attention_name(*attention).into(),
            on: shown.contains(attention),
            enabled: !menu_bar::last_icon_state(shown, *attention),
        })
        .collect()
}

/// The Menu Bar page's switches of the menu's states: each on while the menu lists it, and all
/// greyed while it lists no sessions.
pub fn menu_state_lines(settings: &Settings) -> Vec<StateLine> {
    SessionAttention::COUNTED
        .iter()
        .map(|attention| StateLine {
            name: attention_name(*attention).into(),
            on: settings.menu_attentions.contains(attention),
            enabled: settings.lists_sessions(),
        })
        .collect()
}

/// The retention chosen at `index` of the offered ones.
pub fn retention_write(index: i32) -> Option<SettingWrite> {
    let retention = OFFERED_CLOSED_SESSION_RETENTIONS.get(usize::try_from(index).ok()?)?;
    Some(set_closed_session_retention(*retention))
}

/// Where the beacon shows, chosen at `index` of the page's list.
pub fn scope_write(index: i32) -> Option<SettingWrite> {
    let scope = WaitingBeaconScope::ALL.get(usize::try_from(index).ok()?)?;
    Some(set_waiting_beacon_scope(*scope))
}

/// The beacon's corner chosen at `index` of the page's list, left first: the change to make to
/// the theme in use.
pub fn corner_change(index: i32) -> Option<impl Fn(&mut Theme)> {
    let corner = match index {
        0 => corner_written(false),
        1 => corner_written(true),
        _ => return None,
    };
    Some(move |theme: &mut Theme| corner.clone_into(&mut theme.timing.dot.corner))
}

/// The theme's beacon number at `index` of the page's sliders, as the slider was let go of it:
/// the change to make to the theme in use, in the unit's steps (points are whole).
pub fn beacon_number_change(index: i32, value: f32) -> Option<impl Fn(&mut Theme)> {
    let field = DotTiming::fields()
        .into_iter()
        .nth(usize::try_from(index).ok()?)?;
    let (set, number) = (field.set, field.unit.written(f64::from(value)));
    Some(move |theme: &mut Theme| set(&mut theme.timing.dot, number))
}

/// A beacon slider moving: its number said beside it as it will be written, before anything is.
pub fn beacon_field_moved(window: &SettingsWindow, index: i32, value: f32) {
    let model = window.get_beacon_fields();
    let Ok(row) = usize::try_from(index) else {
        return;
    };
    if let (Some(mut line), Some(field)) = (model.row_data(row), DotTiming::fields().get(row)) {
        line.text = moving_text(field, value).into();
        line.value = value;
        model.set_row_data(row, line);
    }
}

/// What a moving slider says beside it: the number it will write.
fn moving_text(field: &TimingField<DotTiming>, value: f32) -> String {
    field.unit.text(field.unit.written(f64::from(value)))
}

/// Why a change to the theme was not made, as the page says it. The core's words for what it
/// refuses; the system's for the disk, as Swift shows Foundation's.
pub fn theme_problem_text(error: &EditError) -> String {
    match error {
        // A change never reads a file, so `Unreadable` does not come from one.
        EditError::Problem(problem) => problem.message(ThemeRefusal::sentence),
        EditError::FileName(file) => {
            format!("Windows cannot keep this theme in a file called “{file}”.")
        }
        EditError::Disk(error) => error.to_string(),
    }
}

/// What the theme chosen at `index` of the ones on offer writes.
pub fn theme_write(settings: &Settings, index: i32) -> Option<SettingWrite> {
    let theme = settings.shelf.themes().get(usize::try_from(index).ok()?)?;
    Some(theme_store::select(theme))
}

/// Where the size in force stands among the sizes on offer: the file's, moved to the nearest.
fn size_index(settings: &Settings) -> i32 {
    index_of(&offered_scales(), &settings.style().scale())
}

/// What the size chosen at `index` writes: nothing for the size in force, as Swift's `setScale`.
pub fn scale_write(settings: &Settings, index: i32) -> Option<SettingWrite> {
    let scale = *offered_scales().get(usize::try_from(index).ok()?)?;
    set_scale(settings.values(), scale)
}

/// What the mode chosen at `index` writes.
pub fn mode_write(index: i32) -> Option<SettingWrite> {
    let mode = ThemeMode::ALL.get(usize::try_from(index).ok()?)?;
    Some(theme_store::set_mode(*mode))
}

/// The note under the Appearance page's themes: the last change's refusal, else the files that
/// are not themes, each as "file: why" in the core's words, as Swift words them where Foundation
/// has no sentence, else what a theme is.
pub fn appearance_note(settings: &Settings, problem: &str) -> String {
    let unreadable: Vec<String> = settings
        .shelf
        .problems()
        .iter()
        .map(|(file, refusal)| format!("{file}: {}", refusal.sentence()))
        .collect();
    themes_note((!problem.is_empty()).then_some(problem), &unreadable)
}

/// Why a change to the theme is not made while the settings file does not read and cannot be
/// moved aside: the theme in use is named there, and a change made without it would copy the
/// built-in theme again.
pub const UNREADABLE_SETTINGS: &str = "The settings file is not one Agent Watch can read, and it \
could not be moved aside, so the theme is left as it is.";

/// What the window says once a settings file that did not read was moved aside, as the file
/// `name` beside the new one: a file moved in silence is a person's settings reset for no reason.
pub fn kept_aside_text(name: &str) -> String {
    format!(
        "The settings file could not be read, so Agent Watch kept it as “{name}” and started a new one."
    )
}

/// The interval chosen at `index` of the offered ones.
pub fn transcript_write(index: i32) -> Option<SettingWrite> {
    let interval = OFFERED_TRANSCRIPT_POLL_INTERVALS.get(usize::try_from(index).ok()?)?;
    Some(set_transcript_poll_interval(*interval))
}

/// `Reset Size`: the core's return to following the sessions, at the width a fresh widget has on
/// Windows rather than the core's 340: the reset gives the widget a fresh install had.
pub fn reset_size_writes() -> [SettingWrite; 3] {
    reset_size().map(|write| {
        if write.key == frame_key::WIDTH {
            SettingWrite {
                key: frame_key::WIDTH,
                value: JsonValue::Number(crate::style::STANDARD_WIDTH),
            }
        } else {
            write
        }
    })
}

/// A change made on the Rows page; a line is told by its place in the list, a kind by its
/// place in `ActivityKind::ALL`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowsEdit {
    Switch { line: usize, is_on: bool },
    Variant { line: usize, variant: usize },
    Count { kind: usize, is_counted: bool },
    Shorten(usize),
    KeepColumn(bool),
}

/// The template once `edit` is made, or none for a line, kind or choice that is not there and
/// for the last part switched off: a row has to draw something.
pub fn edited_layout(edit: RowsEdit, listed: &[RowPart], layout: &RowLayout) -> Option<RowLayout> {
    let change = |change: RowLayoutChange| Some(layout.changing(change));
    match edit {
        RowsEdit::Switch { line, is_on } => {
            let part = *listed.get(line)?;
            if part == RowPart::Gap || (!is_on && is_last_part(part, layout)) {
                return None;
            }
            change(RowLayoutChange {
                parts: Some(parts_switching(listed, layout, part, is_on)),
                ..RowLayoutChange::default()
            })
        }
        RowsEdit::Variant { line, variant } => {
            let part = *listed.get(line)?;
            (variant < part_variant_titles(part).len())
                .then(|| choosing_variant(layout, variant, part))
        }
        RowsEdit::Count { kind, is_counted } => {
            Some(counting(layout, *ActivityKind::ALL.get(kind)?, is_counted))
        }
        RowsEdit::Shorten(index) => change(RowLayoutChange {
            flexible: Some(*rows::shortenable_parts(layout).get(index)?),
            ..RowLayoutChange::default()
        }),
        RowsEdit::KeepColumn(is_kept) => change(RowLayoutChange {
            reserves_dismiss_column: Some(is_kept),
            ..RowLayoutChange::default()
        }),
    }
}

/// The list and the template once the line at `from` is dragged to `to`; none when it lands
/// where it was or there is no such line.
pub fn moved_rows(
    listed: &[RowPart],
    layout: &RowLayout,
    from: usize,
    to: usize,
) -> Option<(Vec<RowPart>, RowLayout)> {
    let moved = moving(listed, from, to).filter(|moved| moved != listed)?;
    let layout = reordered(&moved, layout);
    Some((moved, layout))
}

/// The lines of the Rows page's list, in the list's order.
pub fn part_lines(
    listed: &[RowPart],
    layout: &RowLayout,
    watches_resources: bool,
) -> Vec<PartLine> {
    listed
        .iter()
        .map(|part| PartLine {
            kind: RowPart::ALL
                .iter()
                .position(|candidate| candidate == part)
                .and_then(|index| i32::try_from(index).ok())
                .unwrap_or(-1),
            name: part_settings_name(*part).into(),
            help: rows::part_help(*part).into(),
            note: part_note(*part, layout, watches_resources).into(),
            shown: layout.shows(*part),
            switchable: !is_last_part(*part, layout),
            gap: *part == RowPart::Gap,
            variant: i32::try_from(variant_index(*part, layout)).unwrap_or(0),
            counters: *part == RowPart::Counters,
        })
        .collect()
}

/// The kinds of work the counter block's menu offers, each ticked when counted.
pub fn kind_lines(layout: &RowLayout) -> Vec<KindLine> {
    ActivityKind::ALL
        .iter()
        .map(|kind| KindLine {
            name: activity_settings_name(*kind).into(),
            counted: layout.counter_kinds().contains(kind),
        })
        .collect()
}

/// `lines` put into the window's list: row by row where the list keeps its length, so a list,
/// a panel or a tooltip open on it stays through the clock's refresh each second; or a new list,
/// which the caller sets.
pub fn refreshed<T: Clone + PartialEq + 'static>(
    current: &ModelRc<T>,
    lines: Vec<T>,
) -> Option<ModelRc<T>> {
    if current.row_count() != lines.len() {
        return Some(ModelRc::new(VecModel::from(lines)));
    }
    for (index, line) in lines.into_iter().enumerate() {
        if current.row_data(index).as_ref() != Some(&line) {
            current.set_row_data(index, line);
        }
    }
    None
}

/// The sidebar's page at `index`, when Windows draws it.
pub fn page_at(index: i32) -> Option<SettingsPage> {
    let page = *SIDEBAR.get(usize::try_from(index).ok()?)?;
    is_drawn(page).then_some(page)
}

/// Where a choice stands among the offered ones, or -1 for a value a hand wrote that is not
/// among them: the list then shows none, as a picker on macOS does.
fn index_of<T: PartialEq>(offered: &[T], value: &T) -> i32 {
    offered
        .iter()
        .position(|candidate| candidate == value)
        .and_then(|index| i32::try_from(index).ok())
        .unwrap_or(-1)
}

fn strings(texts: impl IntoIterator<Item = String>) -> ModelRc<SharedString> {
    ModelRc::new(VecModel::from(
        texts
            .into_iter()
            .map(SharedString::from)
            .collect::<Vec<_>>(),
    ))
}

/// The words that never change, said once when the window is made.
pub fn label(window: &SettingsWindow) {
    window.set_pages(ModelRc::new(VecModel::from(
        SIDEBAR
            .iter()
            .map(|page| SidebarEntry {
                title: page.title_for(ICON_HOME).into(),
                enabled: DRAWN.contains(page),
            })
            .collect::<Vec<_>>(),
    )));
    window.set_widget_heading("Widget".into());
    window.set_show_widget_text(general::SHOW_WIDGET.into());
    window.set_lock_position_text(general::LOCK_POSITION.into());
    window.set_lock_position_help(general::LOCK_POSITION_HELP.into());
    window.set_lock_size_text(general::LOCK_SIZE.into());
    window.set_lock_size_help(general::LOCK_SIZE_HELP.into());
    window.set_reset_position_text(general::RESET_POSITION.into());
    window.set_reset_size_text(general::RESET_SIZE.into());
    window.set_shortcut_heading(virtual_key_shortcut::SECTION_TITLE.into());
    label_updates_and_diagnostics(window);
    window.set_shortcut_row_text(virtual_key_shortcut::ROW_TITLE.into());
    window.set_shortcut_clear_text(virtual_key_shortcut::CLEAR_TITLE.into());
    window.set_headless_heading(general::HEADLESS_RUNS.into());
    window.set_show_headless_text(general::SHOW_HEADLESS_RUNS.into());
    window.set_headless_footnote(general::HEADLESS_RUNS_FOOTNOTE.into());
    window.set_closed_heading(general::CLOSED_SESSIONS.into());
    window.set_retention_titles(strings(
        OFFERED_CLOSED_SESSION_RETENTIONS
            .iter()
            .map(|retention| retention.title()),
    ));
    window.set_transcripts_heading(general::TRANSCRIPTS.into());
    window.set_read_transcripts_text(general::READ_TRANSCRIPTS.into());
    window.set_transcript_titles(strings(
        OFFERED_TRANSCRIPT_POLL_INTERVALS
            .iter()
            .map(|interval| transcript_interval_title(*interval)),
    ));
    window.set_sample_footnote(widget::SAMPLE_FOOTNOTE.into());
    window.set_rows_title(SettingsPage::Rows.title().into());
    window.set_order_title(SettingsPage::Order.title().into());
    window.set_rows_enabled(is_drawn(SettingsPage::Rows));
    window.set_parts_heading(rows::PARTS.into());
    window.set_parts_hint(rows::PARTS_HINT.into());
    window.set_gap_text(rows::GAP.into());
    window.set_shorten_text(rows::SHORTEN.into());
    window.set_keep_column_text(rows::KEEP_DISMISS_COLUMN.into());
    window.set_restore_text(rows::RESTORE_DEFAULTS.into());
    window.set_variant_sets(ModelRc::new(VecModel::from(
        RowPart::ALL
            .iter()
            .map(|part| VariantSet {
                titles: strings(
                    part_variant_titles(*part)
                        .iter()
                        .map(|title| (*title).to_owned()),
                ),
            })
            .collect::<Vec<_>>(),
    )));
    window.set_order_enabled(is_drawn(SettingsPage::Order));
    window.set_order_heading(order::ORDER_BY.into());
    window.set_orders(ModelRc::new(VecModel::from(
        SessionOrder::ALL
            .iter()
            .map(|order| NamedLine {
                title: order_title(*order).into(),
                explanation: order_explanation(*order).into(),
            })
            .collect::<Vec<_>>(),
    )));
    window.set_blocks_heading(order::BLOCKS.into());
    window.set_blocks_hint(order::BLOCKS_HINT.into());
    window.set_blocks_note(order::BLOCKS_NOTE.into());
    window.set_show_beacon_text(waiting_beacon::SHOW_WAITING_BEACON.into());
    window.set_show_in_text(waiting_beacon::SHOW_IN.into());
    window.set_scope_titles(strings(
        WaitingBeaconScope::ALL.map(|scope| scope.title().to_owned()),
    ));
    window.set_beacon_footnote(waiting_beacon::FOOTNOTE.into());
    window.set_size_heading(waiting_beacon::SIZE_AND_POSITION.into());
    window.set_size_hint(waiting_beacon::SIZE_HINT.into());
    window.set_corner_text(waiting_beacon::CORNER.into());
    window.set_corner_titles(strings(
        [false, true].map(|right| corner_title(right).to_owned()),
    ));
    window.set_icon_heading(menu_bar::ICON.into());
    window.set_icon_footnote(menu_bar::ICON_FOOTNOTE.into());
    window.set_menu_heading(menu_bar::MENU.into());
    // Only the first sentence: the menu of the notification area neither scrolls its list nor
    // skips it with the arrow keys.
    window.set_menu_footnote(menu_bar::MENU_FOOTNOTE[0].into());
    window.set_list_sessions_text(menu_bar::LIST_SESSIONS.into());
    let beacon = SettingsPage::WaitingBeacon.title();
    window.set_beacon_title(beacon.into());
    window.set_beacon_detail(menu_bar::BEACON_DETAIL.into());
    window.set_beacon_label(widget::link_label(beacon, menu_bar::BEACON_DETAIL).into());
    window.set_beacon_enabled(is_drawn(SettingsPage::WaitingBeacon));
    label_appearance(window);
}

/// The Appearance page's words, the core's.
/// The General page's Updates group and the Diagnostics page's row.
fn label_updates_and_diagnostics(window: &SettingsWindow) {
    window.set_updates_heading(UPDATES_HEADING.into());
    window.set_version_label(VERSION_LABEL.into());
    window.set_check_now_text(CHECK_NOW.into());
    window.set_check_automatically_text(CHECK_AUTOMATICALLY.into());
    window.set_event_log_text(event_log::ROW_TITLE.into());
    window.set_event_log_footnote(event_log::ROW_FOOTNOTE.into());
}

fn label_appearance(window: &SettingsWindow) {
    window.set_theme_heading(appearance::THEME.into());
    window.set_theme_text(appearance::THEME.into());
    window.set_mode_text(appearance::MODE.into());
    window.set_mode_titles(strings(ThemeMode::ALL.map(|mode| mode.title().to_owned())));
    window.set_scale_heading(appearance::WIDGET.into());
    window.set_scale_text(appearance::SIZE.into());
    window.set_scale_titles(strings(
        offered_scales().into_iter().map(appearance::scale_title),
    ));
    window.set_edit_title(SettingsPage::Theme.title().into());
    window.set_edit_enabled(is_drawn(SettingsPage::Theme));
    window.set_kept_title(SettingsPage::Themes.title().into());
    window.set_kept_enabled(is_drawn(SettingsPage::Themes));
    window.set_themes_heading(themes::YOUR_THEMES.into());
    window.set_none_yet(themes::NONE_YET.into());
    window.set_in_use_text(themes::IN_USE.into());
    window.set_theme_edit_text(themes::EDIT.into());
    window.set_duplicate_text(themes::DUPLICATE.into());
    window.set_export_text(themes::EXPORT.into());
    window.set_delete_text(themes::DELETE.into());
    window.set_import_text(themes::IMPORT.into());
    window.set_new_theme_text(themes::NEW_THEME.into());
    window.set_folder_text(themes::SHOW_FOLDER.into());
    window.set_question_message(DELETE_MESSAGE.into());
    window.set_question_confirm(DELETE_CONFIRM.into());
    window.set_question_cancel(CANCEL.into());
}

/// The question before a theme goes to the bin, in Windows' words: Swift's names the Trash.
const DELETE_MESSAGE: &str = "Its file goes to the Recycle Bin, where it can be restored. If it is in use, the built-in theme takes over.";
const DELETE_CONFIRM: &str = "Move to Recycle Bin";
const CANCEL: &str = "Cancel";

/// The question's first line for the theme called `name`.
pub fn delete_question(name: &str) -> String {
    format!("Move “{name}” to the Recycle Bin?")
}

/// The custom theme at `index` of the Your Themes list, which lists them in the shelf's order.
pub fn kept_theme(settings: &Settings, index: i32) -> Option<&Theme> {
    settings
        .shelf
        .custom_themes()
        .nth(usize::try_from(index).ok()?)
}

/// What the resource monitor holds now, for the Resources page.
#[derive(Clone, Copy)]
pub struct ResourcesNow<'a> {
    /// The latest report, while watching is on and a row is open.
    pub report: Option<&'a ResourceReport>,
    /// Whether a reading is coming: watching is on and a row is open.
    pub is_reading: bool,
}

/// What the window shows of the app as it now is: the page, and every control as the settings
/// file says, so a write that failed puts its control back.
pub struct Shown<'a> {
    pub history: &'a SettingsHistory,
    pub settings: &'a Settings,
    /// The Rows page's list: every part in the order a person arranged them.
    pub listed: &'a [RowPart],
    /// Whether the widget is on: not hidden from the icon's menu or this window. An empty
    /// widget that is on stays away until a session comes, so this is not "on the screen".
    pub widget_on: bool,
    pub is_reading: bool,
    pub faulted_sessions: usize,
    pub resources: ResourcesNow<'a>,
    /// Whether there is a support folder to write themes into.
    pub themes_writable: bool,
    /// Why the last change to the theme was not made, or nothing.
    pub theme_problem: &'a str,
    /// The beacon slider a hand holds, and where, until it is let go.
    pub moving_beacon: Option<(i32, f32)>,
    /// What is said about the settings file: where one that did not read was moved, or nothing.
    pub settings_note: &'a str,
    /// The shortcut's recorder and how the shortcut stands.
    pub shortcuts: &'a crate::shortcut::Shortcuts,
    /// The Diagnostics page's button, which says whether the event log's window is open.
    pub event_log_button: &'static str,
    /// The running version, or nothing in a copy Velopack did not install.
    pub version: Option<&'a str>,
}

pub fn fill(window: &SettingsWindow, shown: &Shown<'_>) {
    let page = shown.history.page();
    window.set_selected(index_of(&SIDEBAR, &page.parent()));
    window.set_page_title(page.title_for(ICON_HOME).into());
    window.set_page_shown(page_shown(page));
    window.set_can_go_back(shown.history.can_go_back());
    window.set_can_go_forward(shown.history.can_go_forward());
    let settings = shown.settings;
    window.set_shows_widget(shown.widget_on);
    window.set_locks_position(settings.locks_position);
    window.set_locks_size(settings.locks_size);
    window.set_shows_headless_runs(settings.shows_headless_runs());
    window.set_shortcut_recorder_text(shown.shortcuts.recorder_text().into());
    window.set_event_log_button(shown.event_log_button.into());
    window.set_updatable(shown.version.is_some());
    window.set_version_text(shown.version.unwrap_or(DEVELOPMENT_BUILD).into());
    window.set_checks_for_updates(settings.checks_for_updates(shown.version.is_none()));
    window.set_shortcut_recording(shown.shortcuts.is_recording());
    window.set_shortcut_status(shown.shortcuts.note().into());
    window.set_shortcut_clearable(shown.shortcuts.wanted().is_some());
    window.set_retention_index(index_of(
        &OFFERED_CLOSED_SESSION_RETENTIONS,
        &settings.retention,
    ));
    let seconds = settings.transcript_poll.map(|poll| poll.as_secs_f64());
    window.set_transcript_index(index_of(&OFFERED_TRANSCRIPT_POLL_INTERVALS, &seconds));
    window.set_transcript_summary(
        transcript_reading_summary(seconds, shown.is_reading, shown.faulted_sessions).into(),
    );
    let rows = widget::rows_detail(&settings.layout);
    window.set_rows_label(widget::link_label(SettingsPage::Rows.title(), &rows).into());
    window.set_rows_detail(rows.into());
    let order = order_title(settings.order);
    window.set_order_label(widget::link_label(SettingsPage::Order.title(), order).into());
    window.set_order_detail(order.into());
    fill_rows(
        window,
        shown.listed,
        &settings.layout,
        settings.watches_resources(),
    );
    fill_resources(window, settings, shown.resources);
    fill_order(window, settings);
    fill_beacon(window, settings, shown.moving_beacon);
    fill_menu_bar(window, settings);
    fill_appearance(window, settings, shown.theme_problem);
    window.set_theme_editable(shown.themes_writable);
    window.set_theme_problem(shown.theme_problem.into());
    window.set_settings_note(shown.settings_note.into());
    window.set_settings_note_shown(breakable(shown.settings_note).into());
}

/// `text` with a place to break after every hyphen. A kept file's name holds a time and an
/// identifier, `…-2026-12-14T16-47-28Z-7039ED58-…`, and Unicode's line breaking keeps a hyphen
/// with the digit after it, so the name was one word wider than the window, and the page under it
/// grew past the window's edge. A screen reader is given the text as it is.
fn breakable(text: &str) -> String {
    text.replace('-', "-\u{200b}")
}

/// The Resources page as the settings and the latest report say, in the core's words for a PC.
/// The lines are the same whatever the state, so nothing moves when watching is switched.
fn fill_resources(window: &SettingsWindow, settings: &Settings, now: ResourcesNow<'_>) {
    let ResourcesNow { report, is_reading } = now;
    let shown = window.global::<ResourcesShown>();
    let is_on = settings.watches_resources();
    shown.set_watch_text(resources_page::WATCH_SWITCH.into());
    shown.set_watch_note(resources_page::WATCH_NOTE.into());
    shown.set_watching(is_on);
    shown.set_show_heading(resources_page::SHOW_HEADER.into());
    shown.set_menu_text(resources_page::MENU_SWITCH.into());
    shown.set_shows_in_menu(settings.shows_resources_in_menu());
    shown.set_card_text(resources_page::CARD_SWITCH.into());
    shown.set_shows_in_card(settings.shows_resources_in_card());
    shown.set_show_note(resources_page::show_note(is_on).into());
    shown.set_details_heading(menu_bar::MENU_DETAILS.into());
    shown.set_agents_text(menu_bar::AGENT_RESOURCES.into());
    shown.set_machine_text(menu_bar::machine_resources(ICON_HOME).into());
    shown.set_shows_machine(settings.shows_machine_resources_in_menu());
    let page = SettingsPage::Resources.title();
    shown.set_link_title(page.into());
    shown.set_link_detail(menu_bar::RESOURCES_DETAIL.into());
    shown.set_link_label(widget::link_label(page, menu_bar::RESOURCES_DETAIL).into());
    shown.set_machine_heading(resources_page::machine_header(ICON_HOME).into());
    shown.set_machine_note(resources_page::machine_note(ICON_HOME).into());
    // Off, every line says so whatever the report holds, as Swift's pane does.
    let lines: Vec<ResourceLine> =
        resources_page::lines(report.filter(|_| is_on), is_on, is_reading)
            .into_iter()
            .map(|line| ResourceLine {
                title: line.title.into(),
                value: line.value.into(),
            })
            .collect();
    if let Some(model) = refreshed(&shown.get_lines(), lines) {
        shown.set_lines(model);
    }
}

/// The Menu Bar page as the settings say. The lists are refreshed in place, so a switch a hand
/// holds stays through the clock's refresh each second.
fn fill_menu_bar(window: &SettingsWindow, settings: &Settings) {
    window.set_lists_sessions(settings.lists_sessions());
    if let Some(lines) = refreshed(&window.get_icon_states(), icon_state_lines(settings)) {
        window.set_icon_states(lines);
    }
    if let Some(lines) = refreshed(&window.get_menu_states(), menu_state_lines(settings)) {
        window.set_menu_states(lines);
    }
}

/// The Appearance page as the settings and the themes folder say. The theme shown is the one in
/// use, which is the built-in one when the file names a theme the folder does not hold.
fn fill_appearance(window: &SettingsWindow, settings: &Settings, problem: &str) {
    let names: Vec<SharedString> = settings
        .shelf
        .themes()
        .iter()
        .map(|theme| theme.name.as_str().into())
        .collect();
    let index = names
        .iter()
        .position(|name| name.as_str() == settings.theme.name)
        .and_then(|index| i32::try_from(index).ok())
        .unwrap_or(-1);
    if let Some(names) = refreshed(&window.get_theme_names(), names) {
        window.set_theme_names(names);
    }
    window.set_theme_index(index);
    window.set_mode_index(index_of(&ThemeMode::ALL, &settings.mode()));
    window.set_scale_index(size_index(settings));
    window.set_themes_note(appearance_note(settings, problem).into());
    let name = settings.theme.name.as_str();
    window.set_edit_detail(name.into());
    window.set_edit_label(widget::link_label(SettingsPage::Theme.title(), name).into());
    let kept = settings.shelf.custom_themes().count().to_string();
    window.set_kept_label(widget::link_label(SettingsPage::Themes.title(), &kept).into());
    window.set_kept_detail(kept.into());
    let lines: Vec<ThemeLine> = settings
        .shelf
        .custom_themes()
        .map(|theme| ThemeLine {
            name: theme.name.as_str().into(),
            in_use: theme.name == settings.theme.name,
        })
        .collect();
    if let Some(lines) = refreshed(&window.get_theme_lines(), lines) {
        window.set_theme_lines(lines);
    }
    window.set_kept_note(kept_note(problem).into());
}

/// The note under the Your Themes list: why the last change was refused, or where themes are,
/// as Swift's `themeProblem ?? themeFolderNote`.
pub fn kept_note(problem: &str) -> &str {
    if problem.is_empty() {
        FOLDER_NOTE
    } else {
        problem
    }
}

/// The Waiting Beacon page as the settings and the theme in use say. The theme's numbers are held
/// to their ranges, as the beacon draws them.
fn fill_beacon(window: &SettingsWindow, settings: &Settings, moving: Option<(i32, f32)>) {
    window.set_shows_beacon(settings.beacon.is_some());
    window.set_scope_index(index_of(
        &WaitingBeaconScope::ALL,
        &settings
            .beacon
            .unwrap_or(WaitingBeaconScope::FullScreenOnly),
    ));
    let dot = settings.theme.timing.clamped().dot;
    window.set_corner_index(i32::from(dot.is_on_the_right()));
    if let Some(model) = refreshed(&window.get_beacon_fields(), beacon_fields(&dot, moving)) {
        window.set_beacon_fields(model);
    }
}

/// Each of the theme's beacon numbers, as the page shows it; the slider still held, at `moving`,
/// where the hand has it — the clock's refresh would otherwise pull it back under the pointer.
#[expect(
    clippy::cast_possible_truncation,
    reason = "a slider's number, a few dozen points, in the window's float"
)]
fn beacon_fields(dot: &DotTiming, moving: Option<(i32, f32)>) -> Vec<BeaconField> {
    DotTiming::fields()
        .iter()
        .enumerate()
        .map(|(index, field)| {
            let held = moving
                .filter(|(at, _)| usize::try_from(*at).ok() == Some(index))
                .map(|(_, value)| value);
            BeaconField {
                title: field.title.into(),
                value: held.unwrap_or((field.get)(dot) as f32),
                minimum: *field.range.start() as f32,
                maximum: *field.range.end() as f32,
                text: held
                    .map_or_else(
                        || field.unit.text((field.get)(dot)),
                        |value| moving_text(field, value),
                    )
                    .into(),
            }
        })
        .collect()
}

/// The Order page's controls as the settings say: the chosen order, the blocks in their order,
/// the footnote for the order and the theme's step, and how long a row of the made-up list takes
/// to slide.
fn fill_order(window: &SettingsWindow, settings: &Settings) {
    let timing = &settings.theme.timing.widget;
    window.set_chosen_order(index_of(&SessionOrder::ALL, &settings.order));
    window.set_order_caption(order::caption(settings.order, timing.order_example_step).into());
    window.set_move_time(milliseconds(timing.row_move_seconds));
    if let Some(model) = refreshed(&window.get_blocks(), block_lines(&settings.blocks)) {
        window.set_blocks(model);
    }
}

fn block_lines(blocks: &[SessionBlock]) -> Vec<NamedLine> {
    blocks
        .iter()
        .map(|block| NamedLine {
            title: block_title(*block).into(),
            explanation: block_explanation(*block).into(),
        })
        .collect()
}

/// A theme's seconds in milliseconds, as the window takes a duration.
fn milliseconds(seconds: f64) -> i64 {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "a theme's row move, a second or so, in milliseconds"
    )]
    let milliseconds = (seconds.max(0.0) * 1000.0).round() as i64;
    milliseconds
}

/// What choosing the order at `index` of the page's list writes.
pub fn order_write(index: i32) -> Option<SettingWrite> {
    let order = *SessionOrder::ALL.get(usize::try_from(index).ok()?)?;
    Some(set_session_order(order))
}

/// What dragging the block at `from` to `to` writes: the blocks in their new order. None while
/// the order is not "By blocks", whose list is off then, or when the block lands where it was.
pub fn block_move_write(settings: &Settings, from: usize, to: usize) -> Option<SettingWrite> {
    if settings.order != SessionOrder::Blocks {
        return None;
    }
    let moved = moving(&settings.blocks, from, to).filter(|moved| *moved != settings.blocks)?;
    Some(set_session_block_order(&moved))
}

/// What the Order page's Restore Defaults writes.
pub fn restore_order_writes() -> [SettingWrite; 2] {
    restore_order_defaults()
}

/// Whether the made-up list plays: while the window is on the screen with the Order page open,
/// and only for an order whose rows move by themselves. The page cannot be watched to see a
/// timer stop, so this is the rule the timer follows.
pub fn demo_plays(window_visible: bool, page: SettingsPage, order: SessionOrder) -> bool {
    window_visible && page == SettingsPage::Order && OrderDemo::plays(order)
}

/// Where each of `fixed` stands among `ordered`, top first: the made-up list keeps its rows in
/// one order and moves each to its place, so that a move slides. A row not in `ordered` stands
/// past the end.
pub fn places(fixed: &[&str], ordered: &[&str]) -> Vec<i32> {
    fixed
        .iter()
        .map(|id| {
            let place = ordered
                .iter()
                .position(|other| other == id)
                .unwrap_or(ordered.len());
            i32::try_from(place).unwrap_or(i32::MAX)
        })
        .collect()
}

fn fill_rows(
    window: &SettingsWindow,
    listed: &[RowPart],
    layout: &RowLayout,
    watches_resources: bool,
) {
    let lines = part_lines(listed, layout, watches_resources);
    if let Some(model) = refreshed(&window.get_parts(), lines) {
        window.set_parts(model);
    }
    if let Some(model) = refreshed(&window.get_kinds(), kind_lines(layout)) {
        window.set_kinds(model);
    }
    window.set_counters_title(counter_kinds_title(layout.counter_kinds()).into());
    let shortenable = rows::shortenable_parts(layout);
    let titles = shortenable
        .iter()
        .map(|part| SharedString::from(part_settings_name(*part)))
        .collect();
    if let Some(model) = refreshed(&window.get_shorten_titles(), titles) {
        window.set_shorten_titles(model);
    }
    window.set_shorten_index(match layout.flexible() {
        Some(part) => index_of(&shortenable, &part),
        None => -1,
    });
    window.set_keeps_column(layout.reserves_dismiss_column());
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use agent_watch_core::widget_settings::ClosedSessionRetention;

    use super::*;

    #[test]
    fn each_switch_writes_its_own_key() {
        let keys: Vec<&str> = (0..11)
            .filter_map(Switch::from_index)
            .map(|switch| switch.write(true).key)
            .collect();
        assert_eq!(
            keys,
            [
                key::SHOWS_WIDGET,
                key::LOCKS_POSITION,
                key::LOCKS_SIZE,
                key::SHOWS_HEADLESS_RUNS,
                key::SHOWS_FULL_SCREEN_DOT,
                key::LISTS_SESSIONS_IN_MENU,
                key::CHECKS_FOR_UPDATES_ON_LAUNCH,
                key::RESOURCES_ENABLED,
                key::RESOURCES_IN_MENU,
                key::RESOURCES_IN_CARD,
                key::SHOWS_MACHINE_RESOURCES_IN_MENU
            ]
        );
        assert_eq!(Switch::from_index(11), None);
        assert_eq!(Switch::LocksSize.write(false).value, JsonValue::Bool(false));
    }

    #[test]
    fn a_choice_writes_the_offered_value_and_nothing_out_of_range() {
        assert_eq!(
            retention_write(2).map(|write| write.value),
            Some(JsonValue::Number(0.0))
        );
        assert_eq!(
            transcript_write(3).map(|write| write.value),
            Some(JsonValue::Number(0.0))
        );
        assert_eq!(
            transcript_write(0).map(|write| write.value),
            Some(JsonValue::Number(3.0))
        );
        assert_eq!(retention_write(-1), None);
        assert_eq!(transcript_write(4), None);
    }

    #[test]
    fn reset_size_returns_the_width_of_a_fresh_widget_and_follows_the_sessions() {
        let settings = Settings::from_values_for_test(
            reset_size_writes()
                .into_iter()
                .map(|write| (write.key.to_owned(), write.value))
                .collect(),
        );
        let (size, follows) = settings.widget_size(settings.style());
        assert!((size.width - crate::style::STANDARD_WIDTH).abs() < f64::EPSILON);
        assert!(follows);
    }

    #[test]
    fn a_kept_file_s_long_name_can_break_after_its_hyphens() {
        assert_eq!(
            breakable("kept as settings.json.unreadable-2026-12-14T16"),
            "kept as settings.json.unreadable-\u{200b}2026-\u{200b}12-\u{200b}14T16"
        );
        assert_eq!(breakable("no hyphen"), "no hyphen");
    }

    #[test]
    fn only_a_drawn_page_is_opened_from_the_sidebar() {
        assert_eq!(page_at(0), Some(SettingsPage::General));
        assert_eq!(page_at(1), Some(SettingsPage::Tooling));
        assert_eq!(page_at(2), Some(SettingsPage::GitProtection));
        assert_eq!(page_at(3), Some(SettingsPage::WorktreeDisk));
        assert_eq!(page_at(4), Some(SettingsPage::Appearance));
        assert_eq!(page_at(7), Some(SettingsPage::Widget));
        assert_eq!(page_at(8), Some(SettingsPage::Resources));
        assert_eq!(page_at(9), Some(SettingsPage::Diagnostics));
        assert_eq!(page_at(10), None);
        assert_eq!(page_at(-1), None);
        assert_eq!(page_at(99), None);
    }

    #[test]
    fn the_widget_pages_links_open_rows_and_order_and_the_page_shows_on_the_right() {
        assert_eq!(link_target(0), Some(SettingsPage::Rows));
        assert_eq!(link_target(1), Some(SettingsPage::Order));
        assert_eq!(link_target(2), Some(SettingsPage::WaitingBeacon));
        // Edit Theme and Your Themes are not drawn yet: their links are greyed, and a choice of
        // one is not walked to.
        assert_eq!(link_target(3), Some(SettingsPage::Theme));
        assert_eq!(link_target(4), Some(SettingsPage::Themes));
        assert!(!is_drawn(SettingsPage::Theme) && is_drawn(SettingsPage::Themes));
        assert_eq!(link_target(5), Some(SettingsPage::Resources));
        assert_eq!(link_target(6), None);
        assert_eq!(page_shown(SettingsPage::General), 0);
        assert_eq!(page_shown(SettingsPage::Widget), 1);
        assert!(is_drawn(SettingsPage::Rows));
        assert_eq!(page_shown(SettingsPage::Rows), 2);
        assert!(is_drawn(SettingsPage::Order));
        assert!(is_drawn(SettingsPage::WaitingBeacon));
        assert_eq!(page_shown(SettingsPage::WaitingBeacon), 4);
        assert_eq!(page_shown(SettingsPage::Order), 3);
        assert!(is_drawn(SettingsPage::MenuBar));
        assert_eq!(page_shown(SettingsPage::MenuBar), 5);
        assert!(is_drawn(SettingsPage::Appearance));
        assert_eq!(page_shown(SettingsPage::Appearance), 6);
        assert_eq!(page_shown(SettingsPage::Themes), 7);
    }

    /// The Your Themes list is the themes of the folder in the shelf's order, the built-in one
    /// left out; its note is the folder's until a change is refused; the question names the
    /// theme and the Recycle Bin.
    #[test]
    fn the_your_themes_page_lists_the_folders_themes_and_asks_before_a_delete() {
        let mut settings = Settings::standard();
        settings.shelf = agent_watch_core::theme_store::ThemeShelf::load([
            ("b.json", br#"{"name": "Night"}"#.as_slice()),
            ("a.json", br#"{"name": "Mine"}"#.as_slice()),
        ]);
        let names: Vec<_> = (0..3)
            .map(|index| kept_theme(&settings, index).map(|theme| theme.name.as_str()))
            .collect();
        assert_eq!(names, [Some("Mine"), Some("Night"), None]);
        assert_eq!(kept_theme(&settings, -1), None);
        assert_eq!(kept_note(""), FOLDER_NOTE);
        assert_eq!(kept_note("No."), "No.");
        assert_eq!(delete_question("Mine"), "Move “Mine” to the Recycle Bin?");
    }

    /// The Appearance page writes the theme chosen by its name and the mode by its word, and
    /// nothing for a place out of the lists; the pages that show themes are the ones that read
    /// their folder again.
    #[test]
    fn the_appearance_page_writes_the_theme_and_the_mode() {
        let fresh = Settings::standard();
        let write = theme_write(&fresh, 0).expect("the built-in theme is on offer");
        assert_eq!(write.key, theme_store::key::THEME);
        assert_eq!(write.value, JsonValue::String(Theme::standard().name));
        assert_eq!(theme_write(&fresh, 1), None);
        assert_eq!(theme_write(&fresh, -1), None);
        let dark = mode_write(2).expect("Dark is a mode");
        assert_eq!(
            (dark.key, dark.value),
            (theme_store::key::MODE, JsonValue::String("dark".to_owned()))
        );
        assert_eq!(mode_write(3), None);
        assert!(shows_themes(SettingsPage::Appearance));
        assert!(shows_themes(SettingsPage::Theme));
        assert!(shows_themes(SettingsPage::WaitingBeacon));
        assert!(!shows_themes(SettingsPage::Widget));
    }

    /// The size list holds every size on offer in whole percents, stands at the size in force,
    /// and writes the size chosen, nothing for the one in force or for a place off the list.
    #[test]
    fn the_appearance_page_writes_the_widgets_size() {
        let fresh = Settings::standard();
        let offered = offered_scales();
        assert_eq!(appearance::scale_title(offered[0]), "50%");
        let standard = size_index(&fresh);
        assert_eq!(
            usize::try_from(standard).ok(),
            offered.iter().position(|s| (*s - 1.0).abs() < f64::EPSILON)
        );
        assert_eq!(scale_write(&fresh, standard), None, "the size in force");
        let last = i32::try_from(offered.len() - 1).unwrap();
        let write = scale_write(&fresh, last).expect("200% is on offer");
        assert_eq!(
            (write.key, write.value),
            (key::SCALE, JsonValue::Number(2.0))
        );
        assert_eq!(scale_write(&fresh, last + 1), None);
        let larger = Settings::from_values_for_test(
            [(key::SCALE.to_owned(), JsonValue::Number(1.5))].into(),
        );
        assert_eq!(
            usize::try_from(size_index(&larger)).ok(),
            offered.iter().position(|s| (*s - 1.5).abs() < f64::EPSILON)
        );
    }

    /// The note under the themes: what a theme is, else the files that are not themes, each by
    /// name and in words, else the last refusal, which comes first.
    #[test]
    fn the_appearance_note_names_the_files_that_are_not_themes() {
        let fresh = Settings::standard();
        assert_eq!(appearance_note(&fresh, ""), themes_note(None, &[]));
        assert_eq!(appearance_note(&fresh, "No."), "No.");
    }

    /// The Menu Bar page's switches stand as the file says and write the core's lists: the
    /// icon's last state is greyed and writes nothing, and the menu's switches grey while the menu
    /// lists no sessions.
    #[test]
    fn the_menu_bar_page_writes_the_icons_and_the_menus_states() {
        let fresh = Settings::standard();
        let icon = icon_state_lines(&fresh);
        assert_eq!(
            icon.iter()
                .map(|line| line.name.as_str())
                .collect::<Vec<_>>(),
            ["Needs You", "Working", "Done", "Idle"]
        );
        assert!(icon.iter().all(|line| line.on && line.enabled));
        let menu = menu_state_lines(&fresh);
        assert_eq!(
            menu.iter().map(|line| line.on).collect::<Vec<_>>(),
            [true, false, true, false]
        );
        assert!(menu.iter().all(|line| line.enabled));

        let write = icon_state_write(&fresh, 1, false).expect("three states stay");
        assert_eq!(write.key, key::MENU_BAR_ICON_ATTENTIONS);
        assert_eq!(
            write.value,
            JsonValue::Array(
                ["needsPerson", "done", "quiet"]
                    .map(|word| JsonValue::String(word.to_owned()))
                    .to_vec()
            )
        );
        assert_eq!(icon_state_write(&fresh, 4, false), None);
        assert_eq!(icon_state_write(&fresh, -1, false), None);

        let mut values = BTreeMap::new();
        values.insert(
            key::MENU_BAR_ICON_ATTENTIONS.to_owned(),
            JsonValue::Array(vec![JsonValue::String("working".to_owned())]),
        );
        values.insert(
            key::LISTS_SESSIONS_IN_MENU.to_owned(),
            JsonValue::Bool(false),
        );
        let one = Settings::from_values_for_test(values);
        let icon = icon_state_lines(&one);
        assert_eq!(
            icon.iter()
                .map(|line| (line.on, line.enabled))
                .collect::<Vec<_>>(),
            [(false, true), (true, false), (false, true), (false, true)]
        );
        assert_eq!(icon_state_write(&one, 1, false), None);
        assert!(menu_state_lines(&one).iter().all(|line| !line.enabled));

        let listed = menu_state_write(&fresh, 3, true).expect("Idle is a state");
        assert_eq!(listed.key, key::MENU_SESSION_ATTENTIONS);
        assert_eq!(
            listed.value,
            JsonValue::Array(
                ["needsPerson", "done", "quiet"]
                    .map(|word| JsonValue::String(word.to_owned()))
                    .to_vec()
            )
        );
        assert_eq!(menu_state_write(&fresh, 4, true), None);
    }

    #[test]
    fn the_rows_list_has_a_line_for_every_part_and_the_last_part_stays() {
        let layout = RowLayout::new(&[RowPart::Name, RowPart::Gap]);
        let listed = agent_watch_core::settings_window::listed_parts(&layout);
        let lines = part_lines(&listed, &layout, false);
        assert_eq!(lines.len(), RowPart::ALL.len());
        let name = &lines[0];
        assert_eq!(name.name, "Name");
        assert!(name.shown && !name.switchable);
        assert_eq!(name.note, "stays: a row has to draw something");
        assert!(lines[1].gap);
        let resources = lines
            .iter()
            .find(|line| line.name == part_settings_name(RowPart::Resources))
            .expect("the resources part");
        assert_eq!(resources.note, "off: turn on watching in Resources");
        assert_eq!(
            edited_layout(
                RowsEdit::Switch {
                    line: 0,
                    is_on: false
                },
                &listed,
                &layout
            ),
            None
        );
        assert_eq!(
            edited_layout(
                RowsEdit::Switch {
                    line: 1,
                    is_on: false
                },
                &listed,
                &layout
            ),
            None,
            "the gap has no switch"
        );
    }

    #[test]
    fn the_beacon_page_writes_its_switch_and_where_it_shows() {
        let write = Switch::from_index(4)
            .expect("the beacon's switch")
            .write(true);
        assert_eq!(write.key, key::SHOWS_FULL_SCREEN_DOT);
        assert_eq!(
            scope_write(1).map(|write| write.value),
            Some(JsonValue::string("allModes"))
        );
        assert_eq!(scope_write(2), None);
        let fields = beacon_fields(&DotTiming::default(), None);
        let texts: Vec<&str> = fields.iter().map(|field| field.text.as_str()).collect();
        assert_eq!(texts, ["24 pt", "28 pt"]);
        // A slider still held stays where the hand has it, said as it will be written.
        let held = beacon_fields(&DotTiming::default(), Some((1, 40.4)));
        assert!((held[1].value - 40.4).abs() < f32::EPSILON);
        assert_eq!(held[1].text.as_str(), "40 pt");
        assert_eq!(held[0].text.as_str(), "24 pt");
    }

    #[test]
    fn the_beacon_page_changes_the_theme_in_whole_points_and_named_corners() {
        let mut theme = Theme::standard();
        (corner_change(0).expect("left"))(&mut theme);
        assert!(!theme.timing.dot.is_on_the_right());
        (corner_change(1).expect("right"))(&mut theme);
        assert!(theme.timing.dot.is_on_the_right());
        assert!(corner_change(2).is_none());

        (beacon_number_change(0, 29.6).expect("the ring"))(&mut theme);
        (beacon_number_change(1, 12.2).expect("the distance"))(&mut theme);
        assert!((theme.timing.dot.ring_diameter - 30.0).abs() < f64::EPSILON);
        assert!((theme.timing.dot.inset - 12.0).abs() < f64::EPSILON);
        assert!(beacon_number_change(2, 1.0).is_none());
        assert!(beacon_number_change(-1, 1.0).is_none());
    }

    #[test]
    fn a_theme_problem_is_said_in_words() {
        assert_eq!(
            theme_problem_text(&EditError::FileName(r"..\x.json".to_owned())),
            "Windows cannot keep this theme in a file called “..\\x.json”."
        );
        assert_eq!(
            theme_problem_text(&EditError::Problem(
                agent_watch_core::theme_store::ThemeProblem::BuiltIn
            )),
            "The built-in theme cannot be changed; edit a copy of it."
        );
    }

    #[test]
    fn a_settings_file_moved_aside_is_said_by_its_name() {
        assert_eq!(
            kept_aside_text("settings.json.unreadable-2026-12-13T09-30-00Z-0A"),
            "The settings file could not be read, so Agent Watch kept it as \
             “settings.json.unreadable-2026-12-13T09-30-00Z-0A” and started a new one."
        );
    }

    #[test]
    fn the_made_up_list_plays_only_on_the_order_page_for_an_order_that_moves() {
        assert!(demo_plays(
            true,
            SettingsPage::Order,
            SessionOrder::RecentActivity
        ));
        assert!(demo_plays(
            true,
            SettingsPage::Order,
            SessionOrder::Attention
        ));
        assert!(!demo_plays(
            true,
            SettingsPage::Order,
            SessionOrder::Arrival
        ));
        assert!(!demo_plays(true, SettingsPage::Order, SessionOrder::Blocks));
        assert!(!demo_plays(
            false,
            SettingsPage::Order,
            SessionOrder::RecentActivity
        ));
        assert!(!demo_plays(
            true,
            SettingsPage::Rows,
            SessionOrder::RecentActivity
        ));
    }

    #[test]
    fn each_row_of_the_made_up_list_slides_to_its_place() {
        assert_eq!(places(&["a", "b", "c"], &["c", "a", "b"]), [1, 2, 0]);
        assert_eq!(places(&["a", "b"], &["b"]), [1, 0]);
    }

    #[test]
    fn a_block_moves_only_while_the_order_is_by_blocks() {
        let mut settings = Settings::standard();
        settings.order = SessionOrder::Attention;
        assert_eq!(block_move_write(&settings, 0, 3), None, "the list is off");
        settings.order = SessionOrder::Blocks;
        let write = block_move_write(&settings, 0, 3).expect("moved");
        assert_eq!(write.key, key::SESSION_BLOCK_ORDER);
        assert_eq!(
            block_move_write(&settings, 1, 1),
            None,
            "landed where it was"
        );
        assert_eq!(
            order_write(3).map(|write| write.key),
            Some(key::SESSION_ORDER)
        );
        assert_eq!(order_write(4), None);
    }

    #[test]
    fn a_dragged_line_moves_the_list_and_a_part_shown_moves_the_row() {
        let layout = RowLayout::new(&[RowPart::Lamp, RowPart::Name, RowPart::Timer, RowPart::Gap]);
        let listed = agent_watch_core::settings_window::listed_parts(&layout);
        let (listed, layout) = moved_rows(&listed, &layout, 0, 2).expect("moved down");
        assert_eq!(
            layout.parts(),
            [RowPart::Name, RowPart::Timer, RowPart::Lamp, RowPart::Gap]
        );
        let branch = listed
            .iter()
            .position(|part| *part == RowPart::Branch)
            .expect("listed");
        let (listed, moved) = moved_rows(&listed, &layout, branch, 0).expect("moved up");
        assert_eq!(listed.first(), Some(&RowPart::Branch));
        assert_eq!(
            moved.parts(),
            layout.parts(),
            "a part switched off moves no row"
        );
        assert_eq!(moved_rows(&listed, &layout, 3, 3), None);
        assert_eq!(moved_rows(&listed, &layout, 99, 0), None);
    }

    #[test]
    fn a_rows_edit_changes_its_own_field_and_nothing_out_of_range() {
        let layout = RowLayout::standard();
        let listed = agent_watch_core::settings_window::listed_parts(&layout);
        let at = |part: RowPart| {
            listed
                .iter()
                .position(|listed| *listed == part)
                .expect("listed")
        };
        let branch_on = edited_layout(
            RowsEdit::Switch {
                line: at(RowPart::Branch),
                is_on: true,
            },
            &listed,
            &layout,
        )
        .expect("switched");
        assert!(branch_on.shows(RowPart::Branch));
        let context = edited_layout(
            RowsEdit::Variant {
                line: at(RowPart::Context),
                variant: 2,
            },
            &listed,
            &layout,
        )
        .expect("chosen");
        assert_eq!(variant_index(RowPart::Context, &context), 2);
        assert_eq!(
            edited_layout(
                RowsEdit::Variant {
                    line: at(RowPart::Context),
                    variant: 3
                },
                &listed,
                &layout
            ),
            None
        );
        let fewer = edited_layout(
            RowsEdit::Count {
                kind: 0,
                is_counted: false,
            },
            &listed,
            &layout,
        )
        .expect("counted");
        assert_eq!(fewer.counter_kinds().len(), ActivityKind::ALL.len() - 1);
        assert_eq!(
            edited_layout(
                RowsEdit::Count {
                    kind: 99,
                    is_counted: false
                },
                &listed,
                &layout
            ),
            None
        );
        assert_eq!(edited_layout(RowsEdit::Shorten(9), &listed, &layout), None);
        let kept = edited_layout(RowsEdit::KeepColumn(true), &listed, &layout).expect("kept");
        assert!(kept.reserves_dismiss_column());
        assert_eq!(
            kind_lines(&fewer)
                .iter()
                .filter(|kind| kind.counted)
                .count(),
            6
        );
    }

    #[test]
    fn a_value_written_by_hand_is_not_among_the_offered_ones() {
        let offered = Settings::from_values_for_test(BTreeMap::from([(
            key::CLOSED_SESSION_RETENTION.to_owned(),
            JsonValue::Number(600.0),
        )]));
        assert_eq!(
            index_of(&OFFERED_CLOSED_SESSION_RETENTIONS, &offered.retention),
            1
        );
        assert_eq!(
            index_of(
                &OFFERED_CLOSED_SESSION_RETENTIONS,
                &ClosedSessionRetention::After(300.0)
            ),
            -1
        );
    }
}
