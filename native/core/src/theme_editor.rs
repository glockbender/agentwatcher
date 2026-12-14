//! What the settings window does with a theme, without drawing it: which of the theme's two
//! looks an edit goes into, what an edit of the theme in use writes, which of the editor's fields
//! apply, and the notes the Appearance, Theme and Timing pages show. In Swift the theme part of
//! `SettingsModel`, the rules inside `ThemeEditorPane`, `AppearancePane` and `TimingPane`.
//!
//! The pages themselves, their history and the sample pictures are the shell's (step 5.5).

use std::collections::BTreeMap;

use crate::json::JsonValue;
use crate::session::{SessionAttentionCounts, SessionPhase};
use crate::spelling::spelled;
use crate::theme::{
    LampMotion, Look, Sphere, TOP_LEFT, TOP_RIGHT, Theme, TimingUnit, WidgetMaterial,
    phase_settings_name,
};
use crate::theme_look::PhaseCounts;
use crate::theme_store::{Editable, ThemeShelf, is_built_in};

spelled! {
    /// Which of the theme's two looks an edit goes into. Both by default: an edit made to the look
    /// on screen alone would leave the other one as it was, and the change would seem to undo
    /// itself the next time the system switches between light and dark.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
    pub enum ThemeScope {
        #[default]
        Both = "both",
        Light = "light",
        Dark = "dark",
    }
}

impl ThemeScope {
    pub const fn title(self) -> &'static str {
        match self {
            Self::Both => "Light and Dark",
            Self::Light => "Light",
            Self::Dark => "Dark",
        }
    }

    /// Whether the look the editor shows is the dark one: the one it writes into, or the one on
    /// screen when it writes into both.
    pub const fn shows_dark(self, dark_on_screen: bool) -> bool {
        match self {
            Self::Both => dark_on_screen,
            Self::Light => false,
            Self::Dark => true,
        }
    }

    /// The look the editor shows.
    pub fn edited_look(self, theme: &Theme, dark_on_screen: bool) -> &Look {
        theme.look(self.shows_dark(dark_on_screen))
    }

    /// A change to a look, made to the looks this scope names — each keeps what else it has.
    pub fn apply(self, theme: &mut Theme, mut change: impl FnMut(&mut Look)) {
        match self {
            Self::Both => {
                change(&mut theme.light);
                change(&mut theme.dark);
            }
            Self::Light => change(&mut theme.light),
            Self::Dark => change(&mut theme.dark),
        }
    }
}

/// What a change to the theme in use comes to: the copy to make of the built-in theme first,
/// when it is that one, and the changed theme to save over `previous`.
#[derive(Debug, Clone, PartialEq)]
pub struct Edit {
    /// For the caller to write and add before the save; it is in use from then on.
    pub copy: Option<Theme>,
    pub theme: Theme,
    pub previous: String,
}

/// A change to the theme in use, or nothing when it changes nothing — Return in the name field,
/// the colour a well already shows. Such a change leaves the built-in theme uncopied, where the
/// copy would have been put in use and then refused its old name.
pub fn edited(
    shelf: &ThemeShelf,
    settings: &BTreeMap<String, JsonValue>,
    change: impl Fn(&mut Theme),
) -> Option<Edit> {
    let current = shelf.theme(settings);
    let mut changed = current.clone();
    change(&mut changed);
    if changed == current {
        return None;
    }
    let (copy, mut theme) = match shelf.editable(settings) {
        Editable::Itself(theme) => (None, theme),
        Editable::Copy(copy) => (Some(copy.clone()), copy),
    };
    let previous = theme.name.clone();
    change(&mut theme);
    Some(Edit {
        copy,
        theme,
        previous,
    })
}

// MARK: - The editor's fields

/// The note under the material, for the material chosen. Glass the system cannot draw says so.
pub fn material_note(material: WidgetMaterial, system_has_liquid_glass: bool) -> &'static str {
    if material.needs_liquid_glass() && !system_has_liquid_glass {
        return "Glass needs macOS 26. Until then the widget is drawn frosted, and a Mac that has it draws glass.";
    }
    match material.drawn(system_has_liquid_glass) {
        WidgetMaterial::Glass => {
            "Glass is recommended: the desktop shows through, and the colour keeps text readable."
        }
        WidgetMaterial::ClearGlass => {
            "Clear glass shows more of the desktop. Best on a quiet wallpaper."
        }
        WidgetMaterial::Frosted => "Frosted blurs what is behind the widget.",
        WidgetMaterial::Solid => {
            "Solid hides the desktop entirely, so opacity does not apply. Best on a busy wallpaper."
        }
    }
}

/// Opacity has nothing to do on a panel drawn solid.
pub fn opacity_applies(material: WidgetMaterial, system_has_liquid_glass: bool) -> bool {
    material.drawn(system_has_liquid_glass) != WidgetMaterial::Solid
}

/// The opacity as the slider's help gives it: a whole percentage.
pub fn opacity_text(opacity: f64) -> String {
    format!("{}%", (opacity * 100.0).round())
}

/// The second colour of a lamp or a mark is used only by the two-colour fade.
pub fn fade_to_applies(motion: LampMotion) -> bool {
    motion == LampMotion::Gradient
}

/// A lamp or mark that holds still has no cycle to set.
pub fn cycle_applies(motion: LampMotion) -> bool {
    motion != LampMotion::Steady
}

