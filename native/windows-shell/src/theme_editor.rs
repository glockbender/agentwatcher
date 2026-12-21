//! The Edit Theme and Timing pages, Swift's `ThemeEditorPane` and `TimingPane`, and the theme's
//! numbers as sliders, which the Waiting Beacon page shares: the core's words and the theme in use
//! put into `ThemeEditorShown`, and the change each control makes to the theme in use. The pages
//! themselves are `ui/theme_editor_page.slint`.

use agent_watch_core::settings_pages::{
    IconHome, SettingsPage, theme as words, timing, waiting_beacon, widget,
};
use agent_watch_core::theme::{
    DotTiming, MenuBarTiming, Theme, Timing, TimingField, TimingUnit, WidgetTiming,
};
use agent_watch_core::theme_editor::{ThemeScope, name_note};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};

use crate::ui::{NumberLine, SettingsWindow, ThemeEditorShown};

/// The app's icon lives in the notification area.
const ICON_HOME: IconHome = IconHome::Tray;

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
}

impl NumberGroup {
    /// As the Timing page numbers its groups: 0 the widget's, 1 the icon's. The beacon's have a
    /// page of their own.
    pub const fn from_index(index: i32) -> Option<Self> {
        match index {
            0 => Some(Self::Widget),
            1 => Some(Self::Icon),
            _ => None,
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
    unit: TimingUnit,
    write: Writer,
}

/// The number at `index` of `group`, read from `timing`.
fn number(group: NumberGroup, index: usize, timing: &Timing) -> Option<Number> {
    match group {
        NumberGroup::Widget => {
            let field = widget_fields().into_iter().nth(index)?;
            let set = field.set;
            Some(Number {
                now: (field.get)(&timing.widget),
                unit: field.unit,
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
                unit: field.unit,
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
                unit: field.unit,
                write: Box::new(move |theme: &mut Theme, value| {
                    set(&mut theme.timing.dot, value);
                }),
            })
        }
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
fn moving_text(unit: TimingUnit, value: f32) -> String {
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
) -> Option<impl Fn(&mut Theme) + use<>> {
    let number = number(group, usize::try_from(index).ok()?, &theme.timing.clamped())?;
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
                        |value| moving_text(field.unit, value),
                    )
                    .into(),
            }
        })
        .collect()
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
    }
}

/// A slider moving: its number said beside it as it will be written, before anything is.
pub fn moved(window: &SettingsWindow, group: NumberGroup, index: i32, value: f32) {
    let Ok(row) = usize::try_from(index) else {
        return;
    };
    let model = model_of(window, group);
    if let (Some(mut line), Some(number)) =
        (model.row_data(row), number(group, row, &Timing::default()))
    {
        line.text = moving_text(number.unit, value).into();
        line.value = value;
        model.set_row_data(row, line);
    }
}

/// What the pages show of the theme in use.
pub struct EditorShown<'a> {
    pub theme: &'a Theme,
    pub scope: ThemeScope,
    /// Whether there is a themes folder to write a change into.
    pub editable: bool,
    /// Why the last change to the theme was not made, or nothing.
    pub problem: &'a str,
    pub held: Option<HeldNumber>,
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
    if let Some(model) = refreshed(&editor.get_scope_titles(), scopes) {
        editor.set_scope_titles(model);
    }
    editor.set_scope_index(
        ThemeScope::ALL
            .iter()
            .position(|scope| *scope == shown.scope)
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

    let timing_now = theme.timing.clamped();
    editor.set_widget_heading(timing::WIDGET.into());
    editor.set_widget_hint(timing::widget_hint(false).into());
    let widget_lines = lines(
        &timing_now.widget,
        &widget_fields(),
        held_in(shown.held, NumberGroup::Widget),
    );
    if let Some(model) = refreshed(&editor.get_widget_lines(), widget_lines) {
        editor.set_widget_lines(model);
    }
    editor.set_icon_heading(timing::icon_heading(ICON_HOME).into());
    editor.set_icon_hint(timing::ICON_HINT.into());
    let icon_lines = lines(
        &timing_now.menu_bar,
        &MenuBarTiming::fields(),
        held_in(shown.held, NumberGroup::Icon),
    );
    if let Some(model) = refreshed(&editor.get_icon_lines(), icon_lines) {
        editor.set_icon_lines(model);
    }
    let beacon = SettingsPage::WaitingBeacon.title();
    editor.set_beacon_title(beacon.into());
    editor.set_beacon_detail(waiting_beacon::SIZE_AND_POSITION.into());
    editor.set_beacon_label(widget::link_label(beacon, waiting_beacon::SIZE_AND_POSITION).into());
    editor.set_restore_text(timing::RESTORE.into());
    editor.set_problem(shown.problem.into());
}

