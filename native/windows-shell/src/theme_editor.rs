//! The Edit Theme and Timing pages, Swift's `ThemeEditorPane` and `TimingPane`, and the theme's
//! numbers as sliders, which the Waiting Beacon page shares: the core's words and the theme in use
//! put into `ThemeEditorShown`, and the change each control makes to the theme in use. The pages
//! themselves are `ui/theme_editor_page.slint`.

use agent_watch_core::menu::attention_name;
use agent_watch_core::session::{SessionAttention, SessionPhase};
use agent_watch_core::settings_pages::{
    IconHome, SettingsPage, theme as words, timing, waiting_beacon, widget,
};
use agent_watch_core::theme::{
    ANIMATION_CYCLE_RANGE, DotTiming, LampMotion, Look, MenuBarTiming, OPACITY_RANGE, Theme,
    ThemeRole, Timing, TimingField, TimingUnit, WidgetTiming, phase_explanation,
    phase_settings_name, rgba_hex, srgb_bytes,
};
use agent_watch_core::theme_editor::{
    PREVIEW_COUNTS, PREVIEW_COUNTS_SECONDS, ThemeScope, cycle_applies, fade_to_applies, name_note,
    opacity_text, state_colour_help,
};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};

use agent_watch_core::theme_look::{ColourSource, IconCell, PhaseCounts, icon_cells, phases_of};

use crate::ui::{
    LampLine, NumberLine, RoleLine, SettingsWindow, StateColourLine, ThemeEditorShown,
};

/// The app's icon lives in the notification area.
const ICON_HOME: IconHome = IconHome::Tray;

/// The theme's other marks Windows does not draw, so Edit Theme leaves out their colours: the
/// outline that marks a row and the glass of both modes, for the reasons `UNDRAWN` gives.
const UNDRAWN_ROLES: [ThemeRole; 3] = [
    ThemeRole::Highlight,
    ThemeRole::GlassLight,
    ThemeRole::GlassDark,
];

/// The widget's numbers Windows does not draw with, so its Timing page leaves them out: the
/// outline that marks a row and its pulse — Windows marks none (`docs/widget-windows.md`) — and
/// the glass's tint, as Windows draws no glass.
const UNDRAWN: [&str; 4] = [
    "highlightSeconds",
    "highlightPulseSeconds",
    "highlightPulseLow",
    "glassTint",
];

/// A group of the theme's numbers, as a page shows them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NumberGroup {
    Widget,
    Icon,
    Beacon,
    /// The Edit Theme page's Widget group: the look's opacity.
    Panel,
    /// The Edit Theme page's Lamps group: each phase's cycle, by the phase's place.
    Lamp,
}

impl NumberGroup {
    /// As the pages number their groups: 0 the Timing page's widget numbers, 1 its icon's, 2
    /// the Edit Theme page's opacity. The beacon's have a page of their own.
    pub const fn from_index(index: i32) -> Option<Self> {
        match index {
            0 => Some(Self::Widget),
            1 => Some(Self::Icon),
            2 => Some(Self::Panel),
            3 => Some(Self::Lamp),
            _ => None,
        }
    }
}

/// Which of the theme's looks a change goes into, and whether the system is dark now: together
/// they name the look the Edit Theme page shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Edited {
    pub scope: ThemeScope,
    pub dark_on_screen: bool,
}

impl Edited {
    /// The look the page shows: the one a change goes into, or the one on screen for both.
    pub fn look(self, theme: &Theme) -> &Look {
        self.scope.edited_look(theme, self.dark_on_screen)
    }

    /// Whether that look is the dark one.
    pub const fn dark(self) -> bool {
        self.scope.shows_dark(self.dark_on_screen)
    }
}

/// A number's unit: one of the Timing page's, or a whole percent, as the opacity is written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Unit {
    Timing(TimingUnit),
    Percent,
}

impl Unit {
    fn text(self, value: f64) -> String {
        match self {
            Self::Timing(unit) => unit.text(value),
            Self::Percent => opacity_text(value),
        }
    }

    /// The number written for a slider at `value`: in the unit's steps, so the file holds what
    /// the text beside the slider says.
    fn written(self, value: f64) -> f64 {
        match self {
            Self::Timing(unit) => unit.written(value),
            Self::Percent => (value * 100.0).round() / 100.0,
        }
    }
}

/// The slider a hand holds, and where: its page keeps it there through the clock's refresh until
/// it is let go, which would otherwise pull it back under the pointer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HeldNumber {
    pub group: NumberGroup,
    pub index: i32,
    pub value: f32,
}

/// The widget's numbers Windows draws with, in the order of `WidgetTiming::fields`.
fn widget_fields() -> Vec<TimingField<WidgetTiming>> {
    WidgetTiming::fields()
        .into_iter()
        .filter(|field| !UNDRAWN.contains(&field.key))
        .collect()
}

/// How a new value of one of the theme's numbers is put into a theme.
type Writer = Box<dyn Fn(&mut Theme, f64)>;

/// One of the theme's numbers: what it is now, its unit, and how a new value is put into a theme.
struct Number {
    now: f64,
    unit: Unit,
    write: Writer,
}