/// The help on a state's own colour: where it comes from now. The colour cannot be chosen while
/// a lamp gives it.
pub fn state_colour_help(lamp: Option<SessionPhase>) -> String {
    lamp.map_or_else(
        || "This state's own colour.".to_owned(),
        |phase| format!("Taken from the {} lamp.", phase_settings_name(phase)),
    )
}

impl Sphere {
    /// The halo's breath — its cycle and the two strengths it breathes between — applies only to
    /// a halo that breathes. The halo's other fields follow `halo`, the sway's `sway`, the swell's
    /// `swell`.
    pub const fn breath_applies(&self) -> bool {
        self.halo && self.halo_breathes
    }
}

/// The note under the theme's name: what the last change was refused for, else what a change
/// does — to the built-in theme, a copy first.
pub fn name_note<'a>(problem: Option<&'a str>, in_use: &Theme) -> &'a str {
    if let Some(problem) = problem {
        return problem;
    }
    if is_built_in(in_use) {
        return "Default is built in. The first change makes a copy of it, and the copy is used from then on.";
    }
    "Every change is used and saved at once. A theme has a look for light and one for dark; “Light and Dark” changes both."
}

/// The note under the Appearance page's themes: what the last change was refused for, else the
/// files that could not be read, each as the shell words it, else what a theme is.
pub fn themes_note(problem: Option<&str>, unreadable: &[String]) -> String {
    if let Some(problem) = problem {
        return problem.to_owned();
    }
    if !unreadable.is_empty() {
        return format!(
            "Some theme files could not be read: {}",
            unreadable.join("; ")
        );
    }
    "A theme holds every colour and animation, the widget's panel included, for light and dark."
        .to_owned()
}

/// The note beside the themes folder.
pub const FOLDER_NOTE: &str =
    "Themes are JSON files in the Themes folder, so they can also be shared and edited by hand.";

// MARK: - The Timing page

/// A slider's number as the page shows it, in Swift's `String(format:)`: the digits, a space and
/// the unit — the space stays when the unit is empty.
pub fn slider_text(value: f64, decimals: usize, unit: &str) -> String {
    format!("{value:.decimals$} {unit}")
}

impl TimingUnit {
    pub const fn suffix(self) -> &'static str {
        match self {
            Self::Seconds => "s",
            Self::Fraction => "",
            Self::Points => "pt",
        }
    }

    pub const fn decimals(self) -> usize {
        match self {
            Self::Seconds => 1,
            Self::Fraction => 2,
            Self::Points => 0,
        }
    }

    /// The number the page shows for a value in this unit.
    pub fn text(self, value: f64) -> String {
        slider_text(value, self.decimals(), self.suffix())
    }

    /// The number the page writes: points are whole.
    pub fn written(self, value: f64) -> f64 {
        match self {
            Self::Points => value.round(),
            Self::Seconds | Self::Fraction => value,
        }
    }
}

/// The corner the beacon's picker writes.
pub const fn corner_written(on_the_right: bool) -> &'static str {
    if on_the_right { TOP_RIGHT } else { TOP_LEFT }
}

/// The name of a corner in the beacon's picker, left first.
pub const fn corner_title(on_the_right: bool) -> &'static str {
    if on_the_right {
        "Top right"
    } else {
        "Top left"
    }
}

// MARK: - The editor's examples

/// The lamps the Theme page's sample rows show: the kinds a person meets most — waiting,
/// working, done. The rows themselves are the sample session's (step 5.5).
pub const SAMPLE_PHASES: [SessionPhase; 3] = [
    SessionPhase::WaitingForUser,
    SessionPhase::Executing,
    SessionPhase::Completed,
];

/// The made-up day the menu bar icon example plays: something waiting, work under way, a turn
/// done, a few idle — and then one answered, one finished.
pub const PREVIEW_COUNTS: [SessionAttentionCounts; 4] = [
    SessionAttentionCounts {
        needs_person: 1,
        working: 3,
        done: 1,
        quiet: 6,
    },
    SessionAttentionCounts {
        needs_person: 2,
        working: 3,
        done: 1,
        quiet: 5,
    },
    SessionAttentionCounts {
        needs_person: 1,
        working: 3,
        done: 2,
        quiet: 5,
    },
    SessionAttentionCounts {
        needs_person: 0,
        working: 3,
        done: 3,
        quiet: 5,
    },
];

/// Seconds the icon example holds each of its counts.
pub const PREVIEW_COUNTS_SECONDS: f64 = 3.0;

/// The menu example's session lines, each in its phase.
pub const PREVIEW_LINES: [(&str, SessionPhase); 5] = [
    ("Rewrite the ingress", SessionPhase::WaitingForUser),
    ("Port the probe", SessionPhase::Failed),
    ("Monitoring AI sessions", SessionPhase::Executing),
    ("Docs for the project", SessionPhase::Completed),
    ("Background script", SessionPhase::Idle),
];

/// Whether the menu example has frames to draw: only while one of its marks moves.
pub fn preview_lines_move(look: &Look, phases: &PhaseCounts) -> bool {
    PREVIEW_LINES
        .iter()
        .any(|(_, phase)| look.menu_mark_style(*phase, phases).motion != LampMotion::Steady)
}
