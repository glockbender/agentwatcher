//! The settings window's pages, the order of its sidebar and the walk back and forward between
//! them, as Swift's `SettingsPage` and the history of `SettingsModel` hold them; and the words of
//! the General page that are said beside a switch rather than being a setting's own title.
//!
//! What each page shows and writes is its own module's (`widget_settings`, `settings_window`,
//! `tooling_page` and the rest). How the window is drawn, and that it keeps its page and history
//! while closed, are the shell's.

/// A page of the settings window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SettingsPage {
    Widget,
    Rows,
    Order,
    Appearance,
    Theme,
    Timing,
    Themes,
    MenuBar,
    WaitingBeacon,
    Resources,
    General,
    Tooling,
    GitProtection,
    WorktreeDisk,
    Diagnostics,
}

/// Where the app's icon lives, which names the page of its settings: the menu bar, or the
/// notification area at the end of the taskbar, the tray. The shell says which; the core names no
/// system. The owner chose `Tray Icon` for the tray (`docs/windows-plan.md`, «Решения владельца
/// от 14 декабря 2026»).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IconHome {
    MenuBar,
    Tray,
}

impl IconHome {
    /// What the machine is called where its icon lives: "Mac" in the menu bar, as Swift's menu
    /// names it, and "PC" in the tray.
    pub const fn machine_name(self) -> &'static str {
        match self {
            Self::MenuBar => "Mac",
            Self::Tray => "PC",
        }
    }
}

/// The sidebar, top to bottom: the order the owner chose, with Diagnostics, which they did not
/// place, last. A page missing here is reached from the page it belongs under.
pub const SIDEBAR: [SettingsPage; 10] = [
    SettingsPage::General,
    SettingsPage::Tooling,
    SettingsPage::GitProtection,
    SettingsPage::WorktreeDisk,
    SettingsPage::Appearance,
    SettingsPage::MenuBar,
    SettingsPage::WaitingBeacon,
    SettingsPage::Widget,
    SettingsPage::Resources,
    SettingsPage::Diagnostics,
];

impl SettingsPage {
    /// The sidebar entry a page sits under; a sub-page highlights its parent.
    #[must_use]
    pub const fn parent(self) -> Self {
        match self {
            Self::Rows | Self::Order => Self::Widget,
            Self::Theme | Self::Timing | Self::Themes => Self::Appearance,
            page => page,
        }
    }

    /// The page's title where the icon lives in the menu bar, as Swift's page says it.
    pub const fn title(self) -> &'static str {
        self.title_for(IconHome::MenuBar)
    }

    /// The page's title where the icon lives in `home`: only the icon's own page changes.
    pub const fn title_for(self, home: IconHome) -> &'static str {
        match self {
            Self::MenuBar if matches!(home, IconHome::Tray) => "Tray Icon",
            Self::Widget => "Widget",
            Self::Rows => "Rows",
            Self::Order => "Order",
            Self::Appearance => "Appearance",
            Self::Theme => "Edit Theme",
            Self::Timing => "Timing",
            Self::Themes => "Your Themes",
            Self::MenuBar => "Menu Bar",
            Self::WaitingBeacon => "Waiting Beacon",
            Self::Resources => "Resources",
            Self::General => "General",
            Self::Tooling => "Tooling",
            Self::GitProtection => "Git Protection",
            Self::WorktreeDisk => "Working Copies",
            Self::Diagnostics => "Diagnostics",
        }
    }
}

/// Where the window is and where back and forward lead, walked as System Settings walks them: in
/// the order the pages were opened, with a new page dropping whatever was ahead.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SettingsHistory {
    page: SettingsPage,
    back: Vec<SettingsPage>,
    forward: Vec<SettingsPage>,
}

impl Default for SettingsHistory {
    fn default() -> Self {
        Self::new()
    }
}