/// The number at `index` of `group`, read from `theme`: from the look `edited` names for the
/// panel's opacity, which a change writes into the looks its scope names.
fn number(group: NumberGroup, index: usize, theme: &Theme, edited: Edited) -> Option<Number> {
    let timing = theme.timing.clamped();
    match group {
        NumberGroup::Widget => {
            let field = widget_fields().into_iter().nth(index)?;
            let set = field.set;
            Some(Number {
                now: (field.get)(&timing.widget),
                unit: Unit::Timing(field.unit),
                write: Box::new(move |theme: &mut Theme, value| {
                    set(&mut theme.timing.widget, value);
                }),
            })
        }
        NumberGroup::Icon => {
            let field = MenuBarTiming::fields().into_iter().nth(index)?;
            let set = field.set;
            Some(Number {
                now: (field.get)(&timing.menu_bar),
                unit: Unit::Timing(field.unit),
                write: Box::new(move |theme: &mut Theme, value| {
                    set(&mut theme.timing.menu_bar, value);
                }),
            })
        }
        NumberGroup::Beacon => {
            let field = DotTiming::fields().into_iter().nth(index)?;
            let set = field.set;
            Some(Number {
                now: (field.get)(&timing.dot),
                unit: Unit::Timing(field.unit),
                write: Box::new(move |theme: &mut Theme, value| {
                    set(&mut theme.timing.dot, value);
                }),
            })
        }
        NumberGroup::Lamp => {
            let phase = *SessionPhase::ALL.get(index)?;
            Some(Number {
                now: edited.look(theme).lamp_style(phase).cycle,
                unit: Unit::Timing(TimingUnit::Seconds),
                write: Box::new(move |theme: &mut Theme, value| {
                    edited.scope.apply(theme, |look| {
                        look.change_lamp_style(phase, |style| style.cycle = value);
                    });
                }),
            })
        }
        NumberGroup::Panel => (index == 0).then(|| Number {
            now: edited.look(theme).widget_opacity(),
            unit: Unit::Percent,
            write: Box::new(move |theme: &mut Theme, value| {
                edited
                    .scope
                    .apply(theme, |look| look.set_widget_opacity(value));
            }),
        }),
    }
}

/// The number a slider stands at, as the theme keeps it: the window's float read as the shortest
/// decimal that is that float, so 0.45 stays 0.45 rather than 0.449999988079071 — in the file, and
/// in the text beside the slider, where 0.449999988 would say "0.4 s".
pub fn slider_number(value: f32) -> f64 {
    value
        .to_string()
        .parse()
        .unwrap_or_else(|_| f64::from(value))
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "a theme's number, a few dozen at most, in the window's float"
)]
fn as_slider(number: f64) -> f32 {
    number as f32
}

/// What a moving slider says beside it: the number it will write.
fn moving_text(unit: Unit, value: f32) -> String {
    unit.text(unit.written(slider_number(value)))
}

/// The change a slider let go of makes to the theme in use, in the unit's steps (points are
/// whole); nothing when it is let go where the theme's number stands, so a click that moves
/// nothing does not copy the built-in theme.
pub fn number_change(
    group: NumberGroup,
    index: i32,
    value: f32,
    theme: &Theme,
    edited: Edited,
) -> Option<impl Fn(&mut Theme) + use<>> {
    let number = number(group, usize::try_from(index).ok()?, theme, edited)?;
    if value.to_bits() == as_slider(number.now).to_bits() {
        return None;
    }
    let written = number.unit.written(slider_number(value));
    let write = number.write;
    Some(move |theme: &mut Theme| write(theme, written))
}

/// The lines of one group as the page shows them; the one a hand holds, where the hand has it.
fn lines<G>(values: &G, fields: &[TimingField<G>], held: Option<(usize, f32)>) -> Vec<NumberLine> {
    fields
        .iter()
        .enumerate()
        .map(|(index, field)| {
            let held = held.filter(|(at, _)| *at == index).map(|(_, value)| value);
            let now = (field.get)(values);
            NumberLine {
                title: field.title.into(),
                value: held.unwrap_or_else(|| as_slider(now)),
                minimum: as_slider(*field.range.start()),
                maximum: as_slider(*field.range.end()),
                text: held
                    .map_or_else(
                        || field.unit.text(now),
                        |value| moving_text(Unit::Timing(field.unit), value),
                    )
                    .into(),
            }
        })
        .collect()
}

/// The Edit Theme page's opacity line, from the look it shows; where the hand has it, if held.
fn panel_lines(look: &Look, held: Option<HeldNumber>) -> Vec<NumberLine> {
    let now = look.widget_opacity();
    let held = held_in(held, NumberGroup::Panel)
        .filter(|(at, _)| *at == 0)
        .map(|(_, value)| value);
    vec![NumberLine {
        title: words::OPACITY.into(),
        value: held.unwrap_or_else(|| as_slider(now)),
        minimum: as_slider(*OPACITY_RANGE.start()),
        maximum: as_slider(*OPACITY_RANGE.end()),
        text: held
            .map_or_else(
                || opacity_text(now),
                |value| moving_text(Unit::Percent, value),
            )
            .into(),
    }]
}

/// Where the held slider is, when it is one of `group`'s.
fn held_in(held: Option<HeldNumber>, group: NumberGroup) -> Option<(usize, f32)> {
    let held = held.filter(|held| held.group == group)?;
    Some((usize::try_from(held.index).ok()?, held.value))
}

/// The Waiting Beacon page's numbers, held to their ranges, as the beacon draws them.
pub fn beacon_lines(theme: &Theme, held: Option<HeldNumber>) -> Vec<NumberLine> {
    lines(
        &theme.timing.clamped().dot,
        &DotTiming::fields(),
        held_in(held, NumberGroup::Beacon),
    )
}

/// The lines a group's sliders are drawn from.
fn model_of(window: &SettingsWindow, group: NumberGroup) -> ModelRc<NumberLine> {
    match group {
        NumberGroup::Widget => window.global::<ThemeEditorShown>().get_widget_lines(),
        NumberGroup::Icon => window.global::<ThemeEditorShown>().get_icon_lines(),
        NumberGroup::Beacon => window.get_beacon_fields(),
        NumberGroup::Panel => window.global::<ThemeEditorShown>().get_panel_lines(),
        // The lamps' lines are not number lines: theirs is said in `lamp_moved`.
        NumberGroup::Lamp => ModelRc::default(),
    }
}

/// A lamp's cycle moving: the seconds said beside it as they will be written.
fn lamp_moved(window: &SettingsWindow, index: i32, value: f32) {
    let Ok(row) = usize::try_from(index) else {
        return;
    };
    let model = window.global::<ThemeEditorShown>().get_lamp_lines();
    if let Some(mut line) = model.row_data(row) {
        line.cycle_text = moving_text(Unit::Timing(TimingUnit::Seconds), value).into();
        line.cycle = value;
        model.set_row_data(row, line);
    }
}

