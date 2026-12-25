//! A theme as data: every colour and movement the widget, the menu bar and the menu are drawn
//! with, for light and for dark, as a theme file holds them. In Swift `WidgetTheme`,
//! `ThemeTiming`, `LampScheme` and `NSColorHex`; the rules that read a look are `theme_look`.
//!
//! A colour stays what the file holds: the text `#RRGGBB` or `#RRGGBBAA`. The core reads its
//! bytes, compares two of them and writes one back the way Swift does, and never makes a new
//! colour — a blend, a fade or an alpha laid over one is the shell's.
//!
//! A theme file is meant to be written by hand or by somebody else. Anything it leaves out is
//! the built-in theme's, in the same mode; a value of the wrong kind makes the file unreadable
//! rather than guessed at (ADR-0017). Nothing is held to its range on the way in: Swift keeps
//! what the file says and holds a number to its range where it is used, so a theme read and
//! saved again is the theme that was read.

use std::collections::BTreeMap;
use std::ops::RangeInclusive;

use crate::json::{JsonValue, without_byte_order_mark};
use crate::session::{SessionAttention, SessionPhase};
use crate::spelling::spelled;

// MARK: - Colours as a file spells them

/// A colour's four bytes — red, green, blue, alpha — from its spelling in a theme file:
/// `#RRGGBB` or `#RRGGBBAA`, the `#` optional, digits of either case. Anything else is not a
/// colour, and the rule that reads it falls back to another.
///
/// Swift reads the digits with `Int(_:radix:)`, which takes a sign as well: it draws `#-FFFFF`
/// as `#F00001`, the bits of a negative number (measured on macOS 27.2). Only hexadecimal digits
/// are a colour here; nobody means that colour.
pub fn srgb_bytes(spelling: &str) -> Option<[u8; 4]> {
    let digits = spelling.strip_prefix('#').unwrap_or(spelling);
    if !matches!(digits.len(), 6 | 8) || !digits.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    let [first, second, third, fourth] = u32::from_str_radix(digits, 16).ok()?.to_be_bytes();
    Some(if digits.len() == 8 {
        [first, second, third, fourth]
    } else {
        [second, third, fourth, u8::MAX]
    })
}

pub fn is_colour(spelling: &str) -> bool {
    srgb_bytes(spelling).is_some()
}

/// `#RRGGBB` in capitals, without alpha: what Swift writes for a colour it read (`srgbHex`).
pub fn rgb_hex(spelling: &str) -> Option<String> {
    srgb_bytes(spelling).map(|[red, green, blue, _]| format!("#{red:02X}{green:02X}{blue:02X}"))
}

/// `#RRGGBB`, with `AA` after it for a colour that is not opaque (`srgbHexWithAlpha`): for the
/// marks a theme may draw translucent, such as secondary text on a dark background.
pub fn rgba_hex(spelling: &str) -> Option<String> {
    srgb_bytes(spelling).map(|[red, green, blue, alpha]| {
        if alpha == u8::MAX {
            format!("#{red:02X}{green:02X}{blue:02X}")
        } else {
            format!("#{red:02X}{green:02X}{blue:02X}{alpha:02X}")
        }
    })
}

/// Whether two spellings are the same colour, alpha aside — which is how Swift compares two
/// colours, through `srgbHex`.
pub fn same_rgb(one: &str, other: &str) -> bool {
    rgb_hex(one) == rgb_hex(other)
}

/// Held inside `range`, and `fallback` for a number that is not one: a file may say anything.
/// Swift's `Double.clamped(to:or:)`.
pub fn clamped_or(value: f64, range: &RangeInclusive<f64>, fallback: f64) -> f64 {
    if value.is_finite() {
        value.clamp(*range.start(), *range.end())
    } else {
        fallback
    }
}

// MARK: - Lamps

spelled! {
    /// How a lamp or a state's mark moves.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
    pub enum LampMotion {
        /// It holds its colour.
        Steady = "steady",
        /// A smooth change in brightness.
        Dim = "dim",
        /// A smooth trip between two colours, without fading away.
        Gradient = "gradient",
    }
}

impl LampMotion {
    /// What the settings window calls it. Says what the dot does, not what it means: the
    /// meaning is the phase's, and one motion serves several phases.
    pub const fn title(self) -> &'static str {
        match self {
            Self::Steady => "None",
            Self::Dim => "Dim",
            Self::Gradient => "Two-color fade",
        }
    }
}

/// One phase's lamp, or one state's mark, as it is going to be drawn. The colours are the
/// file's spelling of them, and always a colour.
#[derive(Debug, Clone, PartialEq)]
pub struct LampStyle {
    pub color: String,
    pub motion: LampMotion,
    /// The colour a `gradient` goes to and back from.
    pub fade_to: String,
    /// One full trip, dim and bright or one colour and the other, in seconds.
    pub cycle: f64,
}

/// What a lamp's cycle is held to, in seconds.
pub const ANIMATION_CYCLE_RANGE: RangeInclusive<f64> = 0.5..=10.0;
/// The second colour of a lamp or a mark that says none.
pub const DEFAULT_FADE_TO: &str = "#FFFFFF";

