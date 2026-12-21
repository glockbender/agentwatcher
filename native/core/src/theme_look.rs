//! What a look of the theme decides: which colour each lamp, state and mark is drawn in and how
//! it moves, which states follow a lamp, which text stands out from the background, and what
//! the menu bar's cells are. In Swift the extension of `WidgetTheme.Look`, `LampScheme`, the
//! choices in `WidgetBackground`, `SessionAttention.accent` and `MenuBarIconCell.cells`.
//!
//! Swift reads the theme on screen and the sessions' phases from a global (`ThemeInUse`); here
//! they are arguments. A colour is the file's text and, read, always a colour: a spelling that
//! is not one falls back to the built-in theme's.

use std::collections::BTreeMap;

use crate::session::{SessionAttention, SessionAttentionCounts, SessionPhase, SessionSnapshot};
use crate::theme::{
    ANIMATION_CYCLE_RANGE, DEFAULT_FADE_TO, DEFAULT_OPACITY, LampMotion, LampStyle, Look,
    MARK_CYCLE, MenuBarTiming, MenuColors, MenuMotion, Motion, OPACITY_RANGE, Sphere, ThemeRole,
    WidgetMaterial, WidgetTiming, clamped_or, default_attention_colour, default_lamp_style,
    default_lamps, default_mark_motion, is_colour, rgb_hex, rgba_hex, same_rgb, srgb_bytes,
};

/// How many sessions are in each phase. A phase no session is in has no entry, so two counts
/// compare equal when the same sessions are in the same phases.
pub type PhaseCounts = BTreeMap<SessionPhase, usize>;

pub fn phase_counts(sessions: &[SessionSnapshot]) -> PhaseCounts {
    let mut counts = PhaseCounts::new();
    for session in sessions {
        *counts.entry(session.phase).or_default() += 1;
    }
    counts
}

/// Where a state's colour comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ColourSource {
    /// The state's own colour.
    Own,
    /// Always this phase's lamp.
    Lamp(SessionPhase),
    /// The lamp of the phase most of the state's sessions are in at the moment.
    MostSessions,
}

/// How `MostSessions` is spelled in a theme file.
pub const MOST_SESSIONS: &str = "mostSessions";

/// The phases whose lamp can stand for a state: the ones that count towards it, in their order.
pub fn phases_of(attention: SessionAttention) -> impl Iterator<Item = SessionPhase> {
    SessionPhase::ALL
        .into_iter()
        .filter(move |phase| phase.attention() == attention)
}

/// The lamp that stands for a state when it is told to take one: the phase a session in that
/// state is most often in.
pub const fn lead_phase(attention: SessionAttention) -> Option<SessionPhase> {
    match attention {
        SessionAttention::NeedsPerson => Some(SessionPhase::WaitingForUser),
        SessionAttention::Working => Some(SessionPhase::Executing),
        SessionAttention::Done => Some(SessionPhase::Completed),
        SessionAttention::Quiet => Some(SessionPhase::Idle),
        SessionAttention::Closed => None,
    }
}

/// The text a background takes and the colours of the marks drawn on it. The colours are the
/// theme's spellings; how strongly the hover wash lays the text colour over a row is a number,
/// and the wash itself the shell's.
#[derive(Debug, Clone, PartialEq)]
pub struct TextColours {
    /// Whether the text is dark: on a light background.
    pub dark_text: bool,
    pub text: String,
    pub secondary: String,
    pub warning: String,
    pub hover_wash: f64,
}

/// White, the text on a dark background.
pub const WHITE: &str = "#FFFFFF";
/// The widget's background where the theme's spelling of it is not a colour.
pub const DEFAULT_BACKGROUND: &str = "#006996";

/// Whether dark text stands out from this background more than white does, by the contrast
/// ratio WCAG defines against the two text colours the widget has. The dark one is the
/// built-in theme's ink: a theme's own ink does not move where the line falls. The line falls
/// at a relative luminance of 0.224 — `#828282` still takes white, `#838383` dark.
pub fn wants_dark_text(background: &str) -> bool {
    let luminance = relative_luminance(background);
    let against_white = 1.05 / (luminance + 0.05);
    let against_dark =
        (luminance + 0.05) / (relative_luminance(ThemeRole::Ink.default_colour()) + 0.05);
    against_dark > against_white
}