/// The motions in the order the lamps' lists name them.
const MOTIONS: [LampMotion; 3] = [LampMotion::Steady, LampMotion::Dim, LampMotion::Gradient];

/// The Lamps group's lines, from the look the page shows; a cycle where the hand has it, if held.
fn lamp_lines(
    look: &Look,
    timing: &WidgetTiming,
    held: Option<HeldNumber>,
    swatch: &dyn Fn(&crate::rows::Cell) -> crate::ui::Cell,
) -> Vec<LampLine> {
    let held = held_in(held, NumberGroup::Lamp);
    SessionPhase::ALL
        .iter()
        .enumerate()
        .map(|(index, &phase)| {
            let style = look.lamp_style(phase);
            let held = held.filter(|(at, _)| *at == index).map(|(_, value)| value);
            let seconds = Unit::Timing(TimingUnit::Seconds);
            LampLine {
                title: phase_settings_name(phase).into(),
                explanation: phase_explanation(phase).into(),
                colour: crate::row_view::colour(&style.color, 1.0),
                colour_spelling: rgb_spelling(&style.color).into(),
                motion: MOTIONS
                    .iter()
                    .position(|motion| *motion == style.motion)
                    .and_then(|at| i32::try_from(at).ok())
                    .unwrap_or(0),
                fade_to: crate::row_view::colour(&style.fade_to, 1.0),
                fade_spelling: rgb_spelling(&style.fade_to).into(),
                fade_applies: fade_to_applies(style.motion),
                cycle: held.unwrap_or_else(|| as_slider(style.cycle)),
                cycle_text: held
                    .map_or_else(
                        || seconds.text(style.cycle),
                        |value| moving_text(seconds, value),
                    )
                    .into(),
                cycle_applies: cycle_applies(style.motion),
                swatch: swatch(&crate::rows::lamp_swatch(phase, timing, look)),
            }
        })
        .collect()
}

/// A colour as the theme writes it, `#RRGGBB`; the spelling as it is when it is none.
fn rgb_spelling(spelling: &str) -> String {
    agent_watch_core::theme::rgb_hex(spelling).unwrap_or_else(|| spelling.to_owned())
}

/// A slider moving: its number said beside it as it will be written, before anything is.
pub fn moved(window: &SettingsWindow, group: NumberGroup, index: i32, value: f32) {
    let Ok(row) = usize::try_from(index) else {
        return;
    };
    let model = model_of(window, group);
    let edited = Edited {
        scope: ThemeScope::Both,
        dark_on_screen: false,
    };
    if let (Some(mut line), Some(number)) = (
        model.row_data(row),
        number(group, row, &Theme::standard(), edited),
    ) {
        line.text = moving_text(number.unit, value).into();
        line.value = value;
        model.set_row_data(row, line);
    }
}

/// What the pages show of the theme in use.
pub struct EditorShown<'a> {
    pub theme: &'a Theme,
    pub edited: Edited,
    /// Whether there is a themes folder to write a change into.
    pub editable: bool,
    /// Why the last change to the theme was not made, or nothing.
    pub problem: &'a str,
    pub held: Option<HeldNumber>,
    /// The states the tray icon shows, which its example draws.
    pub icon_attentions: &'a [SessionAttention],
}

/// The Edit Theme and Timing pages as the theme in use says, in the core's words.
pub fn fill(window: &SettingsWindow, shown: &EditorShown<'_>) {
    let editor = window.global::<ThemeEditorShown>();
    let theme = shown.theme;
    editor.set_editable(shown.editable);
    editor.set_name_text(words::NAME.into());
    // Put in only when the theme's name changes, so the clock's refresh leaves a name being typed
    // alone, as Swift's field follows the model's revision.
    if editor.get_theme_name().as_str() != theme.name {
        editor.set_name(theme.name.as_str().into());
        editor.set_theme_name(theme.name.as_str().into());
    }
    editor.set_scope_text(words::CHANGES_GO_INTO.into());
    let scopes: Vec<SharedString> = ThemeScope::ALL
        .iter()
        .map(|scope| scope.title().into())
        .collect();
    if let Some(model) = replaced(&editor.get_scope_titles(), scopes) {
        editor.set_scope_titles(model);
    }
    editor.set_scope_index(
        ThemeScope::ALL
            .iter()
            .position(|scope| *scope == shown.edited.scope)
            .and_then(|index| i32::try_from(index).ok())
            .unwrap_or(0),
    );
    let problem = Some(shown.problem).filter(|problem| !problem.is_empty());
    editor.set_name_note(name_note(problem, theme).into());
    let title = SettingsPage::Timing.title();
    let detail = words::timing_detail(ICON_HOME);
    editor.set_timing_title(title.into());
    editor.set_timing_detail(detail.into());
    editor.set_timing_label(widget::link_label(title, detail).into());
    editor.set_timing_note(words::TIMING_NOTE.into());

    // The Widget group, from the look a change goes into. Windows draws the panel in its
    // colour at its opacity alone, so there is no material to choose (ADR-0064); a theme's
    // material is kept as the file has it.
    let look = shown.edited.look(theme);
    editor.set_panel_heading(words::WIDGET.into());
    editor.set_background_text(words::BACKGROUND.into());
    let background = look.widget_background();
    editor.set_background(crate::row_view::colour(&background, 1.0));
    editor.set_background_spelling(background.as_str().into());
    if let Some(model) = replaced(&editor.get_panel_lines(), panel_lines(look, shown.held)) {
        editor.set_panel_lines(model);
    }
    editor.set_panel_note(words::PLAIN_PANEL_NOTE.into());

    fill_lamps(&editor, look, theme, shown.held);
    fill_states(&editor, look, shown);
    editor.set_other_heading(words::OTHER_COLOURS.into());
    if let Some(model) = replaced(&editor.get_role_lines(), role_lines(look)) {
        editor.set_role_lines(model);
    }

    let timing_now = theme.timing.clamped();
    editor.set_widget_heading(timing::WIDGET.into());
    editor.set_widget_hint(timing::widget_hint(false).into());
    let widget_lines = lines(
        &timing_now.widget,
        &widget_fields(),
        held_in(shown.held, NumberGroup::Widget),
    );
    if let Some(model) = replaced(&editor.get_widget_lines(), widget_lines) {
        editor.set_widget_lines(model);
    }
    editor.set_icon_heading(timing::icon_heading(ICON_HOME).into());
    editor.set_icon_hint(timing::ICON_HINT.into());
    let icon_lines = lines(
        &timing_now.menu_bar,
        &MenuBarTiming::fields(),
        held_in(shown.held, NumberGroup::Icon),
    );
    if let Some(model) = replaced(&editor.get_icon_lines(), icon_lines) {
        editor.set_icon_lines(model);
    }
    let beacon = SettingsPage::WaitingBeacon.title();
    editor.set_beacon_title(beacon.into());
    editor.set_beacon_detail(waiting_beacon::SIZE_AND_POSITION.into());
    editor.set_beacon_label(widget::link_label(beacon, waiting_beacon::SIZE_AND_POSITION).into());
    editor.set_restore_text(timing::RESTORE.into());
    editor.set_problem(shown.problem.into());
}