impl SettingsHistory {
    /// A fresh window: on the sidebar's top entry, with nowhere to go but where the person sends
    /// it.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            page: SIDEBAR[0],
            back: Vec::new(),
            forward: Vec::new(),
        }
    }

    /// A window that was at `page`, with `back` behind it and `forward` ahead, each walked from
    /// its end: a shell that keeps the history itself hands it back this way.
    #[must_use]
    pub const fn resumed(
        page: SettingsPage,
        back: Vec<SettingsPage>,
        forward: Vec<SettingsPage>,
    ) -> Self {
        Self {
            page,
            back,
            forward,
        }
    }

    /// The pages back leads to, the nearest last.
    pub fn back_pages(&self) -> &[SettingsPage] {
        &self.back
    }

    /// The pages forward leads to, the nearest last.
    pub fn forward_pages(&self) -> &[SettingsPage] {
        &self.forward
    }

    pub const fn page(&self) -> SettingsPage {
        self.page
    }

    pub const fn can_go_back(&self) -> bool {
        !self.back.is_empty()
    }

    pub const fn can_go_forward(&self) -> bool {
        !self.forward.is_empty()
    }

    /// Opens `page`. The page already shown is not a step: back must not lead to the same page.
    pub fn go(&mut self, page: SettingsPage) {
        if page == self.page {
            return;
        }
        self.back.push(self.page);
        self.forward.clear();
        self.page = page;
    }

    /// Back one page; nothing when there is nothing behind.
    pub fn go_back(&mut self) {
        if let Some(previous) = self.back.pop() {
            self.forward.push(self.page);
            self.page = previous;
        }
    }

    /// Forward one page; nothing when there is nothing ahead.
    pub fn go_forward(&mut self) {
        if let Some(next) = self.forward.pop() {
            self.back.push(self.page);
            self.page = next;
        }
    }
}

/// The words of the General page that are not a setting's title.
pub mod general {
    /// The icon's menu says it too.
    pub const START_AT_LOGIN: &str = "Start at Login";
    pub const WIDGET: &str = "Widget";
    pub const SHOW_WIDGET: &str = "Show widget";
    pub const LOCK_POSITION: &str = "Lock position";
    pub const LOCK_POSITION_HELP: &str = "Stops an accidental drag from moving the widget";
    pub const LOCK_SIZE: &str = "Lock size";
    pub const LOCK_SIZE_HELP: &str = "Stops an accidental drag on an edge from resizing the widget";
    pub const RESET_POSITION: &str = "Reset Position";
    pub const RESET_SIZE: &str = "Reset Size";
    /// Over every page while the settings file takes no changes.
    pub const NOT_SAVED: &str =
        "The settings file cannot be opened or written, so changes are not kept.";
    /// Over every page once a settings file that did not read was kept as `name` beside the new one:
    /// kept in silence, it is a person's settings reset for no reason.
    pub fn kept_aside(name: &str) -> String {
        format!(
            "The settings file could not be read, so Agent Watch kept it as “{name}” and started a new one."
        )
    }
    pub const HEADLESS_RUNS: &str = "Headless runs";
    pub const SHOW_HEADLESS_RUNS: &str = "Show headless runs";
    /// What a headless run is, and what showing one gives: a click on it offers to end it.
    pub const HEADLESS_RUNS_FOOTNOTE: &str = "claude -p, Agent SDK runs and codex exec: a program starts them, and they have no window. Shown, a click on one offers to end it.";
    pub const CLOSED_SESSIONS: &str = "Closed sessions";
    pub const TRANSCRIPTS: &str = "Transcripts";
    pub const READ_TRANSCRIPTS: &str = "Read transcripts";
    pub const UPDATES: &str = "Updates";
    pub const VERSION: &str = "Version";
    /// Beside `VERSION` in a copy no update reaches.
    pub const DEVELOPMENT_BUILD: &str = "Development build";
    pub const CHECK_NOW: &str = "Check Now";
    pub const CHECK_AUTOMATICALLY: &str = "Check for updates automatically";
}

/// The Rows page: the list of parts, the part that gives way and the × column.
pub mod rows {
    use crate::settings_window::{part_appears_when, part_settings_name};
    use crate::widget_row::{RowLayout, RowPart};

    pub const PARTS: &str = "Parts";
    pub const PARTS_HINT: &str =
        "Drag a row to reorder. Hover a part to read more about when it appears.";
    /// The gap's line in the list, where the other parts have a switch.
    pub const GAP: &str = "Gap — parts below it sit at the right end";
    pub const SHORTEN: &str = "When the widget is narrow, shorten";
    pub const KEEP_DISMISS_COLUMN: &str = "Keep the × column on every row";
    pub const RESTORE_DEFAULTS: &str = "Restore Defaults";

    /// What hovering a part's switch says: its name, and when it appears.
    pub fn part_help(part: RowPart) -> String {
        format!("{}: {}", part_settings_name(part), part_appears_when(part))
    }

    /// The parts the row may shorten when the widget is narrow, in the row's order: the ones
    /// it shows that have text to give up.
    pub fn shortenable_parts(layout: &RowLayout) -> Vec<RowPart> {
        layout
            .parts()
            .iter()
            .copied()
            .filter(|part| part.can_give_way())
            .collect()
    }
}