/// WCAG's relative luminance: the sRGB channels made linear, weighted the way the eye weighs
/// them. Alpha plays no part. What is not a colour counts as black, as in Swift.
fn relative_luminance(colour: &str) -> f64 {
    let Some([red, green, blue, _]) = srgb_bytes(colour) else {
        return 0.0;
    };
    let linear = |byte: u8| {
        let channel = f64::from(byte) / 255.0;
        if channel <= 0.04045 {
            channel / 12.92
        } else {
            ((channel + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * linear(red) + 0.7152 * linear(green) + 0.0722 * linear(blue)
}

impl Look {
    /// The colour of one of the widget's other marks: the file's, or the built-in one.
    pub fn color(&self, role: ThemeRole) -> String {
        self.colors
            .get(role.name())
            .filter(|spelling| is_colour(spelling))
            .map_or_else(|| role.default_colour().to_owned(), Clone::clone)
    }

    /// Kept with its alpha, which a mark may be drawn with. A colour that is not one changes
    /// nothing.
    pub fn set_color(&mut self, role: ThemeRole, colour: &str) {
        if let Some(spelling) = rgba_hex(colour) {
            self.colors.insert(role.name().to_owned(), spelling);
        }
    }
    /// A colour chosen where alpha cannot be, as in Windows' Color dialog: its red, green and
    /// blue, with the alpha the role has now (ADR-0064). A colour that is not one changes
    /// nothing.
    pub fn set_color_keeping_alpha(&mut self, role: ThemeRole, colour: &str) {
        let Some([red, green, blue, _]) = srgb_bytes(colour) else {
            return;
        };
        let alpha = srgb_bytes(&self.color(role)).map_or(u8::MAX, |[.., alpha]| alpha);
        self.set_color(role, &format!("#{red:02X}{green:02X}{blue:02X}{alpha:02X}"));
    }

    /// The state's own colour, whether or not it follows a lamp at the moment — what the editor
    /// shows under the switch, and what the state goes back to.
    pub fn own_accent(&self, attention: SessionAttention) -> String {
        self.attention
            .get(attention.name())
            .filter(|spelling| is_colour(spelling))
            .map_or_else(
                || default_attention_colour(attention).to_owned(),
                Clone::clone,
            )
    }

    pub fn set_own_accent(&mut self, attention: SessionAttention, colour: &str) {
        if let Some(spelling) = rgb_hex(colour) {
            self.attention.insert(attention.name().to_owned(), spelling);
        }
    }

    /// The state's colour as it is drawn: its lamp's when it follows one, its own otherwise.
    pub fn accent(&self, attention: SessionAttention, phases: &PhaseCounts) -> String {
        self.lamp_for(attention, phases).map_or_else(
            || self.own_accent(attention),
            |phase| self.lamp_style(phase).color,
        )
    }

    /// The colour of a state's mark wherever the app shows one: a closed state is drawn in
    /// quiet's (`SessionAttention.accent`).
    pub fn attention_accent(&self, attention: SessionAttention, phases: &PhaseCounts) -> String {
        let shown = if attention == SessionAttention::Closed {
            SessionAttention::Quiet
        } else {
            attention
        };
        self.accent(shown, phases)
    }

    /// What the file says the state's colour comes from. `mostSessions` for a state with no
    /// phases, and a phase of another state, read as its own colour.
    pub fn colour_source(&self, attention: SessionAttention) -> ColourSource {
        let stored = self.attention_lamps.get(attention.name());
        if stored.is_some_and(|name| name == MOST_SESSIONS) && phases_of(attention).next().is_some()
        {
            return ColourSource::MostSessions;
        }
        match stored.and_then(|name| SessionPhase::named(name)) {
            Some(phase) if phase.attention() == attention => ColourSource::Lamp(phase),
            _ => ColourSource::Own,
        }
    }

    /// A lamp of another state is refused, and the state keeps its own colour.
    pub fn set_colour_source(&mut self, attention: SessionAttention, source: ColourSource) {
        let stored = match source {
            ColourSource::Own => None,
            ColourSource::Lamp(phase) => {
                (phase.attention() == attention).then(|| phase.name().to_owned())
            }
            ColourSource::MostSessions => Some(MOST_SESSIONS.to_owned()),
        };
        match stored {
            Some(name) => self
                .attention_lamps
                .insert(attention.name().to_owned(), name),
            None => self.attention_lamps.remove(attention.name()),
        };
    }

    pub fn set_lamp(&mut self, attention: SessionAttention, phase: Option<SessionPhase>) {
        self.set_colour_source(
            attention,
            phase.map_or(ColourSource::Own, ColourSource::Lamp),
        );
    }

    /// The phase whose lamp the state takes its colour from now, if it takes one at all.
    ///
    /// For `MostSessions`, the phase most of the state's sessions are in. A tie goes to the
    /// state's lead phase, then to the phases in their order, and a state with no sessions
    /// takes its lead phase — it shows nowhere then, but its colour in the editor has to be one.
    pub fn lamp_for(
        &self,
        attention: SessionAttention,
        phases: &PhaseCounts,
    ) -> Option<SessionPhase> {
        match self.colour_source(attention) {
            ColourSource::Own => None,
            ColourSource::Lamp(phase) => Some(phase),
            ColourSource::MostSessions => {
                let count = |phase: SessionPhase| phases.get(&phase).copied().unwrap_or(0);
                let lead = lead_phase(attention);
                // The first of the most, as Swift's stable sort from most to fewest puts it.
                let mut top = None;
                for phase in phases_of(attention) {
                    if top.is_none_or(|best| count(phase) > count(best)) {
                        top = Some(phase);
                    }
                }
                let Some(top) = top else {
                    return lead;
                };
                match lead {
                    Some(lead) if count(lead) == count(top) => Some(lead),
                    _ => Some(top),
                }
            }
        }
    }

    pub fn menu_colors(&self) -> MenuColors {
        MenuColors::named(&self.menu.colors).unwrap_or(MenuColors::State)
    }

    pub fn set_menu_colors(&mut self, colors: MenuColors) {
        colors.name().clone_into(&mut self.menu.colors);
    }

    pub fn menu_motion(&self) -> MenuMotion {
        MenuMotion::named(&self.menu.motion).unwrap_or(MenuMotion::Still)
    }

    pub fn set_menu_motion(&mut self, motion: MenuMotion) {
        motion.name().clone_into(&mut self.menu.motion);
    }

    /// Whether every state shown in the menu bar takes a lamp's colour, and the menu's lines
    /// their own session's lamp: the one switch for a person who wants everything to match.
    pub fn follows_lamps(&self) -> bool {
        SessionAttention::COUNTED
            .into_iter()
            .all(|attention| self.colour_source(attention) != ColourSource::Own)
            && self.menu_colors() == MenuColors::Lamp
    }

    /// Turned on, every state that has its own colour takes the lamp most of its sessions are
    /// in; a lamp chosen by hand stays.
    pub fn set_follows_lamps(&mut self, follows: bool) {
        for attention in SessionAttention::COUNTED {
            if !follows {
                self.set_colour_source(attention, ColourSource::Own);
            } else if self.colour_source(attention) == ColourSource::Own {
                self.set_colour_source(attention, ColourSource::MostSessions);
            }
        }
        self.set_menu_colors(if follows {
            MenuColors::Lamp
        } else {
            MenuColors::State
        });
    }

    /// Whether any state's colour depends on which phases its sessions are in.
    pub fn depends_on_session_phases(&self) -> bool {
        SessionAttention::COUNTED
            .into_iter()
            .any(|attention| self.colour_source(attention) == ColourSource::MostSessions)
    }

    /// Whether sessions moving from one set of phases to another change a colour this look
    /// draws, which is what the menu bar's icon is redrawn for besides its counts.
    pub fn is_redrawn(&self, phases: &PhaseCounts, previous: &PhaseCounts) -> bool {
        self.depends_on_session_phases() && phases != previous
    }

    /// The state's mark as the grid and the menu draw it: its colour and how it moves.
    pub fn mark_style(&self, attention: SessionAttention, phases: &PhaseCounts) -> LampStyle {
        let stored = self
            .attention_motion
            .get(attention.name())
            .cloned()
            .or_else(|| default_mark_motion(attention));
        LampStyle {
            color: self.accent(attention, phases),
            motion: stored
                .as_ref()
                .and_then(|motion| LampMotion::named(&motion.motion))
                .unwrap_or(LampMotion::Steady),
            fade_to: stored
                .as_ref()
                .map(|motion| motion.fade_to.clone())
                .filter(|spelling| is_colour(spelling))
                .unwrap_or_else(|| DEFAULT_FADE_TO.to_owned()),
            cycle: clamped_or(
                stored.as_ref().map_or(MARK_CYCLE, |motion| motion.cycle),
                &ANIMATION_CYCLE_RANGE,
                MARK_CYCLE,
            ),
        }
    }

    /// Writes how the state's mark moves. Only the movement is kept: a mark's colour is the
    /// state's, set apart.
    pub fn set_mark_motion(
        &mut self,
        attention: SessionAttention,
        motion: LampMotion,
        fade_to: &str,
        cycle: f64,
    ) {
        self.attention_motion.insert(
            attention.name().to_owned(),
            Motion {
                motion: motion.name().to_owned(),
                fade_to: rgb_hex(fade_to).unwrap_or_else(|| DEFAULT_FADE_TO.to_owned()),
                cycle: clamped_or(cycle, &ANIMATION_CYCLE_RANGE, MARK_CYCLE),
            },
        );
    }

    /// Changes one thing about the state's mark and keeps the rest as this look has it — which
    /// matters when a change goes into both looks and they differ.
    pub fn change_mark_style(
        &mut self,
        attention: SessionAttention,
        change: impl FnOnce(&mut LampStyle),
    ) {
        // Without the sessions' phases: only the movement is written, never the colour.
        let mut style = self.mark_style(attention, &PhaseCounts::new());
        change(&mut style);
        self.set_mark_motion(attention, style.motion, &style.fade_to, style.cycle);
    }

    /// A menu line's mark, for a session in this phase: the colour and the movement the
    /// theme's `menu` block chooses between the state's and the session's own lamp.
    pub fn menu_mark_style(&self, phase: SessionPhase, phases: &PhaseCounts) -> LampStyle {
        let lamp = self.lamp_style(phase);
        let mut style = self.mark_style(phase.attention(), phases);
        if self.menu_colors() == MenuColors::Lamp {
            style.color.clone_from(&lamp.color);
        }
        match self.menu_motion() {
            MenuMotion::Still => style.motion = LampMotion::Steady,
            MenuMotion::State => {}
            MenuMotion::Lamp => {
                style.motion = lamp.motion;
                style.fade_to = lamp.fade_to;
                style.cycle = lamp.cycle;
            }
        }
        style
    }

    /// The widget's background, `#RRGGBB`: through that spelling, so the widget drawn while a
    /// colour wheel is dragged is the widget the next launch draws.
    pub fn widget_background(&self) -> String {
        rgb_hex(&self.background).unwrap_or_else(|| DEFAULT_BACKGROUND.to_owned())
    }

    pub fn set_background(&mut self, colour: &str) {
        if let Some(spelling) = rgb_hex(colour) {
            self.background = spelling;
        }
    }

    pub fn widget_material(&self) -> WidgetMaterial {
        WidgetMaterial::named(&self.material).unwrap_or(WidgetMaterial::Glass)
    }

    pub fn set_widget_material(&mut self, material: WidgetMaterial) {
        material.name().clone_into(&mut self.material);
    }

    pub fn widget_opacity(&self) -> f64 {
        clamped_or(self.opacity, &OPACITY_RANGE, DEFAULT_OPACITY)
    }

    pub fn set_widget_opacity(&mut self, opacity: f64) {
        self.opacity = clamped_or(opacity, &OPACITY_RANGE, DEFAULT_OPACITY);
    }

    /// The sphere's movements, each number in its range.
    pub fn sphere_motion(&self) -> Sphere {
        self.sphere.clamped()
    }

    /// What the widget's text is drawn for: the background, or on glass the desktop behind it,
    /// which the text follows light and dark mode for. Whether the system has glass is the
    /// shell's to say.
    pub fn text_background(&self, dark: bool, system_has_liquid_glass: bool) -> String {
        if !self
            .widget_material()
            .drawn(system_has_liquid_glass)
            .needs_liquid_glass()
        {
            return self.widget_background();
        }
        let role = if dark {
            ThemeRole::GlassDark
        } else {
            ThemeRole::GlassLight
        };
        rgb_hex(&self.color(role)).unwrap_or_else(|| role.default_colour().to_owned())
    }

    /// The text this background takes and the marks drawn beside it, with the hover wash of the
    /// timing in use.
    pub fn text_colours(&self, background: &str, widget: &WidgetTiming) -> TextColours {
        let dark_text = wants_dark_text(background);
        let (secondary, warning) = if dark_text {
            (ThemeRole::InkSecondaryOnLight, ThemeRole::WarningOnLight)
        } else {
            (ThemeRole::InkSecondaryOnDark, ThemeRole::WarningOnDark)
        };
        TextColours {
            dark_text,
            text: if dark_text {
                self.color(ThemeRole::Ink)
            } else {
                WHITE.to_owned()
            },
            secondary: self.color(secondary),
            warning: self.color(warning),
            hover_wash: if dark_text {
                widget.hover_wash_light
            } else {
                widget.hover_wash_dark
            },
        }
    }

    /// The phase's lamp as it is going to be drawn. What the file leaves out, and what it
    /// spells wrong, is the phase's built-in lamp; the cycle is held to its range.
    pub fn lamp_style(&self, phase: SessionPhase) -> LampStyle {
        let fallback = default_lamp_style(phase);
        let Some(lamp) = self.lamps.get(phase.name()) else {
            return fallback;
        };
        LampStyle {
            color: if is_colour(&lamp.color) {
                lamp.color.clone()
            } else {
                fallback.color
            },
            motion: LampMotion::named(&lamp.motion).unwrap_or(fallback.motion),
            fade_to: if is_colour(&lamp.fade_to) {
                lamp.fade_to.clone()
            } else {
                fallback.fade_to
            },
            cycle: clamped_or(lamp.cycle, &ANIMATION_CYCLE_RANGE, fallback.cycle),
        }
    }

    /// Whether every lamp is drawn as the built-in theme draws it, alpha aside.
    pub fn lamps_are_default(&self) -> bool {
        SessionPhase::ALL.into_iter().all(|phase| {
            let style = self.lamp_style(phase);
            let fallback = default_lamp_style(phase);
            style.motion == fallback.motion
                && same_rgb(&style.color, &fallback.color)
                && same_rgb(&style.fade_to, &fallback.fade_to)
                && style.cycle.total_cmp(&fallback.cycle).is_eq()
        })
    }

    pub fn restore_default_lamps(&mut self) {
        self.lamps = default_lamps();
    }

    /// Changes one thing about the phase's lamp and keeps the rest as this look has it.
    pub fn change_lamp_style(&mut self, phase: SessionPhase, change: impl FnOnce(&mut LampStyle)) {
        let mut style = self.lamp_style(phase);
        change(&mut style);
        self.set_lamp_style(phase, &style);
    }

    /// Written as a file keeps a lamp: each colour `#RRGGBB`, the cycle in its range.
    pub fn set_lamp_style(&mut self, phase: SessionPhase, style: &LampStyle) {
        let mut clamped = style.clone();
        clamped.cycle = clamped_or(
            style.cycle,
            &ANIMATION_CYCLE_RANGE,
            default_lamp_style(phase).cycle,
        );
        self.lamps
            .insert(phase.name().to_owned(), (&clamped).into());
    }
}

/// One state as the menu bar's icon draws it: how many sessions are in it, its colour and how
/// it moves. The symbol and the drawing are the shell's.
#[derive(Debug, Clone, PartialEq)]
pub struct IconCell {
    pub attention: SessionAttention,
    pub count: usize,
    pub accent: String,
    /// How far the cell fades at the bottom of its breath. Zero means it does not breathe.
    pub breath_depth: f64,
    /// One full breath, or one trip to `fade_to` and back, in seconds.
    pub cycle: f64,
    /// The colour the mark fades to and back from, when it moves that way instead.
    pub fade_to: Option<String>,
}

impl IconCell {
    /// A cell moves only when it holds something: movement has to mean "there is something
    /// here", and a breathing zero would say the opposite with the same gesture.
    pub fn breathes(&self) -> bool {
        self.count > 0 && self.breath_depth > 0.0
    }

    pub fn fades_to(&self) -> Option<&str> {
        self.fade_to.as_deref().filter(|_| self.count > 0)
    }
}

/// How far a breathing state's cell fades, from the timing in use: needs you goes deeper than
/// the rest, at the same rhythm, to carry further across a glance without becoming a blink.
pub fn breath_depth(attention: SessionAttention, menu_bar: &MenuBarTiming) -> f64 {
    if attention == SessionAttention::NeedsPerson {
        menu_bar.dim_needs_you
    } else {
        menu_bar.dim_others
    }
}

/// One cell per state shown, in the order of `SessionAttention::COUNTED`, which is also their
/// order of importance. How each moves is the look's (`mark_style`); `menu_bar` is the timing in
/// use, already held to its ranges.
pub fn icon_cells(
    counts: SessionAttentionCounts,
    shown: &[SessionAttention],
    look: &Look,
    phases: &PhaseCounts,
    menu_bar: &MenuBarTiming,
) -> Vec<IconCell> {
    SessionAttention::COUNTED
        .into_iter()
        .filter(|attention| shown.contains(attention))
        .map(|attention| {
            let style = look.mark_style(attention, phases);
            IconCell {
                attention,
                count: counts.count_of(attention),
                breath_depth: if style.motion == LampMotion::Dim {
                    breath_depth(attention, menu_bar)
                } else {
                    0.0
                },
                cycle: style.cycle,
                fade_to: (style.motion == LampMotion::Gradient
                    && !same_rgb(&style.fade_to, &style.color))
                .then(|| style.fade_to.clone()),
                accent: style.color,
            }
        })
        .collect()
}