/// The Lamps group, from the look the page shows.
fn fill_lamps(editor: &ThemeEditorShown<'_>, look: &Look, theme: &Theme, held: Option<HeldNumber>) {
    editor.set_lamps_heading(words::LAMPS.into());
    editor.set_lamps_hint(words::LAMPS_HINT.into());
    let columns: Vec<SharedString> = words::LAMP_COLUMNS
        .iter()
        .map(|&title| title.into())
        .collect();
    if let Some(model) = replaced(&editor.get_lamp_columns(), columns) {
        editor.set_lamp_columns(model);
    }
    let motions: Vec<SharedString> = MOTIONS.iter().map(|motion| motion.title().into()).collect();
    if let Some(model) = replaced(&editor.get_motion_titles(), motions) {
        editor.set_motion_titles(model);
    }
    editor.set_cycle_minimum(as_slider(*ANIMATION_CYCLE_RANGE.start()));
    editor.set_cycle_maximum(as_slider(*ANIMATION_CYCLE_RANGE.end()));
    editor.set_fade_help(words::FADE_TO_HELP.into());
    editor.set_cycle_help(words::CYCLE_HELP.into());
    editor.set_lamps_note(words::LAMPS_NOTE.into());
    editor.set_restore_lamps_text(words::RESTORE_LAMPS.into());
    editor.set_swatch_background(crate::row_view::colour(&look.widget_background(), 1.0));
    let lamps = lamp_lines(look, &theme.timing.widget, held, &|cell| {
        crate::row_view::cell(cell, slint::Image::default())
    });
    if let Some(model) = replaced(&editor.get_lamp_lines(), lamps) {
        editor.set_lamp_lines(model);
    }
}

/// The states' group, from the look the page shows.
fn fill_states(editor: &ThemeEditorShown<'_>, look: &Look, shown: &EditorShown<'_>) {
    let theme = shown.theme;
    // The states' group: their colours alone. Windows' icon stands still and its menu draws no
    // marks, so the marks' motion, the sphere's movements and the menu's marks have nothing to
    // act on here.
    editor.set_states_heading(timing::icon_heading(ICON_HOME).into());
    editor.set_states_hint(words::states_hint(ICON_HOME).into());
    editor.set_follows_text(words::follows_lamps_title(ICON_HOME).into());
    editor.set_follows(look.follows_lamps());
    let columns: Vec<SharedString> = words::STATE_COLUMNS
        .iter()
        .map(|&title| title.into())
        .collect();
    if let Some(model) = replaced(&editor.get_state_columns(), columns) {
        editor.set_state_columns(model);
    }
    if let Some(model) = replaced(&editor.get_state_lines(), state_lines(look)) {
        editor.set_state_lines(model);
    }
    editor.set_source_help(words::SOURCE_HELP.into());
    editor.set_states_note(words::states_note(ICON_HOME).into());
    let cells = preview_cells(look, shown.icon_attentions, &theme.timing.clamped());
    PAINTED.with(|painted| {
        let mut painted = painted.borrow_mut();
        if painted.as_ref() != Some(&cells) {
            let ink = theme.timing.clamped().menu_bar.empty_mark;
            editor.set_sphere_dark(sphere_picture(&cells, true, ink));
            editor.set_sphere_light(sphere_picture(&cells, false, ink));
            *painted = Some(cells);
        }
    });
}

thread_local! {
    /// The cells the icon's example was last painted from: painted again only when they change.
    static PAINTED: std::cell::RefCell<Option<Vec<IconCell>>> = const { std::cell::RefCell::new(None) };
}

/// The icon's example, Swift's `MenuBarIconPreview`: the core's made-up day, a count every few
/// seconds, in the states the settings show and the look's colours. The phases are none, so a
/// state that takes the lamp most of its sessions are in shows its lead phase's.
fn preview_cells(look: &Look, shown: &[SessionAttention], timing: &Timing) -> Vec<IconCell> {
    let seconds = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0.0, |since| since.as_secs_f64());
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a whole number of the example's steps since 1970, positive"
    )]
    let step = (seconds / PREVIEW_COUNTS_SECONDS) as usize % PREVIEW_COUNTS.len();
    let counts = PREVIEW_COUNTS.get(step).copied().unwrap_or_default();
    icon_cells(counts, shown, look, &PhaseCounts::new(), &timing.menu_bar)
}