/// The lamp a phase gets when nobody has chosen anything — the values in use, copied from the
/// settings of the person the widget was built for (Swift's `defaultLampStyle` says why each).
pub fn default_lamp_style(phase: SessionPhase) -> LampStyle {
    let (color, motion, fade_to, cycle) = match phase {
        SessionPhase::Idle => ("#98989D", LampMotion::Steady, DEFAULT_FADE_TO, 2.8),
        SessionPhase::Planning => ("#00EEEC", LampMotion::Dim, DEFAULT_FADE_TO, 1.5),
        SessionPhase::Executing => ("#00FF5C", LampMotion::Dim, "#00A900", 2.5),
        SessionPhase::WaitingForChildren => ("#6AC4DC", LampMotion::Dim, DEFAULT_FADE_TO, 3.0),
        SessionPhase::WaitingForUser => ("#FF9F0A", LampMotion::Gradient, "#FFFB00", 0.5),
        SessionPhase::Completed => ("#CED4D0", LampMotion::Steady, DEFAULT_FADE_TO, 2.8),
        SessionPhase::RateLimited => ("#BF9BFA", LampMotion::Dim, DEFAULT_FADE_TO, 2.0),
        SessionPhase::Failed => ("#FF453A", LampMotion::Dim, DEFAULT_FADE_TO, 1.0),
        SessionPhase::TerminalClosed => ("#FF453A", LampMotion::Steady, DEFAULT_FADE_TO, 2.8),
        SessionPhase::Disconnected => ("#BB7F7C", LampMotion::Dim, DEFAULT_FADE_TO, 2.8),
        SessionPhase::SessionClosed => ("#000000", LampMotion::Steady, DEFAULT_FADE_TO, 2.8),
    };
    LampStyle {
        color: color.to_owned(),
        motion,
        fade_to: fade_to.to_owned(),
        cycle,
    }
}

/// The phase's own name, for a place that sets the phase up rather than showing a session.
pub const fn phase_settings_name(phase: SessionPhase) -> &'static str {
    match phase {
        SessionPhase::Idle => "Idle",
        SessionPhase::Planning => "Planning",
        SessionPhase::Executing => "Working",
        SessionPhase::WaitingForChildren => "Waiting for subtasks",
        SessionPhase::WaitingForUser => "Waiting for you",
        SessionPhase::Completed => "Completed",
        SessionPhase::RateLimited => "Limit reached",
        SessionPhase::Failed => "Failed",
        SessionPhase::TerminalClosed => "Terminal closed",
        SessionPhase::Disconnected => "No signal",
        SessionPhase::SessionClosed => "Session closed",
    }
}

/// When the phase happens and what it means, for the lamp's row in the settings window: the
/// `Значение` column of the phase table in `docs/widget.md`, in English.
pub const fn phase_explanation(phase: SessionPhase) -> &'static str {
    match phase {
        SessionPhase::Idle => "The session has started and no turn has begun yet.",
        SessionPhase::Planning => {
            "The session is in plan mode: it is working out what to do rather than doing it."
        }
        SessionPhase::Executing => "The main agent is running a turn.",
        SessionPhase::WaitingForChildren => {
            "The turn has finished, and a subagent it started is still running."
        }
        SessionPhase::WaitingForUser => {
            "The turn has stopped until you answer — a permission request, a choice, or an MCP server's question."
        }
        SessionPhase::Completed => {
            "The last turn finished, and the session is waiting for what you say next."
        }
        SessionPhase::RateLimited => {
            "The provider stopped the turn at a usage or rate limit. The session is inactive until work resumes."
        }
        SessionPhase::Failed => "A tool or the agent itself ended with an error.",
        SessionPhase::TerminalClosed => {
            "The terminal the session ran in was closed, and the agent did not exit. A click on the row asks whether to end it."
        }
        SessionPhase::Disconnected => {
            "Nothing has arrived for a long time and nothing can confirm what the session is doing. Reversible: the next event brings the session back."
        }
        SessionPhase::SessionClosed => {
            "The end is confirmed: the session was ended, its process exited, or the application it ran in quit."
        }
    }
}

// MARK: - What else a look names

spelled! {
    /// What the widget's panel is made of.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
    pub enum WidgetMaterial {
        /// Liquid Glass carrying the chosen colour. The default where the system has it.
        Glass = "glass",
        /// Liquid Glass that lets more of the desktop through.
        ClearGlass = "clearGlass",
        /// The frosted material of a system without Liquid Glass.
        Frosted = "frosted",
        /// The chosen colour and nothing behind it.
        Solid = "solid",
    }
}

impl WidgetMaterial {
    pub const fn title(self) -> &'static str {
        match self {
            Self::Glass => "Glass",
            Self::ClearGlass => "Clear glass",
            Self::Frosted => "Frosted",
            Self::Solid => "Solid",
        }
    }

    pub const fn needs_liquid_glass(self) -> bool {
        matches!(self, Self::Glass | Self::ClearGlass)
    }

    /// What is drawn: glass asked for where there is none is frosted. Whether the system has
    /// it is the shell's to say.
    #[must_use]
    pub const fn drawn(self, system_has_liquid_glass: bool) -> Self {
        if self.needs_liquid_glass() && !system_has_liquid_glass {
            Self::Frosted
        } else {
            self
        }
    }

    /// What is drawn when the person has asked the system to reduce transparency: the colour
    /// alone. The text is drawn for this, not for the material that was chosen: on a solid
    /// colour, text for glass may not be readable.
    #[must_use]
    pub const fn drawn_with(
        self,
        system_has_liquid_glass: bool,
        reduces_transparency: bool,
    ) -> Self {
        if reduces_transparency {
            Self::Solid
        } else {
            self.drawn(system_has_liquid_glass)
        }
    }
}

spelled! {
    /// What colours the menu's session lines: the state's colour, or the line's own lamp.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
    pub enum MenuColors {
        State = "state",
        Lamp = "lamp",
    }
}

spelled! {
    /// How the menu's session lines move: not at all, as their state, or as their lamp.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
    pub enum MenuMotion {
        Still = "none",
        State = "state",
        Lamp = "lamp",
    }
}