/// The Order page's words beside the core's names of the orders and the blocks.
pub mod order {
    use crate::ordering::SessionOrder;

    pub const ORDER_BY: &str = "Order rows by";
    pub const BLOCKS: &str = "Blocks";
    pub const BLOCKS_HINT: &str = "Used by “By blocks”. Drag a row to reorder.";
    pub const BLOCKS_NOTE: &str =
        "Every block is always there, so no session drops out of the widget.";
    pub const RESTORE_DEFAULTS: &str = "Restore Defaults";
    const HELD: &str = "Rows hold their places while the pointer is over the widget.";

    /// What the footnote under the made-up list says for `order`, which plays one change every
    /// `step_seconds`: whole seconds, the fraction dropped, as Swift's `Int(stepInterval)` says it.
    pub fn caption(order: SessionOrder, step_seconds: f64) -> String {
        match order {
            SessionOrder::Arrival => {
                format!("A made-up list. A session keeps its place until it closes. {HELD}")
            }
            SessionOrder::RecentActivity | SessionOrder::Attention => {
                format!(
                    "A made-up list, one change every {} seconds. {HELD}",
                    whole_seconds(step_seconds)
                )
            }
            SessionOrder::Blocks => {
                format!("A made-up list, grouped by the blocks below. {HELD}")
            }
        }
    }

    /// `seconds` with the fraction dropped; a theme keeps the step between 1 and 6 seconds.
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a step of 1 to 6 seconds, the fraction dropped as Swift's Int() drops it"
    )]
    fn whole_seconds(seconds: f64) -> u32 {
        seconds.max(0.0).trunc() as u32
    }
}

/// The Waiting Beacon page: whether and where the beacon shows, and its size and place, which
/// the theme keeps. The scopes' names are `WaitingBeaconScope::title`, the corners'
/// `theme_editor::corner_title`, the fields' `DotTiming::fields`.
pub mod waiting_beacon {
    pub const SHOW_WAITING_BEACON: &str = "Show waiting beacon";
    pub const SHOW_IN: &str = "Show in";
    pub const FOOTNOTE: &str =
        "The orange ring appears when chats need a reply. Click it to open those chats.";
    pub const SIZE_AND_POSITION: &str = "Size and position";
    pub const SIZE_HINT: &str = "Saved with the current theme.";
    pub const CORNER: &str = "Corner";
}

/// The Appearance page: the theme and its mode, links to the pages that edit and keep themes,
/// the buttons that bring one in, send one out or start one, and the widget's size. The modes'
/// names are `ThemeMode::title`, the note under the themes `theme_editor::themes_note`, the
/// links' titles `SettingsPage::Theme` and `SettingsPage::Themes`.
pub mod appearance {
    pub const THEME: &str = "Theme";
    pub const MODE: &str = "Mode";
    pub const IMPORT: &str = "Import…";
    pub const EXPORT: &str = "Export…";
    pub const NEW_THEME: &str = "New Theme";
    pub const WIDGET: &str = "Widget";
    pub const SIZE: &str = "Size";

    /// A size on offer as the list names it: whole percents, as Swift's
    /// `Int((scale * 100).rounded())`.
    pub fn scale_title(scale: f64) -> String {
        format!("{:.0}%", (scale * 100.0).round())
    }
}

/// The Your Themes page: the themes of the person's own, each with what can be done to it, and
/// the buttons that add one or open the folder. The note under them is
/// `theme_editor::FOLDER_NOTE` until a change is refused; the question before a delete is the
/// shell's, since it names the system's bin.
pub mod themes {
    pub const YOUR_THEMES: &str = "Your themes";
    pub const NONE_YET: &str = "No themes of your own yet.";
    pub const IN_USE: &str = "In use";
    pub const EDIT: &str = "Edit";
    pub const DUPLICATE: &str = "Duplicate";
    pub const EXPORT: &str = "Export…";
    pub const DELETE: &str = "Delete…";
    pub const IMPORT: &str = "Import…";
    pub const NEW_THEME: &str = "New Theme";
    pub const SHOW_FOLDER: &str = "Show Theme Folder";
}

/// The Edit Theme page: the theme's name, which of its looks a change goes into, and its groups.
/// The scopes' names are `ThemeScope::title`, the note under the name `theme_editor::name_note`.
pub mod theme {
    use super::IconHome;