/// The sphere as the tray paints it, at the example's 24 logical pixels.
fn sphere_picture(cells: &[IconCell], dark: bool, empty_ink: f64) -> slint::Image {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "twenty-four logical pixels at a scale of a few times"
    )]
    let size = (24.0 * crate::system::system_scale().max(1.0)).round() as u32;
    let mut buffer = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(size, size);
    let painted = crate::sphere::paint(cells, size, dark, empty_ink);
    for (pixel, [r, g, b, a]) in buffer.make_mut_slice().iter_mut().zip(painted) {
        *pixel = slint::Rgba8Pixel { r, g, b, a };
    }
    slint::Image::from_rgba8(buffer)
}

/// Where a state's colour can come from, in the order its list names them: its own, the lamp
/// most of its sessions are in, then each of its own phases' lamps.
fn sources_of(attention: SessionAttention) -> Vec<ColourSource> {
    [ColourSource::Own, ColourSource::MostSessions]
        .into_iter()
        .chain(phases_of(attention).map(ColourSource::Lamp))
        .collect()
}

thread_local! {
    /// Each state's list of sources, made once: a list made anew would be a new model at every
    /// refresh, and the rows drawn again under an open list would close it before its click.
    static SOURCE_TITLES: Vec<ModelRc<SharedString>> = SessionAttention::COUNTED
        .into_iter()
        .map(|attention| {
            let titles: Vec<SharedString> = sources_of(attention)
                .iter()
                .map(|source| match source {
                    ColourSource::Own => words::OWN_COLOUR.into(),
                    ColourSource::MostSessions => words::MOST_SESSIONS.into(),
                    ColourSource::Lamp(phase) => phase_settings_name(*phase).into(),
                })
                .collect();
            ModelRc::new(VecModel::from(titles))
        })
        .collect();
}

/// The list of sources of a state the page shows, the same model every time.
fn source_titles(attention: SessionAttention) -> ModelRc<SharedString> {
    let at = SessionAttention::COUNTED
        .iter()
        .position(|counted| *counted == attention);
    SOURCE_TITLES.with(|titles| {
        at.and_then(|at| titles.get(at).cloned())
            .unwrap_or_default()
    })
}

/// The four states' lines, from the look the page shows.
fn state_lines(look: &Look) -> Vec<StateColourLine> {
    let phases = PhaseCounts::new();
    SessionAttention::COUNTED
        .into_iter()
        .map(|attention| {
            let sources = sources_of(attention);
            let lamp = look.lamp_for(attention, &phases);
            let colour = look.accent(attention, &phases);
            StateColourLine {
                name: attention_name(attention).into(),
                sources: source_titles(attention),
                source: sources
                    .iter()
                    .position(|source| *source == look.colour_source(attention))
                    .and_then(|at| i32::try_from(at).ok())
                    .unwrap_or(0),
                colour: crate::row_view::colour(&colour, 1.0),
                colour_spelling: rgb_spelling(&colour).into(),
                own: lamp.is_none(),
                colour_help: state_colour_help(lamp).into(),
            }
        })
        .collect()
}

/// `lines` as a model for the window, or nothing when the one it shows already holds them, so a
/// slider in the hand is not drawn again under it. A whole new model rather than the changed rows
/// put in place, as `models::refreshed` does: a list box a person has chosen in no longer follows
/// its row, and only a box drawn anew shows a choice that was refused or reset.
fn replaced<T: Clone + PartialEq + 'static>(
    shown: &ModelRc<T>,
    lines: Vec<T>,
) -> Option<ModelRc<T>> {
    let same = shown.row_count() == lines.len()
        && lines
            .iter()
            .enumerate()
            .all(|(row, line)| shown.row_data(row).as_ref() == Some(line));
    (!same).then(|| ModelRc::new(VecModel::from(lines)))
}

/// Which look a change goes into, as the page's segments number them.
pub fn scope_at(index: i32) -> Option<ThemeScope> {
    ThemeScope::ALL.get(usize::try_from(index).ok()?).copied()
}

/// What the pages' controls do.
pub fn wire(window: &SettingsWindow) {
    let editor = window.global::<ThemeEditorShown>();
    editor.on_renamed(|name| {
        let name = name.to_string();
        crate::themes_page::change_theme(move |theme| theme.name.clone_from(&name));
    });
    editor.on_scope_chosen(|index| {
        if let Some(scope) = scope_at(index) {
            crate::themes_page::set_theme_scope(scope);
        }
    });
    editor.on_timing_chosen(|| {
        crate::settings_pages::walk(|history| history.go(SettingsPage::Timing));
    });
    editor.on_background_chosen(|| {
        choose_look_colour(Look::widget_background, |look, spelling| {
            look.set_background(spelling);
        });
    });
    editor.on_lamp_colour_chosen(|index| {
        if let Some(&phase) = usize::try_from(index)
            .ok()
            .and_then(|index| SessionPhase::ALL.get(index))
        {
            choose_look_colour(
                move |look| look.lamp_style(phase).color,
                move |look, spelling| {
                    look.change_lamp_style(phase, |style| spelling.clone_into(&mut style.color));
                },
            );
        }
    });
    editor.on_lamp_fade_chosen(|index| {
        if let Some(&phase) = usize::try_from(index)
            .ok()
            .and_then(|index| SessionPhase::ALL.get(index))
        {
            choose_look_colour(
                move |look| look.lamp_style(phase).fade_to,
                move |look, spelling| {
                    look.change_lamp_style(phase, |style| spelling.clone_into(&mut style.fade_to));
                },
            );
        }
    });
    editor.on_lamp_motion_chosen(|index, chosen| {
        let phase = usize::try_from(index)
            .ok()
            .and_then(|index| SessionPhase::ALL.get(index).copied());
        let motion = usize::try_from(chosen)
            .ok()
            .and_then(|chosen| MOTIONS.get(chosen).copied());
        if let (Some(phase), Some(motion)) = (phase, motion) {
            edit_looks(move |look| look.change_lamp_style(phase, |style| style.motion = motion));
        }
    });
    editor.on_restore_lamps(|| edit_looks(Look::restore_default_lamps));
    wire_states(&editor);
    editor.on_role_colour_chosen(choose_role_colour);
    editor.on_beacon_chosen(|| {
        crate::settings_pages::walk(|history| history.go(SettingsPage::WaitingBeacon));
    });
    editor
        .on_restore(|| crate::themes_page::change_theme(|theme| theme.timing = Timing::default()));
    let weak = window.as_weak();
    editor.on_moved(move |group, index, value| {
        if let (Some(group), Some(window)) = (NumberGroup::from_index(group), weak.upgrade()) {
            crate::themes_page::hold_number(Some(HeldNumber {
                group,
                index,
                value,
            }));
            if group == NumberGroup::Lamp {
                lamp_moved(&window, index, value);
            } else {
                moved(&window, group, index, value);
            }
        }
    });
    editor.on_released(|group, index, value| {
        if let Some(group) = NumberGroup::from_index(group) {
            released(group, index, value);
        }
    });
}