spelled! {
    /// The widget's other marks.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
    pub enum ThemeRole {
        /// A timer on a session that has gone quiet, and one silent too long.
        TimerQuiet = "timerQuiet",
        TimerStale = "timerStale",
        /// The outline that flashes when the widget is shown.
        Highlight = "highlight",
        /// Text on a light background; secondary text on a light and on a dark one.
        Ink = "ink",
        InkSecondaryOnLight = "inkSecondaryOnLight",
        InkSecondaryOnDark = "inkSecondaryOnDark",
        /// The mark on a session the app is no longer sure about.
        WarningOnLight = "warningOnLight",
        WarningOnDark = "warningOnDark",
        /// What text on glass is drawn for, in light and in dark mode.
        GlassLight = "glassLight",
        GlassDark = "glassDark",
    }
}

impl ThemeRole {
    pub const fn title(self) -> &'static str {
        match self {
            Self::TimerQuiet => "Timer, quiet",
            Self::TimerStale => "Timer, silent too long",
            Self::Highlight => "Highlight outline",
            Self::Ink => "Text on light",
            Self::InkSecondaryOnLight => "Secondary text on light",
            Self::InkSecondaryOnDark => "Secondary text on dark",
            Self::WarningOnLight => "Warning on light",
            Self::WarningOnDark => "Warning on dark",
            Self::GlassLight => "Glass, light mode",
            Self::GlassDark => "Glass, dark mode",
        }
    }

    /// The built-in theme's colour for the mark.
    pub const fn default_colour(self) -> &'static str {
        match self {
            Self::TimerQuiet => "#FFD60A",
            Self::TimerStale | Self::Highlight => "#FF9F0A",
            Self::Ink => "#222933",
            Self::InkSecondaryOnLight => "#5C6774",
            Self::InkSecondaryOnDark => "#FFFFFFAD",
            Self::WarningOnLight => "#C18300",
            Self::WarningOnDark => "#FFD05B",
            Self::GlassLight => "#F1F5FB",
            Self::GlassDark => "#2C3036",
        }
    }
}

spelled! {
    /// Which look of the theme is drawn: the system's choice, or one of the two.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
    pub enum ThemeMode {
        Auto = "auto",
        Light = "light",
        Dark = "dark",
    }
}

impl ThemeMode {
    pub const fn title(self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::Light => "Light",
            Self::Dark => "Dark",
        }
    }
}

/// A state's own colour in the built-in theme. A closed state is drawn nowhere (ADR-0002);
/// Swift has no colour of its own for it, and where one is asked for it draws quiet's — so
/// does this.
pub const fn default_attention_colour(attention: SessionAttention) -> &'static str {
    match attention {
        SessionAttention::NeedsPerson => "#FF9F0A",
        SessionAttention::Working => "#0A85FF",
        SessionAttention::Done => "#30D159",
        SessionAttention::Quiet | SessionAttention::Closed => "#9E9E9E",
    }
}

/// The rhythm the menu bar's grid breathes at by default, in seconds.
pub const MARK_CYCLE: f64 = 1.4;

/// How a state's mark moves in the built-in theme: needs you and working breathe, done and
/// idle hold still. A closed state has no entry.
pub fn default_mark_motion(attention: SessionAttention) -> Option<Motion> {
    let motion = match attention {
        SessionAttention::NeedsPerson | SessionAttention::Working => LampMotion::Dim,
        SessionAttention::Done | SessionAttention::Quiet => LampMotion::Steady,
        SessionAttention::Closed => return None,
    };
    Some(Motion {
        motion: motion.name().to_owned(),
        fade_to: DEFAULT_FADE_TO.to_owned(),
        cycle: MARK_CYCLE,
    })
}

/// How much of the panel's colour is drawn by default, and what it is held to: not zero, for an
/// invisible widget cannot be found again by the person who made it invisible.
pub const DEFAULT_OPACITY: f64 = 0.82;
pub const OPACITY_RANGE: RangeInclusive<f64> = 0.05..=1.0;

// MARK: - The theme

/// The built-in theme's name. It lives in the code and is never written.
pub const STANDARD_NAME: &str = "Default";
/// The name of a theme whose file gives none.
pub const UNTITLED_NAME: &str = "Untitled Theme";

#[derive(Debug, Clone, PartialEq)]
pub struct Theme {
    pub name: String,
    pub light: Look,
    pub dark: Look,
    pub timing: Timing,
}

/// One mode's half of a theme, field by field as the file holds it. The dictionaries are
/// keyed by spelling, so a key this version does not know is kept, and each one is the file's
/// whole: a dictionary the file gives replaces the built-in one, and a key it leaves out falls
/// back where the key is read.
#[derive(Debug, Clone, PartialEq)]
pub struct Look {
    /// `#RRGGBB`.
    pub background: String,
    /// As `WidgetMaterial` spells it.
    pub material: String,
    pub opacity: f64,
    /// By phase.
    pub lamps: BTreeMap<String, Lamp>,
    /// Each state's own colour: the menu bar's marks, the menu's, and the counter of hidden
    /// sessions that need you.
    pub attention: BTreeMap<String, String>,
    /// A state that takes its colour from a lamp instead: state → phase, or `mostSessions`.
    pub attention_lamps: BTreeMap<String, String>,
    /// How each state's mark moves, in the menu bar's grid and in the menu.
    pub attention_motion: BTreeMap<String, Motion>,
    /// The widget's other marks, by `ThemeRole`.
    pub colors: BTreeMap<String, String>,
    pub menu: Menu,
    pub sphere: Sphere,
}

/// A lamp as the file holds it: one value, so a lamp missing a field is a file that is not
/// read.
#[derive(Debug, Clone, PartialEq)]
pub struct Lamp {
    pub color: String,
    pub motion: String,
    pub fade_to: String,
    pub cycle: f64,
}

/// A mark's movement as the file holds it: `steady`, `dim` or `gradient`, the colour a
/// `gradient` goes to, and one full round trip in seconds.
#[derive(Debug, Clone, PartialEq)]
pub struct Motion {
    pub motion: String,
    pub fade_to: String,
    pub cycle: f64,
}

