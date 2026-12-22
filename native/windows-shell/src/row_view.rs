//! The widget's rows and colours in the window's own types.

use agent_watch_core::SessionSnapshot;
use agent_watch_core::session::SessionAttention;
use agent_watch_core::theme::{LampMotion, Look};
use agent_watch_core::theme_look::{TextColours, phase_counts};
use agent_watch_core::widget_card::LampShape;
use slint::{ModelRc, VecModel};

use crate::settings::Settings;
use crate::ui::{Badge, Cell as UiCell, Row, Widget};
use crate::{agent_icons, overflow, rows, system};

/// The widget in the theme's colours: its background at the theme's opacity, and the text the
/// core picks for that background. There is no glass on Windows, so the text follows the
/// background itself.
pub fn paint_widget(
    widget: &Widget,
    look: &Look,
    settings: &Settings,
    sessions: &[SessionSnapshot],
) -> TextColours {
    let background = look.text_background(true, false);
    let colours = look.text_colours(&background, &settings.theme.timing.widget);
    // The lit edge is drawn in the account's accent, as Swift's in `controlAccentColor`, at 0.9.
    let accent = system::accent_colour().unwrap_or(0x0000_78D4);
    let [_, red, green, blue] = accent.to_be_bytes();
    widget.set_accent(slint::Color::from_argb_u8(230, red, green, blue));
    widget.set_surface(colour(&look.widget_background(), look.widget_opacity()));
    widget.set_text(colour(&colours.text, 1.0));
    widget.set_secondary(colour(&colours.secondary, 1.0));
    widget.set_hover_wash(colour(&colours.text, colours.hover_wash));
    // The counters of hidden rows: the colour of needs you, as its state's mark is drawn.
    widget.set_urgent_ink(colour(
        &look.attention_accent(SessionAttention::NeedsPerson, &phase_counts(sessions)),
        1.0,
    ));
    #[expect(
        clippy::cast_possible_truncation,
        reason = "a fraction of the theme's, between 0 and 1"
    )]
    {
        let widget_timing = &settings.theme.timing.widget;
        widget.set_counter_border(widget_timing.counter_border as f32);
        widget.set_counter_border_quiet(widget_timing.counter_border_quiet as f32);
    }
    colours
}

/// The counters above and below the list for these rows, scrolled by `offset` with `view` of
/// them in sight: the core's rule and words (`overflow::badges`).
pub fn badges_of(rows: &ModelRc<Row>, row: f32, offset: f32, view: f32) -> ModelRc<Badge> {
    use slint::Model as _;
    // The list is changed in place, and the window asks again only for what it was told to follow.
    rows.model_tracker().track_row_count_changes();
    for index in 0..rows.row_count() {
        rows.model_tracker().track_row_data_changes(index);
    }
    let urgent: Vec<bool> = rows.iter().map(|row| row.urgent).collect();
    let badges: Vec<Badge> =
        overflow::badges(&urgent, f64::from(row), f64::from(offset), f64::from(view))
            .into_iter()
            .map(|badge| {
                badge.map_or_else(Badge::default, |badge| Badge {
                    count: badge.count.into(),
                    needing: badge.needing_you.unwrap_or_default().into(),
                })
            })
            .collect();
    ModelRc::new(VecModel::from(badges))
}

/// The rows for the window, each agent's logo read for the background in use and `pixels` wide.
pub fn row_model(
    views: &[rows::RowView],
    icons: &mut agent_icons::AgentIcons,
    dark: bool,
    pixels: u32,
) -> ModelRc<Row> {
    ModelRc::new(VecModel::from(ui_rows(views, icons, dark, pixels)))
}

pub fn ui_rows(
    views: &[rows::RowView],
    icons: &mut agent_icons::AgentIcons,
    dark: bool,
    pixels: u32,
) -> Vec<Row> {
    views
        .iter()
        .map(|view| ui_row(view, icons, dark, pixels))
        .collect()
}

/// One row for the window.
pub fn ui_row(
    view: &rows::RowView,
    icons: &mut agent_icons::AgentIcons,
    dark: bool,
    pixels: u32,
) -> Row {
    Row {
        cells: ModelRc::new(VecModel::from(
            view.cells
                .iter()
                .map(|part| {
                    let icon = part
                        .agent
                        .map(|source| icons.image(source, dark, pixels))
                        .unwrap_or_default();
                    cell(part, icon)
                })
                .collect::<Vec<UiCell>>(),
        )),
        spoken: view.spoken.as_str().into(),
        dismiss: match view.dismiss {
            rows::Dismiss::Nothing => 0,
            rows::Dismiss::HeldOpen => 1,
            rows::Dismiss::NotYet => 2,
            rows::Dismiss::Now => 3,
        },
        urgent: view.urgent,
    }
}

/// One part of a row for the window, as `ui/widget.slint` numbers the kinds.
pub fn cell(cell: &rows::Cell, icon: slint::Image) -> UiCell {
    let kind = match cell.kind {
        rows::CellKind::Text => 0,
        rows::CellKind::Timer => 1,
        rows::CellKind::Lamp => 2,
        rows::CellKind::Agent => 3,
        rows::CellKind::Symbol => 4,
        rows::CellKind::Gap => 5,
    };
    UiCell {
        kind,
        text: cell.text.as_str().into(),
        head: cell.head().into(),
        ending: cell.ending().into(),
        widest: cell.widest.as_str().into(),
        glyph: cell.glyph.as_str().into(),
        color: slint::Color::from_argb_encoded(0xFF00_0000 | cell.colour),
        flexible: cell.flexible,
        strong: cell.strong,
        motion: cell.lamp.map_or(0, |lamp| match lamp.motion {
            LampMotion::Steady => 0,
            LampMotion::Dim => 1,
            LampMotion::Gradient => 2,
        }),
        fade_to: slint::Color::from_argb_encoded(
            0xFF00_0000 | cell.lamp.map_or(cell.colour, |lamp| lamp.fade_to),
        ),
        #[expect(
            clippy::cast_possible_truncation,
            reason = "a cycle the theme holds to between half a second and ten"
        )]
        cycle: cell.lamp.map_or(0.0, |lamp| lamp.cycle as f32),
        shape: cell.lamp.map_or(0, |lamp| match lamp.shape {
            LampShape::Disc => 0,
            LampShape::Ring => 1,
            LampShape::Pause => 2,
        }),
        #[expect(
            clippy::cast_possible_truncation,
            reason = "an opacity between zero and one"
        )]
        dimmest: cell.lamp.map_or(1.0, |lamp| lamp.dimmest as f32),
        icon,
    }
}

/// `#RRGGBB` at `alpha`.
pub fn colour(spelling: &str, alpha: f64) -> slint::Color {
    let [red, green, blue] = rows::rgb(spelling).to_be_bytes()[1..] else {
        return slint::Color::from_argb_u8(0, 0, 0, 0);
    };
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "an alpha clamped to a byte's range first"
    )]
    let alpha = (alpha.clamp(0.0, 1.0) * 255.0).round() as u8;
    slint::Color::from_argb_u8(alpha, red, green, blue)
}