/// The roles Windows draws, in Swift's order: the lines of the Other colours group.
fn drawn_roles() -> impl Iterator<Item = ThemeRole> {
    ThemeRole::ALL
        .into_iter()
        .filter(|role| !UNDRAWN_ROLES.contains(role))
}

/// The Other colours group's lines, each colour with its alpha, from the look the page shows.
fn role_lines(look: &Look) -> Vec<RoleLine> {
    drawn_roles()
        .map(|role| {
            let colour = look.color(role);
            let [red, green, blue, alpha] = srgb_bytes(&colour).unwrap_or([0, 0, 0, u8::MAX]);
            RoleLine {
                title: role.title().into(),
                colour: slint::Color::from_argb_u8(alpha, red, green, blue),
                spelling: rgba_hex(&colour).unwrap_or(colour).into(),
            }
        })
        .collect()
}

/// A role's well pressed: the Color dialog on its colour, which keeps the role's alpha, as the
/// dialog has none (ADR-0064).
fn choose_role_colour(index: i32) {
    if let Some(role) = usize::try_from(index)
        .ok()
        .and_then(|index| drawn_roles().nth(index))
    {
        choose_look_colour(
            move |look| look.color(role),
            move |look, spelling| look.set_color_keeping_alpha(role, spelling),
        );
    }
}

/// The states' group: the one switch, each state's source and its own colour.
fn wire_states(editor: &ThemeEditorShown<'_>) {
    editor.on_follows_switched(|on| edit_looks(move |look| look.set_follows_lamps(on)));
    editor.on_state_source_chosen(|index, chosen| {
        let attention = usize::try_from(index)
            .ok()
            .and_then(|index| SessionAttention::COUNTED.get(index).copied());
        let Some(attention) = attention else {
            return;
        };
        let source = usize::try_from(chosen)
            .ok()
            .and_then(|chosen| sources_of(attention).get(chosen).copied());
        if let Some(source) = source {
            edit_looks(move |look| look.set_colour_source(attention, source));
        }
    });
    editor.on_state_colour_chosen(|index| {
        if let Some(&attention) = usize::try_from(index)
            .ok()
            .and_then(|index| SessionAttention::COUNTED.get(index))
        {
            choose_look_colour(
                move |look| look.own_accent(attention),
                move |look, spelling| look.set_own_accent(attention, spelling),
            );
        }
    });
}

/// A slider let go of: its number written into the theme in use, or the page drawn again as the
/// theme says when it changes nothing.
pub fn released(group: NumberGroup, index: i32, value: f32) {
    crate::themes_page::hold_number(None);
    let change = crate::APP.with(|app| {
        let app = app.borrow();
        let app = app.as_ref()?;
        number_change(group, index, value, &app.settings.theme, edited_now(app))
    });
    match change {
        Some(change) => crate::themes_page::change_theme(change),
        None => crate::refresh(),
    }
}

/// The look the Edit Theme page edits now.
fn edited_now(app: &crate::App) -> Edited {
    Edited {
        scope: app.theme_scope,
        dark_on_screen: app.settings.is_dark(crate::system::taskbar_is_dark()),
    }
}

/// A change to the looks the page edits now, as the scope names them.
fn edit_looks(change: impl Fn(&mut Look) + 'static) {
    let Some(scope) = crate::APP.with(|app| Some(app.borrow().as_ref()?.theme_scope)) else {
        return;
    };
    crate::themes_page::change_theme(|theme| scope.apply(theme, &change));
}

/// A colour well pressed: Windows' Color dialog opened on the colour `colour_of` finds in the look the
/// page shows, on a thread of its own as the file dialogs are, and the colour chosen put into the
/// looks the scope names by `write`. A colour the look already has changes nothing.
fn choose_look_colour(
    colour_of: impl Fn(&Look) -> String,
    write: impl Fn(&mut Look, &str) + Send + 'static,
) {
    let Some(owner) = crate::settings_pages::settings_owner() else {
        return;
    };
    let Some((scope, [red, green, blue, _])) = crate::APP.with(|app| {
        let app = app.borrow();
        let app = app.as_ref()?;
        let edited = edited_now(app);
        Some((
            edited.scope,
            srgb_bytes(&colour_of(edited.look(&app.settings.theme)))?,
        ))
    }) else {
        return;
    };
    std::thread::spawn(move || {
        let Some(chosen) = agent_watch_windows::choose_colour(owner, [red, green, blue]) else {
            return;
        };
        let spelling = agent_watch_windows::colour_ref::hex(chosen);
        let _ = slint::invoke_from_event_loop(move || {
            crate::themes_page::change_theme(|theme| {
                scope.apply(theme, |look| write(look, &spelling));
            });
        });
    });
}
/// The Edit Theme page's sample rows, in the look it shows, as the widget would draw them in it:
/// the look's background at its opacity, and the text the core picks for that background.
pub fn panel_samples(
    window: &SettingsWindow,
    settings: &crate::settings::Settings,
    edited: Edited,
    rows: impl FnOnce(&Look, &agent_watch_core::theme_look::TextColours) -> ModelRc<crate::ui::Row>,
) {
    let look = edited.look(&settings.theme);
    let colours = look.text_colours(
        &look.text_background(edited.dark(), false),
        &settings.theme.timing.widget,
    );
    let editor = window.global::<ThemeEditorShown>();
    editor.set_panel_rows(rows(look, &colours));
    editor.set_panel_surface(crate::row_view::colour(
        &look.widget_background(),
        look.widget_opacity(),
    ));
    editor.set_panel_secondary(crate::row_view::colour(&colours.secondary, 1.0));
}