/// What colours the menu's session lines and how they move, as `MenuColors` and `MenuMotion`
/// spell it.
#[derive(Debug, Clone, PartialEq)]
pub struct Menu {
    pub colors: String,
    pub motion: String,
}

impl Default for Menu {
    fn default() -> Self {
        Self {
            colors: MenuColors::State.name().to_owned(),
            motion: MenuMotion::Still.name().to_owned(),
        }
    }
}

/// The sphere's own movements; the defaults are the ones ADR-0015 records.
#[derive(Debug, Clone, PartialEq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "the four switches of the file's sphere block, a field each as the file has them"
)]
pub struct Sphere {
    /// A halo in the colour of the most important state the sphere holds.
    pub halo: bool,
    /// Whether the halo breathes while a session needs you, and over how long.
    pub halo_breathes: bool,
    pub halo_cycle: f64,
    /// The colours swaying under the light while anything works or needs you.
    pub sway: bool,
    pub sway_degrees: f64,
    pub sway_cycle: f64,
    /// One swell when a count changes, and how much larger it gets.
    pub swell: bool,
    pub swell_seconds: f64,
    pub swell_scale: f64,
    /// The halo's size and strength, and how far it breathes.
    pub halo_radius: f64,
    pub halo_opacity: f64,
    pub halo_breath_low: f64,
    pub halo_breath_high: f64,
}

impl Default for Sphere {
    fn default() -> Self {
        Self {
            halo: true,
            halo_breathes: true,
            halo_cycle: 4.0,
            sway: true,
            sway_degrees: 35.0,
            sway_cycle: 7.0,
            swell: true,
            swell_seconds: 1.6,
            swell_scale: 1.08,
            halo_radius: 2.5,
            halo_opacity: 0.6,
            halo_breath_low: 0.3,
            halo_breath_high: 0.95,
        }
    }
}

pub const HALO_CYCLE_RANGE: RangeInclusive<f64> = 1.0..=10.0;
pub const SWAY_DEGREES_RANGE: RangeInclusive<f64> = 5.0..=90.0;
pub const SWAY_CYCLE_RANGE: RangeInclusive<f64> = 2.0..=20.0;
pub const SWELL_SECONDS_RANGE: RangeInclusive<f64> = 0.4..=4.0;
pub const SWELL_SCALE_RANGE: RangeInclusive<f64> = 1.0..=1.3;
pub const HALO_RADIUS_RANGE: RangeInclusive<f64> = 0.5..=6.0;
pub const FRACTION_RANGE: RangeInclusive<f64> = 0.0..=1.0;

impl Sphere {
    /// Every number held inside the range the editor offers, whatever a file says.
    #[must_use]
    pub fn clamped(&self) -> Self {
        let standard = Self::default();
        Self {
            halo_cycle: clamped_or(self.halo_cycle, &HALO_CYCLE_RANGE, standard.halo_cycle),
            sway_degrees: clamped_or(
                self.sway_degrees,
                &SWAY_DEGREES_RANGE,
                standard.sway_degrees,
            ),
            sway_cycle: clamped_or(self.sway_cycle, &SWAY_CYCLE_RANGE, standard.sway_cycle),
            swell_seconds: clamped_or(
                self.swell_seconds,
                &SWELL_SECONDS_RANGE,
                standard.swell_seconds,
            ),
            swell_scale: clamped_or(self.swell_scale, &SWELL_SCALE_RANGE, standard.swell_scale),
            halo_radius: clamped_or(self.halo_radius, &HALO_RADIUS_RANGE, standard.halo_radius),
            halo_opacity: clamped_or(self.halo_opacity, &FRACTION_RANGE, standard.halo_opacity),
            halo_breath_low: clamped_or(
                self.halo_breath_low,
                &FRACTION_RANGE,
                standard.halo_breath_low,
            ),
            halo_breath_high: clamped_or(
                self.halo_breath_high,
                &FRACTION_RANGE,
                standard.halo_breath_high,
            ),
            ..self.clone()
        }
    }
}

impl Look {
    /// The built-in look over this background: every other field the built-in theme's.
    fn standard_over(background: &str) -> Self {
        Self {
            background: background.to_owned(),
            material: WidgetMaterial::Glass.name().to_owned(),
            opacity: DEFAULT_OPACITY,
            lamps: default_lamps(),
            attention: SessionAttention::COUNTED
                .into_iter()
                .map(|state| {
                    (
                        state.name().to_owned(),
                        default_attention_colour(state).to_owned(),
                    )
                })
                .collect(),
            attention_lamps: BTreeMap::new(),
            attention_motion: SessionAttention::COUNTED
                .into_iter()
                .filter_map(|state| Some((state.name().to_owned(), default_mark_motion(state)?)))
                .collect(),
            colors: ThemeRole::ALL
                .into_iter()
                .map(|role| (role.name().to_owned(), role.default_colour().to_owned()))
                .collect(),
            menu: Menu::default(),
            sphere: Sphere::default(),
        }
    }
}

/// Every phase's lamp as the built-in theme holds it.
pub fn default_lamps() -> BTreeMap<String, Lamp> {
    SessionPhase::ALL
        .into_iter()
        .map(|phase| {
            (
                phase.name().to_owned(),
                Lamp::from(&default_lamp_style(phase)),
            )
        })
        .collect()
}

impl From<&LampStyle> for Lamp {
    /// A style as a file keeps it: each colour `#RRGGBB`, as Swift writes one.
    fn from(style: &LampStyle) -> Self {
        Self {
            color: rgb_hex(&style.color).unwrap_or_else(|| DEFAULT_FADE_TO.to_owned()),
            motion: style.motion.name().to_owned(),
            fade_to: rgb_hex(&style.fade_to).unwrap_or_else(|| DEFAULT_FADE_TO.to_owned()),
            cycle: style.cycle,
        }
    }
}