/// `lines` as a model for the window, or nothing when the one it shows already holds them, so a
/// slider in the hand is not drawn again under it.
fn refreshed<T: Clone + PartialEq + 'static>(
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
        crate::change_theme(move |theme| theme.name.clone_from(&name));
    });
    editor.on_scope_chosen(|index| {
        if let Some(scope) = scope_at(index) {
            crate::set_theme_scope(scope);
        }
    });
    editor.on_timing_chosen(|| crate::walk(|history| history.go(SettingsPage::Timing)));
    editor.on_beacon_chosen(|| crate::walk(|history| history.go(SettingsPage::WaitingBeacon)));
    editor.on_restore(|| crate::change_theme(|theme| theme.timing = Timing::default()));
    let weak = window.as_weak();
    editor.on_moved(move |group, index, value| {
        if let (Some(group), Some(window)) = (NumberGroup::from_index(group), weak.upgrade()) {
            crate::hold_number(Some(HeldNumber {
                group,
                index,
                value,
            }));
            moved(&window, group, index, value);
        }
    });
    editor.on_released(|group, index, value| {
        if let Some(group) = NumberGroup::from_index(group) {
            released(group, index, value);
        }
    });
}

/// A slider let go of: its number written into the theme in use, or the page drawn again as the
/// theme says when it changes nothing.
pub fn released(group: NumberGroup, index: i32, value: f32) {
    crate::hold_number(None);
    let change = crate::APP.with(|app| {
        let app = app.borrow();
        number_change(group, index, value, &app.as_ref()?.settings.theme)
    });
    match change {
        Some(change) => crate::change_theme(change),
        None => crate::refresh(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        assert_eq!(moving_text(TimingUnit::Seconds, 0.45), "0.5 s");
        assert_eq!(moving_text(TimingUnit::Fraction, 0.6), "0.60 ");
        let mut theme = Theme::standard();
        // "Row moves in", the second of the widget's numbers on Windows.
        (number_change(NumberGroup::Widget, 1, 0.7, &theme).expect("a moved slider"))(&mut theme);
        assert!((theme.timing.widget.row_move_seconds - 0.7).abs() < f64::EPSILON);
    }

    #[test]
    fn a_slider_let_go_where_it_was_changes_nothing() {
        let theme = Theme::standard();
        let now = theme.timing.widget.row_move_seconds;
        assert!(number_change(NumberGroup::Widget, 1, as_slider(now), &theme).is_none());
        let empty = theme.timing.menu_bar.empty_mark;
        assert!(number_change(NumberGroup::Icon, 0, as_slider(empty), &theme).is_none());
        assert!(number_change(NumberGroup::Icon, 3, 0.5, &theme).is_none());
        assert!(number_change(NumberGroup::Widget, -1, 0.5, &theme).is_none());
    }

    #[test]
    fn the_beacon_is_changed_in_whole_points() {
        let mut theme = Theme::standard();
        (number_change(NumberGroup::Beacon, 0, 29.6, &theme).expect("the ring"))(&mut theme);
        (number_change(NumberGroup::Beacon, 1, 12.2, &theme).expect("the distance"))(&mut theme);
        assert!((theme.timing.dot.ring_diameter - 30.0).abs() < f64::EPSILON);
        assert!((theme.timing.dot.inset - 12.0).abs() < f64::EPSILON);
        assert!(number_change(NumberGroup::Beacon, 2, 1.0, &theme).is_none());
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
    fn the_groups_and_scopes_are_numbered_as_the_page_numbers_them() {
        assert_eq!(NumberGroup::from_index(0), Some(NumberGroup::Widget));
        assert_eq!(NumberGroup::from_index(1), Some(NumberGroup::Icon));
        assert_eq!(NumberGroup::from_index(2), None);
        assert_eq!(scope_at(0), Some(ThemeScope::Both));
        assert_eq!(scope_at(2), Some(ThemeScope::Dark));
        assert_eq!(scope_at(3), None);
    }
}