#[cfg(test)]
mod tests {
    use super::*;

    const BOTH: Edited = Edited {
        scope: ThemeScope::Both,
        dark_on_screen: false,
    };

    #[test]
    fn the_timing_page_leaves_out_what_windows_does_not_draw() {
        let titles: Vec<&str> = widget_fields().iter().map(|field| field.title).collect();
        assert_eq!(
            titles,
            [
                "Row card opens after",
                "Row moves in",
                "Order example changes every",
                "Dimming disc lamp fades to",
                "Dimming ring lamp fades to",
                "Hovered row wash, light",
                "Hovered row wash, dark",
                "Counter border, needs you",
                "Counter border, otherwise",
            ]
        );
        // The filter names keys the core has: a renamed key would leave a field in silently.
        let keys: Vec<&str> = WidgetTiming::fields()
            .iter()
            .map(|field| field.key)
            .collect();
        assert!(UNDRAWN.iter().all(|key| keys.contains(key)));
    }

    #[test]
    fn a_slider_writes_the_decimal_it_shows_not_the_float_behind_it() {
        assert!((slider_number(0.45) - 0.45).abs() < f64::EPSILON);
        assert_eq!(
            moving_text(Unit::Timing(TimingUnit::Seconds), 0.45),
            "0.5 s"
        );
        assert_eq!(
            moving_text(Unit::Timing(TimingUnit::Fraction), 0.6),
            "0.60 "
        );
        let mut theme = Theme::standard();
        // "Row moves in", the second of the widget's numbers on Windows.
        (number_change(NumberGroup::Widget, 1, 0.7, &theme, BOTH).expect("a moved slider"))(
            &mut theme,
        );
        assert!((theme.timing.widget.row_move_seconds - 0.7).abs() < f64::EPSILON);
    }

    #[test]
    fn a_slider_let_go_where_it_was_changes_nothing() {
        let theme = Theme::standard();
        let now = theme.timing.widget.row_move_seconds;
        assert!(number_change(NumberGroup::Widget, 1, as_slider(now), &theme, BOTH).is_none());
        let empty = theme.timing.menu_bar.empty_mark;
        assert!(number_change(NumberGroup::Icon, 0, as_slider(empty), &theme, BOTH).is_none());
        assert!(number_change(NumberGroup::Icon, 3, 0.5, &theme, BOTH).is_none());
        assert!(number_change(NumberGroup::Widget, -1, 0.5, &theme, BOTH).is_none());
    }

    #[test]
    fn the_beacon_is_changed_in_whole_points() {
        let mut theme = Theme::standard();
        (number_change(NumberGroup::Beacon, 0, 29.6, &theme, BOTH).expect("the ring"))(&mut theme);
        (number_change(NumberGroup::Beacon, 1, 12.2, &theme, BOTH).expect("the distance"))(
            &mut theme,
        );
        assert!((theme.timing.dot.ring_diameter - 30.0).abs() < f64::EPSILON);
        assert!((theme.timing.dot.inset - 12.0).abs() < f64::EPSILON);
        assert!(number_change(NumberGroup::Beacon, 2, 1.0, &theme, BOTH).is_none());
    }

    #[test]
    fn a_held_slider_stays_where_the_hand_has_it() {
        let theme = Theme::standard();
        let shown = beacon_lines(&theme, None);
        let texts: Vec<&str> = shown.iter().map(|line| line.text.as_str()).collect();
        assert_eq!(texts, ["24 pt", "28 pt"]);
        let held = beacon_lines(
            &theme,
            Some(HeldNumber {
                group: NumberGroup::Beacon,
                index: 1,
                value: 40.4,
            }),
        );
        assert!((held[1].value - 40.4).abs() < f32::EPSILON);
        assert_eq!(held[1].text.as_str(), "40 pt");
        assert_eq!(held[0].text.as_str(), "24 pt");
        // A slider of another group leaves these alone.
        let elsewhere = beacon_lines(
            &theme,
            Some(HeldNumber {
                group: NumberGroup::Widget,
                index: 1,
                value: 40.4,
            }),
        );
        assert_eq!(elsewhere, shown);
    }

    #[test]
    fn the_opacity_is_written_in_whole_percents_into_the_looks_the_scope_names() {
        let mut theme = Theme::standard();
        let light = Edited {
            scope: ThemeScope::Light,
            dark_on_screen: true,
        };
        // The page shows the light look though the system is dark: that is the one it edits.
        assert!(!light.dark());
        assert_eq!(
            panel_lines(light.look(&theme), None)[0].text.as_str(),
            "82%"
        );
        (number_change(NumberGroup::Panel, 0, 0.634, &theme, light).expect("a moved slider"))(
            &mut theme,
        );
        assert!((theme.light.widget_opacity() - 0.63).abs() < f64::EPSILON);
        assert!((theme.dark.widget_opacity() - 0.82).abs() < f64::EPSILON);
        assert_eq!(
            panel_lines(light.look(&theme), None)[0].text.as_str(),
            "63%"
        );
        // Let go where the look's opacity stands, or past the one line: nothing to write.
        assert!(number_change(NumberGroup::Panel, 0, as_slider(0.63), &theme, light).is_none());
        assert!(number_change(NumberGroup::Panel, 1, 0.5, &theme, light).is_none());
        // A held slider says the percent it will write.
        let held = panel_lines(
            light.look(&theme),
            Some(HeldNumber {
                group: NumberGroup::Panel,
                index: 0,
                value: 0.456,
            }),
        );
        assert_eq!(held[0].text.as_str(), "46%");
    }