impl Theme {
    /// The built-in theme.
    pub fn standard() -> Self {
        Self {
            name: STANDARD_NAME.to_owned(),
            light: Look::standard_over("#E3EAF2"),
            dark: Look::standard_over("#006996"),
            timing: Timing::default(),
        }
    }

    pub const fn look(&self, dark: bool) -> &Look {
        if dark { &self.dark } else { &self.light }
    }
}

// MARK: - Timing

/// The numbers behind how things move and fade, the same in light and dark, in the groups the
/// settings window's Timing page shows.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Timing {
    pub widget: WidgetTiming,
    pub menu_bar: MenuBarTiming,
    pub dot: DotTiming,
}

#[derive(Debug, Clone, PartialEq)]
pub struct WidgetTiming {
    /// The outline flashed when the widget is shown: for how long, each pulse, how faint.
    pub highlight_seconds: f64,
    pub highlight_pulse_seconds: f64,
    pub highlight_pulse_low: f64,
    /// How long the pointer rests on a row before its card opens.
    pub hover_card_delay: f64,
    /// How long a row takes to reach its new place, and the order example's step.
    pub row_move_seconds: f64,
    pub order_example_step: f64,
    /// How far a dimming lamp fades: a disc, and a ring, which needs more to register.
    pub lamp_dim_disc: f64,
    pub lamp_dim_ring: f64,
    /// The wash under a hovered row, on a light and on a dark background.
    pub hover_wash_light: f64,
    pub hover_wash_dark: f64,
    /// The border of the hidden-sessions counter while one of them needs you, and otherwise.
    pub counter_border: f64,
    pub counter_border_quiet: f64,
    /// How strongly the theme's colour tints glass; clear glass takes half.
    pub glass_tint: f64,
}

impl Default for WidgetTiming {
    fn default() -> Self {
        Self {
            highlight_seconds: 5.0,
            highlight_pulse_seconds: 0.5,
            highlight_pulse_low: 0.2,
            hover_card_delay: 0.5,
            row_move_seconds: 0.45,
            order_example_step: 2.0,
            lamp_dim_disc: 0.55,
            lamp_dim_ring: 0.3,
            hover_wash_light: 0.08,
            hover_wash_dark: 0.12,
            counter_border: 0.6,
            counter_border_quiet: 0.25,
            glass_tint: 0.5,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct MenuBarTiming {
    /// What an empty mark is drawn at.
    pub empty_mark: f64,
    /// How far a dimming mark fades: needs you, and every other state.
    pub dim_needs_you: f64,
    pub dim_others: f64,
}

impl Default for MenuBarTiming {
    fn default() -> Self {
        Self {
            empty_mark: 0.4,
            dim_needs_you: 0.65,
            dim_others: 0.45,
        }
    }
}

/// Where the waiting beacon stands.
#[derive(Debug, Clone, PartialEq)]
pub struct DotTiming {
    pub ring_diameter: f64,
    pub inset: f64,
    pub corner: String,
}

pub const TOP_RIGHT: &str = "topRight";
pub const TOP_LEFT: &str = "topLeft";

impl Default for DotTiming {
    fn default() -> Self {
        Self {
            ring_diameter: 24.0,
            inset: 28.0,
            corner: TOP_RIGHT.to_owned(),
        }
    }
}

impl DotTiming {
    /// Anything but the top left corner is the top right.
    pub fn is_on_the_right(&self) -> bool {
        self.corner != TOP_LEFT
    }
}

/// What a number on the Timing page is counted in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimingUnit {
    Seconds,
    Fraction,
    Points,
}

/// One number the Timing page offers: its title, its key in the file, the range a file is held
/// to and its unit.
#[derive(Debug, Clone)]
pub struct TimingField<Group> {
    pub title: &'static str,
    pub key: &'static str,
    pub range: RangeInclusive<f64>,
    pub unit: TimingUnit,
    pub get: fn(&Group) -> f64,
    pub set: fn(&mut Group, f64),
}

macro_rules! fields {
    ($group:ty: $(($title:literal, $key:literal, $field:ident, $range:expr, $unit:ident),)+) => {
        vec![$(TimingField::<$group> {
            title: $title,
            key: $key,
            range: $range,
            unit: TimingUnit::$unit,
            get: |group| group.$field,
            set: |group, value| group.$field = value,
        },)+]
    };
}

impl WidgetTiming {
    pub fn fields() -> Vec<TimingField<Self>> {
        fields!(Self:
            ("Highlight lasts", "highlightSeconds", highlight_seconds, 1.0..=15.0, Seconds),
            ("Highlight pulse", "highlightPulseSeconds", highlight_pulse_seconds, 0.2..=2.0, Seconds),
            ("Highlight fades to", "highlightPulseLow", highlight_pulse_low, 0.0..=1.0, Fraction),
            ("Row card opens after", "hoverCardDelay", hover_card_delay, 0.0..=3.0, Seconds),
            ("Row moves in", "rowMoveSeconds", row_move_seconds, 0.1..=2.0, Seconds),
            ("Order example changes every", "orderExampleStep", order_example_step, 1.0..=6.0, Seconds),
            ("Dimming disc lamp fades to", "lampDimDisc", lamp_dim_disc, 0.0..=1.0, Fraction),
            ("Dimming ring lamp fades to", "lampDimRing", lamp_dim_ring, 0.0..=1.0, Fraction),
            ("Hovered row wash, light", "hoverWashLight", hover_wash_light, 0.0..=0.5, Fraction),
            ("Hovered row wash, dark", "hoverWashDark", hover_wash_dark, 0.0..=0.5, Fraction),
            ("Counter border, needs you", "counterBorder", counter_border, 0.0..=1.0, Fraction),
            ("Counter border, otherwise", "counterBorderQuiet", counter_border_quiet, 0.0..=1.0, Fraction),
            ("Glass tint", "glassTint", glass_tint, 0.0..=1.0, Fraction),
        )
    }
}

impl MenuBarTiming {
    pub fn fields() -> Vec<TimingField<Self>> {
        fields!(Self:
            ("Empty mark", "emptyMark", empty_mark, 0.0..=1.0, Fraction),
            ("Needs You dims by", "dimNeedsYou", dim_needs_you, 0.0..=1.0, Fraction),
            ("Other states dim by", "dimOthers", dim_others, 0.0..=1.0, Fraction),
        )
    }
}

impl DotTiming {
    pub fn fields() -> Vec<TimingField<Self>> {
        fields!(Self:
            ("Ring diameter", "ringDiameter", ring_diameter, 20.0..=34.0, Points),
            ("Distance from the side", "inset", inset, 0.0..=80.0, Points),
        )
    }
}

/// Each field held to its range, or the default for a number that is not one.
fn clamp_fields<Group: Clone>(
    group: &Group,
    standard: &Group,
    fields: &[TimingField<Group>],
) -> Group {
    let mut clamped = group.clone();
    for field in fields {
        (field.set)(
            &mut clamped,
            clamped_or((field.get)(group), &field.range, (field.get)(standard)),
        );
    }
    clamped
}

impl Timing {
    /// Every number held to the range the Timing page offers, and the beacon in one of its two
    /// corners: what the drawings read.
    #[must_use]
    pub fn clamped(&self) -> Self {
        let mut dot = clamp_fields(&self.dot, &DotTiming::default(), &DotTiming::fields());
        if self.dot.is_on_the_right() {
            TOP_RIGHT
        } else {
            TOP_LEFT
        }
        .clone_into(&mut dot.corner);
        Self {
            widget: clamp_fields(
                &self.widget,
                &WidgetTiming::default(),
                &WidgetTiming::fields(),
            ),
            menu_bar: clamp_fields(
                &self.menu_bar,
                &MenuBarTiming::default(),
                &MenuBarTiming::fields(),
            ),
            dot,
        }
    }
}

// MARK: - Reading a theme file

/// Why a theme file is not read. In words it is `sentence`; Swift shows Foundation's sentence
/// instead where its own reading of the file refuses it too.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ThemeRefusal {
    /// The bytes are not JSON.
    NotJson,
    /// A value the theme cannot do without is not there, or is `null`: a lamp's field, a
    /// dictionary's value, a look written as `null`.
    Missing { at: String },
    /// A value of the wrong kind: a word where a number goes, a list where an object does.
    WrongKind { at: String },
}

impl ThemeRefusal {
    /// The refusal in words: both shells show it, Swift where Foundation has no sentence of its
    /// own for the file (`theme_store_bridge` sends it beside the kind and the place), Windows,
    /// which has none, always.
    pub fn sentence(&self) -> String {
        let place = |at: &str| {
            if at.is_empty() {
                "A value".to_owned()
            } else {
                at.to_owned()
            }
        };
        match self {
            Self::NotJson => "The file is not JSON.".to_owned(),
            Self::Missing { at } => format!("{} is missing.", place(at)),
            Self::WrongKind { at } => {
                format!("{} is not the kind of value a theme has there.", place(at))
            }
        }
    }
}

type Read<T> = Result<T, ThemeRefusal>;

/// One object of the file, and where in the file it is, for the refusal that names it.
struct Fields<'a> {
    fields: &'a BTreeMap<String, JsonValue>,
    at: String,
}