    pub const NAME: &str = "Name";
    pub const CHANGES_GO_INTO: &str = "Changes go into";

    /// The group of the widget's panel: its sample rows, background, material and opacity. The
    /// note under it is `theme_editor::material_note`, for a widget drawn with a material.
    pub const WIDGET: &str = "Widget";
    pub const BACKGROUND: &str = "Background";
    pub const MATERIAL: &str = "Material";
    pub const OPACITY: &str = "Opacity";
    /// The note under the group for a widget drawn in its background colour alone, with no
    /// material to choose: what the opacity does.
    pub const PLAIN_PANEL_NOTE: &str = "The widget is drawn in this colour at this opacity: the lower it is, the more of the \
         desktop shows through.";

    /// The group of the lamps: a line for each phase, its colour, motion, second colour, cycle
    /// and the lamp drawn. The phases' names and explanations are `phase_settings_name` and
    /// `phase_explanation`, the motions' `LampMotion::title`.
    pub const LAMPS: &str = "Lamps";
    pub const LAMPS_HINT: &str = "The dot at the start of each row in the widget. Hover a state's name to see when it happens.";
    /// The table's headings, the last column, the lamp drawn, having none.
    pub const LAMP_COLUMNS: [&str; 5] = ["State", "Color", "Motion", "To color", "Full cycle"];
    pub const LAMPS_NOTE: &str = "Dim changes brightness. Two-color fade changes color. Full cycle sets the time out and back.";
    pub const RESTORE_LAMPS: &str = "Restore Default Lamps";
    /// What hovering the second colour says.
    pub const FADE_TO_HELP: &str = "The second color. Used only by Two-color fade.";
    /// What hovering a cycle's slider says.
    pub const CYCLE_HELP: &str = "Seconds for one complete animation, out and back.";

    /// The group of the four states the icon counts: where each takes its colour from, and on
    /// macOS how its mark moves. Its heading is `timing::icon_heading`, the states' names
    /// `menu::attention_name`, the help on a state's own colour `theme_editor::state_colour_help`.
    pub const fn states_hint(home: IconHome) -> &'static str {
        match home {
            IconHome::MenuBar => {
                "The four states the menu bar icon counts. Motion is the Counts icon's, and the menu's if asked."
            }
            IconHome::Tray => "The four states the tray icon's sphere shows, each in its colour.",
        }
    }

    /// The one switch that gives every state a lamp's colour, and on macOS the menu's lines
    /// their own session's lamp; Windows' menu draws no marks.
    pub const fn follows_lamps_title(home: IconHome) -> &'static str {
        match home {
            IconHome::MenuBar => "Match the menu bar and the menu to the lamps",
            IconHome::Tray => "Match the tray icon to the lamps",
        }
    }

    /// The headings of the states' colours, and on macOS of their marks' motion.
    pub const STATE_COLUMNS: [&str; 3] = ["State", "Color from", "Color"];
    pub const MOTION_COLUMNS: [&str; 4] = ["State", "Motion", "To color", "Full cycle"];
    /// Where a state's colour comes from, ahead of its own phases' lamps under `ONE_LAMP`.
    pub const OWN_COLOUR: &str = "Its own";
    pub const MOST_SESSIONS: &str = "Most sessions";
    pub const ONE_LAMP: &str = "One lamp";
    /// What hovering a state's source says.
    pub const SOURCE_HELP: &str =
        "Most sessions: the lamp of the phase most of this state's sessions are in right now.";

    /// Under the group: which lamps a state can take, and where to check them.
    pub const fn states_note(home: IconHome) -> &'static str {
        match home {
            IconHome::MenuBar => {
                "A state can take the colour of one of its own lamps: Needs You from Waiting for you, Failed or \
                 Terminal closed, and so on. Lamp colours were chosen for the widget's background, so check \
                 them on a light menu bar too."
            }
            IconHome::Tray => {
                "A state can take the colour of one of its own lamps: Needs You from Waiting for you, Failed or \
                 Terminal closed, and so on. Lamp colours were chosen for the widget's background, so check \
                 them on a light taskbar too."
            }
        }
    }

    /// The group of the widget's other marks, each a colour well under the role's title
    /// (`ThemeRole::title`).
    pub const OTHER_COLOURS: &str = "Other colours";

    /// Under the link to the Timing page.
    pub const TIMING_NOTE: &str =
        "How long things take and how far they fade. The same in light and dark.";

    /// What the link to the Timing page says after its title: the groups that page holds.
    pub const fn timing_detail(home: IconHome) -> &'static str {
        match home {
            IconHome::MenuBar => "Widget, menu bar, waiting beacon",
            IconHome::Tray => "Widget, tray icon, waiting beacon",
        }
    }
}