    #[test]
    fn the_lamps_say_each_phase_and_open_only_what_its_motion_uses() {
        let theme = Theme::standard();
        let lines = lamp_lines(&theme.light, &theme.timing.widget, None, &|_| {
            crate::ui::Cell::default()
        });
        let titles: Vec<&str> = lines.iter().map(|line| line.title.as_str()).collect();
        assert_eq!(titles.len(), SessionPhase::ALL.len());
        assert_eq!(titles[0], "Idle");
        let waiting = &lines[3];
        assert_eq!(waiting.title.as_str(), "Waiting for you");
        // Two-colour fade: the second colour and the cycle both apply.
        assert_eq!(waiting.motion, 2);
        assert!(waiting.fade_applies && waiting.cycle_applies);
        assert_eq!(waiting.colour_spelling.as_str(), "#FF9F0A");
        assert_eq!(waiting.fade_spelling.as_str(), "#FFFB00");
        assert_eq!(waiting.cycle_text.as_str(), "0.5 s");
        // A steady lamp has neither.
        let completed = &lines[5];
        assert_eq!(completed.motion, 0);
        assert!(!completed.fade_applies && !completed.cycle_applies);
    }

    #[test]
    fn a_lamps_cycle_is_written_into_the_looks_the_scope_names() {
        let mut theme = Theme::standard();
        let dark = Edited {
            scope: ThemeScope::Dark,
            dark_on_screen: false,
        };
        // Working, the third phase.
        (number_change(NumberGroup::Lamp, 2, 3.7, &theme, dark).expect("a moved slider"))(
            &mut theme,
        );
        assert!((theme.dark.lamp_style(SessionPhase::Executing).cycle - 3.7).abs() < f64::EPSILON);
        assert!((theme.light.lamp_style(SessionPhase::Executing).cycle - 2.5).abs() < f64::EPSILON);
        // The rest of the lamp stays as the look had it.
        assert_eq!(
            theme.dark.lamp_style(SessionPhase::Executing).motion,
            LampMotion::Dim
        );
        assert!(number_change(NumberGroup::Lamp, 2, 3.7, &theme, dark).is_none());
        assert!(number_change(NumberGroup::Lamp, 11, 1.0, &theme, dark).is_none());
    }

    #[test]
    fn a_states_colour_comes_from_its_own_lamps_and_its_well_is_open_only_for_its_own() {
        let mut look = Theme::standard().light;
        look.set_follows_lamps(false);
        let lines = state_lines(&look);
        let names: Vec<&str> = lines.iter().map(|line| line.name.as_str()).collect();
        assert_eq!(names, ["Needs You", "Working", "Done", "Idle"]);
        let needs_you = &lines[0];
        let sources: Vec<SharedString> = needs_you.sources.iter().collect();
        assert_eq!(sources[0].as_str(), "Its own");
        assert_eq!(sources[1].as_str(), "Most sessions");
        // Only the state's own phases follow: its first is waiting for you.
        assert_eq!(sources[2].as_str(), "Waiting for you");
        assert!(!sources.iter().any(|source| source.as_str() == "Working"));
        assert_eq!(needs_you.source, 0);
        assert!(needs_you.own);

        look.set_colour_source(
            SessionAttention::NeedsPerson,
            ColourSource::Lamp(SessionPhase::WaitingForUser),
        );
        let again = state_lines(&look);
        // The same lists, so the rows are not drawn again under an open one.
        assert_eq!(again[0].sources, lines[0].sources);
        let needs_you = &again[0];
        assert_eq!(needs_you.source, 2);
        assert!(!needs_you.own);
        assert_eq!(needs_you.colour_spelling.as_str(), "#FF9F0A");
        assert_eq!(
            needs_you.colour_help.as_str(),
            "Taken from the Waiting for you lamp."
        );
        // The list's places are the sources the callback writes.
        assert_eq!(
            sources_of(SessionAttention::NeedsPerson).get(2),
            Some(&ColourSource::Lamp(SessionPhase::WaitingForUser))
        );
    }

    #[test]
    fn the_other_colours_are_the_marks_windows_draws_each_with_its_alpha() {
        let look = Theme::standard().dark;
        let lines = role_lines(&look);
        let titles: Vec<&str> = lines.iter().map(|line| line.title.as_str()).collect();
        assert_eq!(
            titles,
            [
                "Timer, quiet",
                "Timer, silent too long",
                "Text on light",
                "Secondary text on light",
                "Secondary text on dark",
                "Warning on light",
                "Warning on dark",
            ]
        );
        let secondary = &lines[4];
        assert_eq!(secondary.spelling.as_str(), "#FFFFFFAD");
        assert_eq!(secondary.colour.alpha(), 0xAD);
        assert_eq!(lines[0].spelling.as_str(), "#FFD60A");
    }

    #[test]
    fn the_icons_example_draws_the_states_the_settings_show() {
        let theme = Theme::standard();
        let cells = preview_cells(
            &theme.light,
            &[SessionAttention::NeedsPerson, SessionAttention::Working],
            &theme.timing,
        );
        let states: Vec<SessionAttention> = cells.iter().map(|cell| cell.attention).collect();
        assert_eq!(
            states,
            [SessionAttention::NeedsPerson, SessionAttention::Working]
        );
        // Every step of the made-up day has work under way.
        assert_eq!(cells[1].count, 3);
    }

    #[test]
    fn the_groups_and_scopes_are_numbered_as_the_page_numbers_them() {
        assert_eq!(NumberGroup::from_index(0), Some(NumberGroup::Widget));
        assert_eq!(NumberGroup::from_index(1), Some(NumberGroup::Icon));
        assert_eq!(NumberGroup::from_index(2), Some(NumberGroup::Panel));
        assert_eq!(NumberGroup::from_index(3), Some(NumberGroup::Lamp));
        assert_eq!(NumberGroup::from_index(4), None);
        assert_eq!(scope_at(0), Some(ThemeScope::Both));
        assert_eq!(scope_at(2), Some(ThemeScope::Dark));
        assert_eq!(scope_at(3), None);
    }
}