impl<'a> Fields<'a> {
    fn of(value: &'a JsonValue, at: String) -> Read<Self> {
        match value {
            JsonValue::Object(fields) => Ok(Self { fields, at }),
            JsonValue::Null => Err(ThemeRefusal::Missing { at }),
            _ => Err(ThemeRefusal::WrongKind { at }),
        }
    }

    fn path(&self, key: &str) -> String {
        if self.at.is_empty() {
            key.to_owned()
        } else {
            format!("{}.{key}", self.at)
        }
    }

    /// The value under `key`, unless the file leaves it out or writes `null`: both read as
    /// left out, as Swift's `decodeIfPresent` reads them.
    fn present(&self, key: &str) -> Option<&'a JsonValue> {
        self.fields
            .get(key)
            .filter(|value| !matches!(value, JsonValue::Null))
    }

    fn number_or(&self, key: &str, fallback: f64) -> Read<f64> {
        self.present(key)
            .map_or(Ok(fallback), |value| number(value, self.path(key)))
    }

    fn text_or(&self, key: &str, fallback: &str) -> Read<String> {
        self.present(key).map_or_else(
            || Ok(fallback.to_owned()),
            |value| text(value, self.path(key)),
        )
    }

    fn flag_or(&self, key: &str, fallback: bool) -> Read<bool> {
        match self.present(key) {
            None => Ok(fallback),
            Some(JsonValue::Bool(flag)) => Ok(*flag),
            Some(_) => Err(ThemeRefusal::WrongKind { at: self.path(key) }),
        }
    }

    /// A field a value cannot do without: left out, it makes the file unreadable.
    fn required(&self, key: &str) -> Read<&'a JsonValue> {
        self.fields
            .get(key)
            .ok_or_else(|| ThemeRefusal::Missing { at: self.path(key) })
    }

    /// A group of the file, or `fallback` when the file leaves it out.
    fn group_or<T>(
        &self,
        key: &str,
        fallback: T,
        read: impl FnOnce(&Fields<'a>) -> Read<T>,
    ) -> Read<T> {
        self.present(key).map_or(Ok(fallback), |value| {
            read(&Fields::of(value, self.path(key))?)
        })
    }

    /// A dictionary of the file, whole, or `fallback` when the file leaves it out.
    fn map_or<T>(
        &self,
        key: &str,
        fallback: &BTreeMap<String, T>,
        read: impl Fn(&'a JsonValue, String) -> Read<T>,
    ) -> Read<BTreeMap<String, T>>
    where
        T: Clone,
    {
        let Some(value) = self.present(key) else {
            return Ok(fallback.clone());
        };
        let map = Fields::of(value, self.path(key))?;
        map.fields
            .iter()
            .map(|(name, entry)| Ok((name.clone(), read(entry, map.path(name))?)))
            .collect()
    }
}

/// A number where one must be: `null` is no number, and neither is anything else.
fn number(value: &JsonValue, at: String) -> Read<f64> {
    match value {
        JsonValue::Number(number) => Ok(*number),
        JsonValue::Null => Err(ThemeRefusal::Missing { at }),
        _ => Err(ThemeRefusal::WrongKind { at }),
    }
}

fn text(value: &JsonValue, at: String) -> Read<String> {
    match value {
        JsonValue::String(text) => Ok(text.clone()),
        JsonValue::Null => Err(ThemeRefusal::Missing { at }),
        _ => Err(ThemeRefusal::WrongKind { at }),
    }
}

/// A theme from a file's bytes.
///
/// A key written twice keeps its first value, as every JSON Swift decodes does. `theme_file`
/// writes it back.
///
/// # Errors
///
/// Why the file is not a theme: not JSON, a value missing that a theme cannot do without, or
/// one of the wrong kind.
pub fn read_theme(bytes: &[u8]) -> Read<Theme> {
    let value: JsonValue = serde_json::from_slice(without_byte_order_mark(bytes))
        .map_err(|_| ThemeRefusal::NotJson)?;
    let file = Fields::of(&value, String::new())?;
    let standard = Theme::standard();
    Ok(Theme {
        name: file.text_or("name", UNTITLED_NAME)?,
        light: read_look_or(&file, "light", standard.light)?,
        dark: read_look_or(&file, "dark", standard.dark)?,
        timing: file.group_or("timing", Timing::default(), read_timing)?,
    })
}

/// A look the file leaves out is the built-in one. One it writes as `null` is not left out —
/// Swift asks whether the key is there, not whether it holds a value — and is not a look.
fn read_look_or(file: &Fields<'_>, key: &str, standard: Look) -> Read<Look> {
    match file.fields.get(key) {
        None => Ok(standard),
        Some(value) => read_look(&Fields::of(value, file.path(key))?, standard),
    }
}

fn read_look(look: &Fields<'_>, defaults: Look) -> Read<Look> {
    Ok(Look {
        background: look.text_or("background", &defaults.background)?,
        material: look.text_or("material", &defaults.material)?,
        opacity: look.number_or("opacity", defaults.opacity)?,
        lamps: look.map_or("lamps", &defaults.lamps, read_lamp)?,
        attention: look.map_or("attention", &defaults.attention, text)?,
        attention_lamps: look.map_or("attentionLamps", &defaults.attention_lamps, text)?,
        attention_motion: look.map_or(
            "attentionMotion",
            &defaults.attention_motion,
            read_motion,
        )?,
        colors: look.map_or("colors", &defaults.colors, text)?,
        menu: look.group_or("menu", defaults.menu, |menu| {
            let standard = Menu::default();
            Ok(Menu {
                colors: menu.text_or("colors", &standard.colors)?,
                motion: menu.text_or("motion", &standard.motion)?,
            })
        })?,
        sphere: look.group_or("sphere", defaults.sphere, read_sphere)?,
    })
}

/// Every field, or no lamp.
fn read_lamp(value: &JsonValue, at: String) -> Read<Lamp> {
    let lamp = Fields::of(value, at)?;
    Ok(Lamp {
        color: text(lamp.required("color")?, lamp.path("color"))?,
        motion: text(lamp.required("motion")?, lamp.path("motion"))?,
        fade_to: text(lamp.required("fadeTo")?, lamp.path("fadeTo"))?,
        cycle: number(lamp.required("cycle")?, lamp.path("cycle"))?,
    })
}

fn read_motion(value: &JsonValue, at: String) -> Read<Motion> {
    let motion = Fields::of(value, at)?;
    Ok(Motion {
        motion: motion.text_or("motion", LampMotion::Steady.name())?,
        fade_to: motion.text_or("fadeTo", DEFAULT_FADE_TO)?,
        cycle: motion.number_or("cycle", MARK_CYCLE)?,
    })
}

fn read_sphere(sphere: &Fields<'_>) -> Read<Sphere> {
    let standard = Sphere::default();
    Ok(Sphere {
        halo: sphere.flag_or("halo", standard.halo)?,
        halo_breathes: sphere.flag_or("haloBreathes", standard.halo_breathes)?,
        halo_cycle: sphere.number_or("haloCycle", standard.halo_cycle)?,
        sway: sphere.flag_or("sway", standard.sway)?,
        sway_degrees: sphere.number_or("swayDegrees", standard.sway_degrees)?,
        sway_cycle: sphere.number_or("swayCycle", standard.sway_cycle)?,
        swell: sphere.flag_or("swell", standard.swell)?,
        swell_seconds: sphere.number_or("swellSeconds", standard.swell_seconds)?,
        swell_scale: sphere.number_or("swellScale", standard.swell_scale)?,
        halo_radius: sphere.number_or("haloRadius", standard.halo_radius)?,
        halo_opacity: sphere.number_or("haloOpacity", standard.halo_opacity)?,
        halo_breath_low: sphere.number_or("haloBreathLow", standard.halo_breath_low)?,
        halo_breath_high: sphere.number_or("haloBreathHigh", standard.halo_breath_high)?,
    })
}

/// Each group's numbers by the keys of the Timing page's table.
fn read_group<Group: Default>(group: &Fields<'_>, fields: &[TimingField<Group>]) -> Read<Group> {
    let standard = Group::default();
    let mut read = Group::default();
    for field in fields {
        (field.set)(
            &mut read,
            group.number_or(field.key, (field.get)(&standard))?,
        );
    }
    Ok(read)
}

fn read_timing(timing: &Fields<'_>) -> Read<Timing> {
    Ok(Timing {
        widget: timing.group_or("widget", WidgetTiming::default(), |group| {
            read_group(group, &WidgetTiming::fields())
        })?,
        menu_bar: timing.group_or("menuBar", MenuBarTiming::default(), |group| {
            read_group(group, &MenuBarTiming::fields())
        })?,
        dot: timing.group_or("dot", DotTiming::default(), |group| {
            let mut dot = read_group(group, &DotTiming::fields())?;
            dot.corner = group.text_or("corner", TOP_RIGHT)?;
            Ok(dot)
        })?,
    })
}

// MARK: - Writing

/// The bytes of a theme's file, as Swift's `ThemeStore.encode` writes them
/// (`Fixtures/Themes/written-*.json`): every key, sorted, numbers as `JSONEncoder` writes them.
/// Nothing is held to a range: a theme read and written again is the same theme. `None` only for
/// a number that is not finite, which no file read holds.
pub fn theme_file(theme: &Theme) -> Option<Vec<u8>> {
    crate::agent_install::configuration_file(&theme_value(theme))
}

pub(crate) fn theme_value(theme: &Theme) -> JsonValue {
    JsonValue::object([
        ("name", JsonValue::string(&theme.name)),
        ("light", look_value(&theme.light)),
        ("dark", look_value(&theme.dark)),
        ("timing", timing_value(&theme.timing)),
    ])
}

pub(crate) fn look_value(look: &Look) -> JsonValue {
    JsonValue::object([
        ("background", JsonValue::string(&look.background)),
        ("material", JsonValue::string(&look.material)),
        ("opacity", JsonValue::Number(look.opacity)),
        ("lamps", map_value(&look.lamps, lamp_value)),
        (
            "attention",
            map_value(&look.attention, |text| JsonValue::string(text)),
        ),
        (
            "attentionLamps",
            map_value(&look.attention_lamps, |text| JsonValue::string(text)),
        ),
        (
            "attentionMotion",
            map_value(&look.attention_motion, motion_value),
        ),
        (
            "colors",
            map_value(&look.colors, |text| JsonValue::string(text)),
        ),
        (
            "menu",
            JsonValue::object([
                ("colors", JsonValue::string(&look.menu.colors)),
                ("motion", JsonValue::string(&look.menu.motion)),
            ]),
        ),
        ("sphere", sphere_value(&look.sphere)),
    ])
}

fn map_value<Item>(map: &BTreeMap<String, Item>, value: impl Fn(&Item) -> JsonValue) -> JsonValue {
    JsonValue::Object(
        map.iter()
            .map(|(key, item)| (key.clone(), value(item)))
            .collect(),
    )
}

fn lamp_value(lamp: &Lamp) -> JsonValue {
    JsonValue::object([
        ("color", JsonValue::string(&lamp.color)),
        ("motion", JsonValue::string(&lamp.motion)),
        ("fadeTo", JsonValue::string(&lamp.fade_to)),
        ("cycle", JsonValue::Number(lamp.cycle)),
    ])
}

fn motion_value(motion: &Motion) -> JsonValue {
    JsonValue::object([
        ("motion", JsonValue::string(&motion.motion)),
        ("fadeTo", JsonValue::string(&motion.fade_to)),
        ("cycle", JsonValue::Number(motion.cycle)),
    ])
}

fn sphere_value(sphere: &Sphere) -> JsonValue {
    JsonValue::object([
        ("halo", JsonValue::Bool(sphere.halo)),
        ("haloBreathes", JsonValue::Bool(sphere.halo_breathes)),
        ("haloCycle", JsonValue::Number(sphere.halo_cycle)),
        ("sway", JsonValue::Bool(sphere.sway)),
        ("swayDegrees", JsonValue::Number(sphere.sway_degrees)),
        ("swayCycle", JsonValue::Number(sphere.sway_cycle)),
        ("swell", JsonValue::Bool(sphere.swell)),
        ("swellSeconds", JsonValue::Number(sphere.swell_seconds)),
        ("swellScale", JsonValue::Number(sphere.swell_scale)),
        ("haloRadius", JsonValue::Number(sphere.halo_radius)),
        ("haloOpacity", JsonValue::Number(sphere.halo_opacity)),
        ("haloBreathLow", JsonValue::Number(sphere.halo_breath_low)),
        ("haloBreathHigh", JsonValue::Number(sphere.halo_breath_high)),
    ])
}

/// Each group's numbers by the keys of the Timing page's table, as `read_group` reads them.
fn group_value<Group>(group: &Group, fields: &[TimingField<Group>]) -> BTreeMap<String, JsonValue> {
    fields
        .iter()
        .map(|field| (field.key.to_owned(), JsonValue::Number((field.get)(group))))
        .collect()
}

pub(crate) fn timing_value(timing: &Timing) -> JsonValue {
    let mut dot = group_value(&timing.dot, &DotTiming::fields());
    dot.insert("corner".to_owned(), JsonValue::string(&timing.dot.corner));
    JsonValue::object([
        (
            "widget",
            JsonValue::Object(group_value(&timing.widget, &WidgetTiming::fields())),
        ),
        (
            "menuBar",
            JsonValue::Object(group_value(&timing.menu_bar, &MenuBarTiming::fields())),
        ),
        ("dot", JsonValue::Object(dot)),
    ])
}