/// The Timing page: how long things take and how far they fade, in the theme's groups. The
/// fields are `WidgetTiming::fields` and `MenuBarTiming::fields`; the link to the beacon's is
/// `SettingsPage::WaitingBeacon` with `waiting_beacon::SIZE_AND_POSITION`.
pub mod timing {
    use super::IconHome;

    pub const WIDGET: &str = "Widget";
    pub const RESTORE: &str = "Restore Default Timing";

    /// What the widget's group holds. A widget drawn without the outline that marks a row has no
    /// outline to time.
    pub const fn widget_hint(draws_outline: bool) -> &'static str {
        if draws_outline {
            "The outline, the row card, the rows' moves, the lamps' dimming."
        } else {
            "The row card, the rows' moves, the lamps' dimming."
        }
    }

    /// The icon's group, named after where the icon lives.
    pub const fn icon_heading(home: IconHome) -> &'static str {
        match home {
            IconHome::MenuBar => "Menu bar",
            IconHome::Tray => "Tray icon",
        }
    }

    pub const ICON_HINT: &str = "The Counts icon's empty marks, and how far its marks dim.";
}

/// The Menu Bar page: which states the icon shows, which sessions the menu lists, and what else
/// the menu says. The states' names are `menu::attention_name`, the styles'
/// `MenuBarIconStyle::title`.
pub mod menu_bar {
    use crate::session::SessionAttention;

    pub const ICON: &str = "Icon";
    pub const STYLE: &str = "Style";
    pub const ICON_FOOTNOTE: &str = "At least one state stays in the icon.";
    pub const MENU: &str = "Menu";
    pub const LIST_SESSIONS: &str = "List sessions in the menu";
    /// The menu group's footnote a sentence at a time, joined with a space where it is said
    /// whole. The last two are about a list that scrolls and that the arrow keys pass over: a
    /// menu that does neither says only the first.
    pub const MENU_FOOTNOTE: [&str; 3] = [
        "Listed sessions appear under the summary line; clicking one brings its window forward.",
        "Past the number above, the list scrolls.",
        "Arrow keys skip the list, so a session is chosen with the pointer.",
    ];
    pub const MENU_DETAILS: &str = "Menu details";
    pub const ACCOUNT_LIMITS: &str = "Account limits";
    pub const AGENT_RESOURCES: &str = "Agents’ memory and CPU";
    pub const MACHINE_RESOURCES: &str = "Mac memory and CPU";

    /// The machine's switch where the icon lives in `home`: `MACHINE_RESOURCES` in the menu bar.
    pub const fn machine_resources(home: super::IconHome) -> &'static str {
        match home {
            super::IconHome::MenuBar => MACHINE_RESOURCES,
            super::IconHome::Tray => "PC memory and CPU",
        }
    }
    /// What the link to the Resources page says while resources are not watched.
    pub const RESOURCES_DETAIL: &str = "Turn on resource monitoring";
    /// What the link to the Waiting Beacon page says.
    pub const BEACON_DETAIL: &str = "When and where to show it";

    /// The stepper's line: how many sessions the menu lists before its list scrolls.
    pub fn sessions_before_scrolling(count: usize) -> String {
        format!("Sessions before scrolling: {count}")
    }

    /// Whether `attention` is the one state the icon still shows: its switch is greyed, so the
    /// icon never shows none.
    pub fn last_icon_state(shown: &[SessionAttention], attention: SessionAttention) -> bool {
        shown.contains(&attention) && shown.len() == 1
    }
}

/// The Widget page: the sample rows, and links to the two pages that shape the list.
pub mod widget {
    use crate::widget_row::{RowLayout, RowPart};

    pub const SAMPLE_FOOTNOTE: &str =
        "The same session at work and finished. Only a finished row has a ×.";

    /// What the link to the Rows page says after its title: how many parts the row shows, the
    /// gap not counted. Swift writes "parts" for one part too.
    pub fn rows_detail(layout: &RowLayout) -> String {
        let parts = layout
            .parts()
            .iter()
            .filter(|part| **part != RowPart::Gap)
            .count();
        format!("{parts} parts")
    }

    /// A link as a screen reader hears it: the page's title and what it says after it.
    pub fn link_label(title: &str, detail: &str) -> String {
        format!("{title}, {detail}")
    }
}
