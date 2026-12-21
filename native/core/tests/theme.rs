//! A theme as its file holds it, and what a look of it decides.
//!
//! The cases named as in Swift come from `ThemeStoreTests` (those about reading a file and the
//! rules of a look), `ThemeTimingTests`, `LampSchemeTests`, `SessionPhaseWordingTests`,
//! `LampGradientTests`, `WidgetBackgroundTests` and `ThemeMotionTests`. Swift reads the theme
//! on screen from a global and asks the colours it draws; here a look is handed in and the
//! colours are its spellings. What is drawn — a view's layers, an animation's values — stays
//! with the shell. Swift writes a theme and reads it back where these cases read a file's
//! text: the core writes no theme yet. The cases after them exist only here.

#![expect(
    clippy::float_cmp,
    reason = "the numbers compared are the file's and the defaults', never computed"
)]

mod support;

use std::collections::BTreeMap;

use agent_watch_core::session::SessionAttentionCounts;
use agent_watch_core::theme::{
    LampMotion, LampStyle, Look, MenuColors, MenuMotion, Theme, ThemeMode, ThemeRefusal, ThemeRole,
    Timing, WidgetMaterial, WidgetTiming, default_lamp_style, phase_explanation,
    phase_settings_name, read_theme, rgb_hex, rgba_hex, same_rgb, srgb_bytes,
};
use agent_watch_core::theme_look::{
    ColourSource, IconCell, PhaseCounts, icon_cells, phase_counts, wants_dark_text,
};
use agent_watch_core::widget_card::{LampShape, lamp_shape, lamp_word};
use agent_watch_core::{SessionAttention, SessionPhase};
use support::{claude_session, moment};

fn read(json: &str) -> Theme {
    read_theme(json.as_bytes()).expect("a theme")
}

fn refusal(json: &str) -> ThemeRefusal {
    read_theme(json.as_bytes()).expect_err("not a theme")
}

fn standard_dark() -> Look {
    Theme::standard().dark
}

fn phases<const N: usize>(counts: [(SessionPhase, usize); N]) -> PhaseCounts {
    counts.into_iter().collect()
}

fn none() -> PhaseCounts {
    PhaseCounts::new()
}

fn counts(
    needs_person: usize,
    working: usize,
    done: usize,
    quiet: usize,
) -> SessionAttentionCounts {
    SessionAttentionCounts {
        needs_person,
        working,
        done,
        quiet,
    }
}

/// The cells of all four states, as the menu bar shows them by default.
fn cells(look: &Look, counts: SessionAttentionCounts) -> Vec<IconCell> {
    icon_cells(
        counts,
        &SessionAttention::COUNTED,
        look,
        &none(),
        &Timing::default().clamped().menu_bar,
    )
}

fn breathing(cells: &[IconCell]) -> Vec<usize> {
    (0..cells.len())
        .filter(|&index| cells.get(index).is_some_and(IconCell::breathes))
        .collect()
}

fn fading(cells: &[IconCell]) -> Vec<usize> {
    (0..cells.len())
        .filter(|&index| cells.get(index).and_then(IconCell::fades_to).is_some())
        .collect()
}

// MARK: - ThemeStoreTests: reading a file, and the rules of a look

/// Anything a file leaves out is the built-in theme's, in the same mode, so a theme that names
/// a single colour is a theme, not an error.
#[test]
fn a_theme_file_missing_fields_is_read_with_the_defaults() {
    let sparse = read(r##"{"name": "Sparse", "light": {}, "dark": {"background": "#112233"}}"##);

    assert_eq!(sparse.dark.widget_background(), "#112233");
    assert_eq!(
        sparse.light,
        Theme::standard().light,
        "an empty look is the built-in light one"
    );
    assert!(sparse.dark.lamps_are_default());
    assert_eq!(
        sparse.dark.accent(SessionAttention::Working, &none()),
        "#0A85FF"
    );
}

/// A file with none of the panel's, the states' motion, the menu's or the sphere's fields draws
/// them as the built-in theme does.
#[test]
fn a_file_without_the_later_fields_draws_them_as_the_built_in_theme_does() {
    let look = read(
        r##"{"name": "Mine", "dark": {"background": "#006996",
              "attention": {"done": "#30D159", "needsPerson": "#FF9F0A", "quiet": "#9E9E9E", "working": "#0A85FF"},
              "colors": {"highlight": "#FF9F0A", "timerQuiet": "#FFD60A", "timerStale": "#FF9F0A"},
              "lamps": {"executing": {"color": "#00FF5C", "cycle": 2.5, "fadeTo": "#00A900", "motion": "dim"}}},
             "light": {}}"##,
    )
    .dark;

    assert_eq!(look.widget_material(), WidgetMaterial::Glass);
    assert_eq!(look.widget_opacity(), 0.82);
    assert_eq!(
        look.accent(SessionAttention::Working, &none()),
        "#0A85FF",
        "a state keeps its own colour"
    );
    assert_eq!(look.sphere_motion(), Theme::standard().dark.sphere);
    // The grid as it shipped: the two states a person acts on breathe, at 1.4 s.
    for attention in [SessionAttention::NeedsPerson, SessionAttention::Working] {
        assert_eq!(
            look.mark_style(attention, &none()).motion,
            LampMotion::Dim,
            "{attention:?}"
        );
        assert_eq!(
            look.mark_style(attention, &none()).cycle,
            1.4,
            "{attention:?}"
        );
    }
    assert_eq!(
        look.mark_style(SessionAttention::Done, &none()).motion,
        LampMotion::Steady
    );
    // And the menu's marks hold still in the state's colour.
    let line = look.menu_mark_style(SessionPhase::Executing, &none());
    assert_eq!(line.motion, LampMotion::Steady);
    assert_eq!(line.color, "#0A85FF");
}

/// Sessions moving between phases redraw the icon only when a state takes the lamp of most of
/// its sessions; otherwise its colours cannot have changed.
#[test]
fn the_icon_is_redrawn_for_new_phases_only_when_a_state_follows_them() {
    let mut look = standard_dark();
    let before = phases([(SessionPhase::Idle, 2)]);
    let after = phases([(SessionPhase::Disconnected, 2)]);
    assert!(!look.is_redrawn(&after, &before));

    look.set_colour_source(SessionAttention::Quiet, ColourSource::MostSessions);

    assert!(look.is_redrawn(&after, &before));
    assert!(!look.is_redrawn(&before, &before));
}

/// Eleven lamps and four states: a state can take the colour of one of its own phases' lamps,
/// and only those — waiting for you can stand for needs you, working cannot.
#[test]
fn a_state_takes_its_colour_only_from_a_lamp_of_its_own() {
    let mut look = standard_dark();
    look.set_lamp(SessionAttention::NeedsPerson, Some(SessionPhase::Failed));
    assert_eq!(
        look.accent(SessionAttention::NeedsPerson, &none()),
        look.lamp_style(SessionPhase::Failed).color
    );
    assert_eq!(
        look.own_accent(SessionAttention::NeedsPerson),
        "#FF9F0A",
        "its own colour is kept for later"
    );

    look.set_lamp(SessionAttention::NeedsPerson, Some(SessionPhase::Executing));
    assert_eq!(
        look.lamp_for(SessionAttention::NeedsPerson, &none()),
        None,
        "a lamp of another state is refused"
    );

    // A file may say anything; a phase of another state reads as the state's own colour.
    look.attention_lamps
        .insert("done".to_owned(), "executing".to_owned());
    assert_eq!(look.accent(SessionAttention::Done, &none()), "#30D159");
}

/// The one switch for a person who wants everything to match: every state shown in the menu bar
/// takes its lead lamp, and every menu line its own session's lamp.
#[test]
fn following_the_lamps_matches_the_menu_bar_and_the_menu_to_them() {
    let mut look = standard_dark();
    assert!(!look.follows_lamps());

    look.set_follows_lamps(true);

    assert!(look.follows_lamps());
    assert_eq!(
        look.lamp_for(SessionAttention::Working, &none()),
        Some(SessionPhase::Executing)
    );
    assert_eq!(
        look.accent(SessionAttention::Working, &none()),
        look.lamp_style(SessionPhase::Executing).color
    );
    assert_eq!(
        look.menu_mark_style(SessionPhase::Failed, &none()).color,
        look.lamp_style(SessionPhase::Failed).color
    );

    look.set_follows_lamps(false);

    assert_eq!(look.lamp_for(SessionAttention::Working, &none()), None);
    assert_eq!(look.accent(SessionAttention::Working, &none()), "#0A85FF");
}

/// A lead lamp chosen by hand survives the switch being turned on over it.
#[test]
fn turning_everything_to_the_lamps_keeps_a_lead_lamp_chosen_before() {
    let mut look = standard_dark();
    look.set_lamp(SessionAttention::NeedsPerson, Some(SessionPhase::Failed));

    look.set_follows_lamps(true);

    assert_eq!(
        look.lamp_for(SessionAttention::NeedsPerson, &none()),
        Some(SessionPhase::Failed)
    );
}

/// The owner's case: nineteen sessions with no signal and none idle. A state told to take the
/// lamp most of its sessions are in shows the no-signal lamp, as the widget's rows do.
#[test]
fn a_state_can_take_the_lamp_most_of_its_sessions_are_in() {
    let mut look = standard_dark();
    look.set_colour_source(SessionAttention::Quiet, ColourSource::MostSessions);

    let no_signal = phases([
        (SessionPhase::Disconnected, 19),
        (SessionPhase::Idle, 2),
        (SessionPhase::Executing, 3),
    ]);
    assert_eq!(
        look.lamp_for(SessionAttention::Quiet, &no_signal),
        Some(SessionPhase::Disconnected)
    );
    assert_eq!(
        look.accent(SessionAttention::Quiet, &no_signal),
        look.lamp_style(SessionPhase::Disconnected).color
    );

    let waiting = phases([(SessionPhase::WaitingForUser, 2), (SessionPhase::Failed, 1)]);
    look.set_colour_source(SessionAttention::NeedsPerson, ColourSource::MostSessions);
    assert_eq!(
        look.lamp_for(SessionAttention::NeedsPerson, &waiting),
        Some(SessionPhase::WaitingForUser)
    );
}

/// A tie goes to the state's lead lamp, and so does a state with no sessions at all.
#[test]
fn a_tie_or_no_sessions_goes_to_the_lead_lamp() {
    let mut look = standard_dark();
    look.set_colour_source(SessionAttention::Quiet, ColourSource::MostSessions);

    let tie = phases([(SessionPhase::Idle, 2), (SessionPhase::Disconnected, 2)]);
    assert_eq!(
        look.lamp_for(SessionAttention::Quiet, &tie),
        Some(SessionPhase::Idle)
    );
    let other_tie = phases([
        (SessionPhase::RateLimited, 1),
        (SessionPhase::Disconnected, 1),
    ]);
    assert_eq!(
        look.lamp_for(SessionAttention::Quiet, &other_tie),
        Some(SessionPhase::RateLimited)
    );
    assert_eq!(
        look.lamp_for(SessionAttention::Quiet, &none()),
        Some(SessionPhase::Idle)
    );
}

/// Matching everything to the lamps now means each state follows most of its sessions, and the
/// choice is kept in the file under a name of its own. Swift writes the theme and reads it back;
/// here the file is the text Swift writes for it.
#[test]
fn matching_to_the_lamps_follows_most_sessions_and_is_kept_in_the_file() {
    let mut theme = Theme::standard();
    theme.dark.set_follows_lamps(true);

    assert_eq!(
        theme.dark.colour_source(SessionAttention::Quiet),
        ColourSource::MostSessions
    );
    assert!(theme.dark.depends_on_session_phases());
    assert_eq!(
        theme.dark.attention_lamps.get("quiet").map(String::as_str),
        Some("mostSessions")
    );
    let reread = read(
        r#"{"dark": {"attentionLamps": {"quiet": "mostSessions"}, "menu": {"colors": "lamp"}}}"#,
    );
    assert_eq!(
        reread.dark.colour_source(SessionAttention::Quiet),
        ColourSource::MostSessions
    );
    assert!(!Theme::standard().dark.depends_on_session_phases());
}

/// A menu line moves like its session's lamp when told to, and like its state otherwise.
#[test]
fn a_menu_line_moves_like_what_the_theme_says() {
    let mut look = standard_dark();
    look.set_menu_motion(MenuMotion::Lamp);
    let waiting = look.menu_mark_style(SessionPhase::WaitingForUser, &none());
    assert_eq!(waiting.motion, LampMotion::Gradient);
    assert_eq!(waiting.cycle, 0.5);

    look.set_menu_motion(MenuMotion::State);
    assert_eq!(
        look.menu_mark_style(SessionPhase::WaitingForUser, &none())
            .motion,
        LampMotion::Dim
    );
    assert_eq!(
        look.menu_mark_style(SessionPhase::WaitingForUser, &none())
            .cycle,
        1.4
    );
}

// MARK: - ThemeTimingTests

#[test]
fn a_theme_without_timing_takes_the_defaults() {
    assert_eq!(read(r#"{"name": "Old"}"#).timing, Timing::default());
}

#[test]
fn a_part_of_the_timing_keeps_the_rest_as_default() {
    let timing =
        read(r#"{"name": "Mine", "timing": {"dot": {"diameter": 12, "corner": "topLeft"}}}"#)
            .timing;

    assert_eq!(timing.dot.ring_diameter, 24.0);
    assert!(!timing.dot.is_on_the_right());
    assert_eq!(timing.dot.inset, 28.0);
    assert_eq!(timing.widget, WidgetTiming::default());
}

/// Swift encodes the dot and decodes it again; here the file says 30.
#[test]
fn beacon_diameter_round_trips_and_stays_inside_its_click_target() {
    let mut dot = read(r#"{"timing": {"dot": {"ringDiameter": 30}}}"#).timing;
    assert_eq!(dot.dot.ring_diameter, 30.0);
    dot.dot.ring_diameter = 100.0;
    assert_eq!(dot.clamped().dot.ring_diameter, 34.0);
    dot.dot.ring_diameter = 0.0;
    assert_eq!(dot.clamped().dot.ring_diameter, 20.0);
}

#[test]
fn a_number_out_of_range_is_held_to_it() {
    let mut timing = Timing::default();
    timing.widget.glass_tint = 7.0;
    timing.dot.inset = f64::NAN;
    "bottom".clone_into(&mut timing.dot.corner);

    let clamped = timing.clamped();

    assert_eq!(clamped.widget.glass_tint, 1.0);
    assert_eq!(clamped.dot.inset, 28.0);
    assert_eq!(clamped.dot.corner, "topRight");
}

#[test]
fn a_translucent_colour_keeps_its_alpha_through_a_file() {
    assert_eq!(srgb_bytes("#FFFFFFAD"), Some([0xFF, 0xFF, 0xFF, 0xAD]));
    assert_eq!(rgba_hex("#FFFFFFAD").as_deref(), Some("#FFFFFFAD"));
    assert_eq!(rgba_hex("#1A1F26").as_deref(), Some("#1A1F26"));
}

// MARK: - LampSchemeTests and SessionPhaseWordingTests

/// The lamp's name and shape are `widget_card`'s; the colour and motion are the scheme's.
#[test]
fn rate_limit_is_a_pulsing_lilac_pause() {
    let session = claude_session(SessionPhase::RateLimited, moment(1_000));
    let style = standard_dark().lamp_style(SessionPhase::RateLimited);
    assert_eq!(lamp_word(&session), "limit reached");
    assert_eq!(lamp_shape(SessionPhase::RateLimited), LampShape::Pause);
    assert_eq!(style.motion, LampMotion::Dim);
    assert_eq!(rgb_hex(&style.color).as_deref(), Some("#BF9BFA"));
}

#[test]
fn an_untouched_scheme_leaves_every_phase_as_the_app_drew_it() {
    let look = standard_dark();
    for phase in SessionPhase::ALL {
        assert_eq!(
            look.lamp_style(phase),
            default_lamp_style(phase),
            "{phase:?}"
        );
    }
}

/// WCAG contrast, written out in the test as Swift's test writes it.
fn contrast_ratio(one: &str, other: &str) -> f64 {
    let luminance = |colour: &str| {
        let [red, green, blue, _] = srgb_bytes(colour).expect("a colour");
        let channel = |byte: u8| {
            let value = f64::from(byte) / 255.0;
            if value <= 0.03928 {
                value / 12.92
            } else {
                ((value + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * channel(red) + 0.7152 * channel(green) + 0.0722 * channel(blue)
    };
    let (first, second) = (luminance(one), luminance(other));
    (first.max(second) + 0.05) / (first.min(second) + 0.05)
}

/// Every lamp has to be visible against the surface it is drawn on. The blue default leaves six
/// phases under 3:1 by choice; they are named so the list changes only on purpose.
#[test]
fn every_lamp_is_visible_against_the_default_background_except_the_ones_accepted_by_name() {
    let accepted = [
        SessionPhase::Idle,
        SessionPhase::WaitingForUser,
        SessionPhase::RateLimited,
        SessionPhase::Failed,
        SessionPhase::TerminalClosed,
        SessionPhase::Disconnected,
    ];
    for phase in SessionPhase::ALL {
        let contrast = contrast_ratio(&default_lamp_style(phase).color, "#006996");
        if accepted.contains(&phase) {
            assert!(
                contrast <= 3.0,
                "{phase:?} draws at {contrast:.2}:1; take it off the list"
            );
        } else {
            assert!(contrast > 3.0, "{phase:?} draws at {contrast:.2}:1");
        }
    }
}

#[test]
fn defaults_keep_the_selected_palette_and_distinct_animation_cycles() {
    let work = default_lamp_style(SessionPhase::Executing);
    assert_eq!(work.color, "#00FF5C");
    assert_eq!(work.cycle, 2.5);
    let attention = default_lamp_style(SessionPhase::WaitingForUser);
    assert_eq!(attention.motion, LampMotion::Gradient);
    assert_eq!(attention.color, "#FF9F0A");
    assert_eq!(attention.fade_to, "#FFFB00");
    assert_eq!(attention.cycle, 0.5);
    assert_eq!(default_lamp_style(SessionPhase::Planning).cycle, 1.5);
    assert_eq!(default_lamp_style(SessionPhase::Failed).cycle, 1.0);
}

#[test]
fn every_phase_is_named_and_explained() {
    for phase in SessionPhase::ALL {
        assert!(!phase_settings_name(phase).is_empty(), "{phase:?}");
        assert!(!phase_explanation(phase).is_empty(), "{phase:?}");
    }
}

#[test]
fn no_two_phases_share_wording() {
    let names: std::collections::BTreeSet<_> = SessionPhase::ALL.map(phase_settings_name).into();
    let explanations: std::collections::BTreeSet<_> =
        SessionPhase::ALL.map(phase_explanation).into();
    assert_eq!(names.len(), SessionPhase::ALL.len());
    assert_eq!(explanations.len(), SessionPhase::ALL.len());
}

// MARK: - LampGradientTests

/// A theme file is meant to be corrected by hand, so an unreadable colour or a cycle out of
/// range is a real input: the phase's own value answers the first, the range the second.
#[test]
fn a_themes_unreadable_lamp_cannot_produce_an_invalid_animation_period() {
    for (stored, expected) in [(-1.0, 0.5), (0.0, 0.5), (50.0, 10.0), (f64::NAN, 2.5)] {
        let mut look = standard_dark();
        look.lamps.insert(
            "executing".to_owned(),
            agent_watch_core::theme::Lamp {
                color: "#FF0000".to_owned(),
                motion: "dim".to_owned(),
                fade_to: "not a color".to_owned(),
                cycle: stored,
            },
        );
        let style = look.lamp_style(SessionPhase::Executing);
        assert_eq!(style.cycle, expected, "{stored}");
        assert_eq!(style.fade_to, "#00A900");
    }
}

// MARK: - WidgetBackgroundTests

#[test]
fn light_backgrounds_use_dark_text_independent_of_system_appearance() {
    let look = standard_dark();
    let timing = WidgetTiming::default();
    for background in ["#F1F5FB", "#FAEDD6", "#E0F5EB"] {
        let colours = look.text_colours(background, &timing);
        assert_eq!(colours.text, "#222933", "{background}");
        assert_eq!(colours.secondary, "#5C6774", "{background}");
    }
}

#[test]
fn dark_backgrounds_use_white_text() {
    let look = standard_dark();
    let timing = WidgetTiming::default();
    for background in ["#2C3036", "#006996", "#2B1A38"] {
        let colours = look.text_colours(background, &timing);
        assert_eq!(colours.text, "#FFFFFF", "{background}");
        assert_eq!(colours.secondary, "#FFFFFFAD", "{background}");
    }
}

/// Either side of where the rule turns over.
#[test]
fn an_own_colour_takes_the_text_that_stands_out_from_it() {
    assert!(!wants_dark_text("#828282"));
    assert!(wants_dark_text("#838383"));
    assert!(!wants_dark_text("#0000FF"));
    assert!(wants_dark_text("#FFFF00"));
}

// MARK: - ThemeMotionTests: the grid's cells

/// Any state can breathe, at the rhythm its theme gives it, and a still one holds still.
#[test]
fn the_grid_breathes_the_states_and_rhythms_the_theme_says() {
    let mut look = standard_dark();
    look.set_mark_motion(
        SessionAttention::NeedsPerson,
        LampMotion::Steady,
        "#FFFFFF",
        1.4,
    );
    look.set_mark_motion(SessionAttention::Done, LampMotion::Dim, "#FFFFFF", 3.0);

    let cells = cells(&look, counts(1, 1, 1, 1));

    assert_eq!(
        breathing(&cells),
        [1, 2],
        "working as shipped, and done as the theme asks"
    );
    let periods: Vec<f64> = cells
        .iter()
        .filter(|cell| cell.breathes())
        .map(|cell| cell.cycle)
        .collect();
    assert_eq!(periods, [1.4, 3.0]);
}

/// A cell told to fade to a second colour does, and does not breathe as well.
#[test]
fn a_grid_cell_fades_to_the_colour_the_theme_gives() {
    let mut look = standard_dark();
    look.set_mark_motion(
        SessionAttention::NeedsPerson,
        LampMotion::Gradient,
        "#FF0000",
        2.0,
    );

    let cells = cells(&look, counts(1, 1, 1, 1));

    assert_eq!(fading(&cells), [0]);
    assert_eq!(breathing(&cells), [1]);
}

/// Movement still means "there is something here": an empty cell holds still whatever the theme
/// says.
#[test]
fn an_empty_cell_holds_still_whatever_the_theme_says() {
    let mut look = standard_dark();
    look.set_mark_motion(
        SessionAttention::NeedsPerson,
        LampMotion::Gradient,
        "#FF0000",
        2.0,
    );

    assert_eq!(fading(&cells(&look, counts(0, 1, 1, 1))), [] as [usize; 0]);
}

/// With the menu bar matched to the lamps, a new colour on a lead lamp reaches the cell the
/// sphere is drawn from. Whether the sphere draws again is the shell's.
#[test]
fn a_new_lead_lamp_colour_redraws_the_sphere() {
    let mut look = standard_dark();
    look.set_follows_lamps(true);
    look.change_lamp_style(SessionPhase::WaitingForUser, |style| {
        "#00FF00".clone_into(&mut style.color);
    });

    let first = cells(&look, counts(1, 1, 1, 1));
    assert_eq!(
        first.first().map(|cell| cell.accent.as_str()),
        Some("#00FF00")
    );
}

// MARK: - Only here: colours as a file spells them

#[test]
fn a_colour_is_six_or_eight_hexadecimal_digits_with_or_without_its_hash() {
    assert_eq!(srgb_bytes("#0a85ff"), Some([0x0A, 0x85, 0xFF, 0xFF]));
    assert_eq!(srgb_bytes("0A85FF"), Some([0x0A, 0x85, 0xFF, 0xFF]));
    assert_eq!(srgb_bytes("#0A85FF80"), Some([0x0A, 0x85, 0xFF, 0x80]));
    for not_one in [
        "",
        "#",
        "#0A85F",
        "#0A85FFF",
        "##0A85FF",
        "#0A85FG",
        "#-FFFFF",
        "#+FFFFF",
        "#０A85FF",
        "#0A85FF 0",
    ] {
        assert_eq!(srgb_bytes(not_one), None, "{not_one:?}");
    }
}

#[test]
fn a_colour_is_written_back_in_capitals_and_compared_without_its_alpha() {
    assert_eq!(rgb_hex("#0a85ff80").as_deref(), Some("#0A85FF"));
    assert_eq!(rgba_hex("#0a85ff80").as_deref(), Some("#0A85FF80"));
    assert_eq!(rgba_hex("#0a85ffff").as_deref(), Some("#0A85FF"));
    assert!(same_rgb("#0a85ff", "#0A85FF80"));
    assert!(!same_rgb("#0A85FF", "#0A85FE"));
    assert_eq!(rgb_hex("blue"), None);
}

/// A colour the lamp keeps drawn as the file spells it — with its alpha — and written back the
/// way Swift writes it.
#[test]
fn a_lamp_is_drawn_as_the_file_spells_it_and_written_as_swift_writes_it() {
    let mut look = read(
        r##"{"dark": {"lamps": {"idle": {"color": "#98989d80", "motion": "steady", "fadeTo": "#ffffff", "cycle": 2.8}}}}"##,
    )
    .dark;
    assert_eq!(look.lamp_style(SessionPhase::Idle).color, "#98989d80");
    assert!(
        look.lamps_are_default(),
        "alpha and case aside, it is the built-in lamp"
    );

    look.change_lamp_style(SessionPhase::Idle, |_| {});

    let lamp = look.lamps.get("idle").expect("the lamp");
    assert_eq!(
        (lamp.color.as_str(), lamp.fade_to.as_str()),
        ("#98989D", "#FFFFFF")
    );
}

#[test]
fn a_colour_chosen_without_alpha_keeps_the_roles_alpha() {
    let mut look = standard_dark();
    // Secondary text on dark is translucent by default, `#FFFFFFAD`.
    look.set_color_keeping_alpha(ThemeRole::InkSecondaryOnDark, "#123456");
    assert_eq!(look.color(ThemeRole::InkSecondaryOnDark), "#123456AD");
    // An opaque role stays opaque and is written without alpha.
    look.set_color_keeping_alpha(ThemeRole::TimerQuiet, "#abcdef80");
    assert_eq!(look.color(ThemeRole::TimerQuiet), "#ABCDEF");
    look.set_color_keeping_alpha(ThemeRole::TimerQuiet, "not a colour");
    assert_eq!(look.color(ThemeRole::TimerQuiet), "#ABCDEF");
}
#[test]
fn a_mark_and_a_background_are_written_without_alpha_and_a_role_with_it() {
    let mut look = standard_dark();
    look.set_background("#11223380");
    look.set_own_accent(SessionAttention::Done, "#30d15980");
    look.set_color(ThemeRole::Ink, "#11223380");
    look.set_color(ThemeRole::Highlight, "not a colour");
    look.set_mark_motion(
        SessionAttention::Quiet,
        LampMotion::Gradient,
        "not a colour",
        99.0,
    );

    assert_eq!(look.background, "#112233");
    assert_eq!(
        look.attention.get("done").map(String::as_str),
        Some("#30D159")
    );
    assert_eq!(
        look.colors.get("ink").map(String::as_str),
        Some("#11223380")
    );
    assert_eq!(
        look.colors.get("highlight").map(String::as_str),
        Some("#FF9F0A"),
        "unchanged"
    );
    let quiet = look.attention_motion.get("quiet").expect("the motion");
    assert_eq!((quiet.fade_to.as_str(), quiet.cycle), ("#FFFFFF", 10.0));
}

// MARK: - Only here: reading a file

#[test]
fn bytes_that_are_not_one_json_object_are_not_a_theme() {
    assert_eq!(refusal("not a theme"), ThemeRefusal::NotJson);
    assert_eq!(refusal(r#"{"name": "Cut"#), ThemeRefusal::NotJson);
    assert_eq!(refusal("[]"), ThemeRefusal::WrongKind { at: String::new() });
}

/// A lamp is one value: a field left out or `null` is a file that is not read, and the refusal
/// says where.
#[test]
fn a_lamp_missing_a_field_or_holding_null_is_a_file_that_is_not_read() {
    assert_eq!(
        refusal(r##"{"dark": {"lamps": {"executing": {"color": "#FF0000"}}}}"##),
        ThemeRefusal::Missing {
            at: "dark.lamps.executing.motion".to_owned()
        }
    );
    assert_eq!(
        refusal(
            r##"{"dark": {"lamps": {"executing": {"color": "#FF0000", "motion": "dim", "fadeTo": "#FFFFFF", "cycle": null}}}}"##
        ),
        ThemeRefusal::Missing {
            at: "dark.lamps.executing.cycle".to_owned()
        }
    );
    assert_eq!(
        refusal(r#"{"light": {"attention": {"done": null}}}"#),
        ThemeRefusal::Missing {
            at: "light.attention.done".to_owned()
        }
    );
}

#[test]
fn a_value_of_the_wrong_kind_is_named_where_it_stands() {
    for (json, at) in [
        (r#"{"name": 7}"#, "name"),
        (r#"{"dark": {"opacity": "half"}}"#, "dark.opacity"),
        (r#"{"dark": {"lamps": []}}"#, "dark.lamps"),
        (r#"{"dark": {"sphere": {"halo": 1}}}"#, "dark.sphere.halo"),
        (
            r#"{"dark": {"attentionMotion": {"done": {"cycle": true}}}}"#,
            "dark.attentionMotion.done.cycle",
        ),
        (
            r#"{"timing": {"menuBar": {"emptyMark": "faint"}}}"#,
            "timing.menuBar.emptyMark",
        ),
        (r#"{"timing": {"dot": {"corner": 1}}}"#, "timing.dot.corner"),
        (r#"{"light": 3}"#, "light"),
    ] {
        assert_eq!(
            refusal(json),
            ThemeRefusal::WrongKind { at: at.to_owned() },
            "{json}"
        );
    }
}

/// `null` reads as left out wherever the file may leave a value out — but a look written as
/// `null` is not left out, and is not a look.
#[test]
fn null_is_left_out_except_for_a_look() {
    let theme = read(r#"{"name": null, "dark": {"opacity": null, "menu": null}, "timing": null}"#);
    assert_eq!(theme.name, "Untitled Theme");
    assert_eq!(theme.dark, Theme::standard().dark);
    assert_eq!(theme.timing, Timing::default());

    assert_eq!(
        refusal(r#"{"dark": null}"#),
        ThemeRefusal::Missing {
            at: "dark".to_owned()
        }
    );
}

/// A dictionary the file gives replaces the built-in one whole; what it leaves out falls back
/// where it is read, and a key this version does not know is kept.
#[test]
fn a_dictionary_is_the_files_whole_and_falls_back_key_by_key() {
    let look = read(r##"{"dark": {"attention": {"done": "#123456", "someday": "#654321"}}}"##).dark;

    assert_eq!(look.attention.len(), 2);
    assert_eq!(
        look.attention.get("someday").map(String::as_str),
        Some("#654321")
    );
    assert_eq!(look.own_accent(SessionAttention::Done), "#123456");
    assert_eq!(look.own_accent(SessionAttention::Working), "#0A85FF");
}

/// Swift holds a number to its range where it is used, not where it is read: a theme read and
/// saved again is the theme that was read.
#[test]
fn a_number_is_kept_as_the_file_says_and_held_to_its_range_where_it_is_used() {
    let look = read(r#"{"dark": {"opacity": 7, "sphere": {"swayDegrees": 1}}}"#).dark;

    assert_eq!((look.opacity, look.sphere.sway_degrees), (7.0, 1.0));
    assert_eq!(look.widget_opacity(), 1.0);
    assert_eq!(look.sphere_motion().sway_degrees, 5.0);
}

#[test]
fn a_key_written_twice_keeps_its_first_value() {
    assert_eq!(read(r#"{"name": "First", "name": "Second"}"#).name, "First");
}

#[test]
fn the_built_in_theme_is_two_looks_over_the_same_defaults() {
    let theme = Theme::standard();
    assert_eq!(
        (theme.name.as_str(), theme.light.background.as_str()),
        ("Default", "#E3EAF2")
    );
    assert_eq!(theme.dark.background, "#006996");
    assert_eq!(
        Look {
            background: "#E3EAF2".to_owned(),
            ..theme.dark.clone()
        },
        theme.light
    );
    assert_eq!(theme.dark.colors.len(), ThemeRole::ALL.len());
    assert_eq!(theme.dark.lamps.len(), SessionPhase::ALL.len());
    assert!(theme.dark.attention_lamps.is_empty());
    assert_eq!(theme.look(true), &theme.dark);
    assert_eq!(theme.look(false), &theme.light);
}

// MARK: - Only here: the rest of a look

#[test]
fn a_closed_state_is_drawn_in_quiets_colour() {
    let mut look = standard_dark();
    look.attention
        .insert("quiet".to_owned(), "#123456".to_owned());
    assert_eq!(
        look.attention_accent(SessionAttention::Closed, &none()),
        "#123456"
    );
    assert_eq!(
        look.attention_accent(SessionAttention::Done, &none()),
        "#30D159"
    );
}

#[test]
fn a_spelling_the_look_does_not_know_falls_back() {
    let look = read(
        r#"{"dark": {"material": "velvet", "menu": {"colors": "plaid", "motion": "jitter"}}}"#,
    )
    .dark;
    assert_eq!(look.widget_material(), WidgetMaterial::Glass);
    assert_eq!(look.menu_colors(), MenuColors::State);
    assert_eq!(look.menu_motion(), MenuMotion::Still);
}

/// On glass the text is drawn for the desktop, which follows the mode; elsewhere for the
/// background. Glass the system cannot draw is frosted, which shows the background.
#[test]
fn text_on_glass_follows_the_mode_and_elsewhere_the_background() {
    let mut look = standard_dark();
    assert_eq!(look.text_background(true, true), "#2C3036");
    assert_eq!(look.text_background(false, true), "#F1F5FB");
    assert_eq!(look.text_background(true, false), "#006996");
    look.set_widget_material(WidgetMaterial::Solid);
    assert_eq!(look.text_background(false, true), "#006996");
    assert_eq!(
        WidgetMaterial::ClearGlass.drawn(false),
        WidgetMaterial::Frosted
    );
    assert_eq!(WidgetMaterial::Solid.drawn(false), WidgetMaterial::Solid);
}

#[test]
fn the_hover_wash_and_the_warning_follow_the_text() {
    let look = standard_dark();
    let timing = WidgetTiming::default();
    let light = look.text_colours("#F1F5FB", &timing);
    let dark = look.text_colours("#006996", &timing);
    assert_eq!(
        (light.dark_text, light.hover_wash, light.warning.as_str()),
        (true, 0.08, "#C18300")
    );
    assert_eq!(
        (dark.dark_text, dark.hover_wash, dark.warning.as_str()),
        (false, 0.12, "#FFD05B")
    );
}

#[test]
fn a_session_counts_in_its_phase_and_an_empty_phase_has_no_entry() {
    let sessions = [
        claude_session(SessionPhase::Idle, moment(1)),
        claude_session(SessionPhase::Idle, moment(2)),
        claude_session(SessionPhase::SessionClosed, moment(3)),
    ];
    let counted = phase_counts(&sessions);
    assert_eq!(
        counted,
        phases([(SessionPhase::Idle, 2), (SessionPhase::SessionClosed, 1)])
    );
    assert_eq!(phase_counts(&[]), BTreeMap::new());
}

/// Only the states shown get a cell, and a gradient to its own colour is no fade.
#[test]
fn a_cell_for_each_state_shown_and_no_fade_to_the_same_colour() {
    let mut look = standard_dark();
    look.set_mark_motion(SessionAttention::Done, LampMotion::Gradient, "#30d159", 2.0);
    let menu_bar = Timing::default().menu_bar;

    let shown = icon_cells(
        counts(3, 0, 2, 0),
        &[SessionAttention::Done, SessionAttention::NeedsPerson],
        &look,
        &none(),
        &menu_bar,
    );

    let attentions: Vec<_> = shown
        .iter()
        .map(|cell| (cell.attention, cell.count))
        .collect();
    assert_eq!(
        attentions,
        [
            (SessionAttention::NeedsPerson, 3),
            (SessionAttention::Done, 2)
        ]
    );
    assert_eq!(shown.get(1).and_then(|cell| cell.fade_to.clone()), None);
    assert_eq!(shown.first().map(|cell| cell.breath_depth), Some(0.65));
}

#[test]
fn every_choice_has_its_title() {
    let titles = |list: &[&str]| list.join(", ");
    assert_eq!(
        titles(&LampMotion::ALL.map(LampMotion::title)),
        "None, Dim, Two-color fade"
    );
    assert_eq!(
        titles(&WidgetMaterial::ALL.map(WidgetMaterial::title)),
        "Glass, Clear glass, Frosted, Solid"
    );
    assert_eq!(
        titles(&ThemeMode::ALL.map(ThemeMode::title)),
        "Auto, Light, Dark"
    );
    assert_eq!(ThemeRole::TimerStale.title(), "Timer, silent too long");
    assert_eq!(ThemeRole::GlassDark.title(), "Glass, dark mode");
}

/// What a style made by hand reads as through the lamp a file would keep for it.
#[test]
fn a_cycle_written_out_of_range_is_held_to_it_with_the_phases_own_as_fallback() {
    let mut look = standard_dark();
    let style = LampStyle {
        color: "#123456".to_owned(),
        motion: LampMotion::Gradient,
        fade_to: "#654321".to_owned(),
        cycle: f64::INFINITY,
    };
    look.set_lamp_style(SessionPhase::Planning, &style);
    assert_eq!(look.lamp_style(SessionPhase::Planning).cycle, 1.5);
    look.restore_default_lamps();
    assert!(look.lamps_are_default());
}

/// A lamp of another state is refused, and nothing is written for it.
#[test]
fn a_refused_lamp_is_not_written() {
    let mut look = standard_dark();
    look.set_lamp(SessionAttention::NeedsPerson, Some(SessionPhase::Failed));
    look.set_lamp(SessionAttention::NeedsPerson, Some(SessionPhase::Executing));
    assert_eq!(look.attention_lamps.get("needsPerson"), None);
}

/// The one switch is on only while the menu's lines take their lamps too, and turning it off
/// gives them back their states' colours.
#[test]
fn following_the_lamps_takes_the_menu_as_well() {
    let mut look = standard_dark();
    for attention in SessionAttention::COUNTED {
        look.set_colour_source(attention, ColourSource::MostSessions);
    }
    assert!(!look.follows_lamps(), "the menu still colours by state");

    look.set_follows_lamps(true);
    look.set_follows_lamps(false);

    assert_eq!(look.menu_colors(), MenuColors::State);
}

/// Only a state that follows most of its sessions depends on their phases; one fixed to a lamp
/// does not.
#[test]
fn a_state_fixed_to_a_lamp_does_not_depend_on_the_phases() {
    let mut look = standard_dark();
    look.set_lamp(SessionAttention::NeedsPerson, Some(SessionPhase::Failed));
    assert!(!look.depends_on_session_phases());
}

/// A file's `attentionMotion` replaces the built-in one whole, and a state it leaves out moves as
/// the built-in theme has it; a movement or a colour it spells wrong is none.
#[test]
fn a_marks_movement_falls_back_state_by_state() {
    let look = read(
        r#"{"dark": {"attentionMotion": {"done": {"motion": "wobble", "fadeTo": "pink", "cycle": 0}}}}"#,
    )
    .dark;

    let needs_you = look.mark_style(SessionAttention::NeedsPerson, &none());
    assert_eq!((needs_you.motion, needs_you.cycle), (LampMotion::Dim, 1.4));
    let done = look.mark_style(SessionAttention::Done, &none());
    assert_eq!(
        (done.motion, done.fade_to.as_str(), done.cycle),
        (LampMotion::Steady, "#FFFFFF", 0.5)
    );
}

/// What the file leaves out of a movement is the mark's own rhythm, and a colour it misspells is
/// the built-in one of that role or state — as Swift's `NSColor(hex:)` falls back.
#[test]
fn a_movement_without_a_cycle_and_a_misspelt_colour_take_the_built_in_ones() {
    let look = read(
        r##"{"dark": {"attentionMotion": {"working": {"motion": "gradient"}},
            "colors": {"timerQuiet": "yellow", "ink": "#010203"},
            "attention": {"done": "green", "working": "#0A0B0C"}}}"##,
    )
    .dark;

    let working = look.attention_motion.get("working").expect("the motion");
    assert_eq!(
        (
            working.motion.as_str(),
            working.fade_to.as_str(),
            working.cycle
        ),
        ("gradient", "#FFFFFF", 1.4)
    );
    assert_eq!(look.color(ThemeRole::TimerQuiet), "#FFD60A");
    assert_eq!(look.color(ThemeRole::Ink), "#010203");
    assert_eq!(look.own_accent(SessionAttention::Done), "#30D159");
    assert_eq!(look.own_accent(SessionAttention::Working), "#0A0B0C");
}

/// A change to a mark keeps what the look had of the rest, and writes the movement only.
#[test]
fn a_change_to_a_mark_keeps_the_rest_of_it() {
    let mut look = standard_dark();
    look.set_mark_motion(
        SessionAttention::Working,
        LampMotion::Gradient,
        "#123456",
        3.0,
    );
    look.set_follows_lamps(true);

    look.change_mark_style(SessionAttention::Working, |style| style.cycle = 4.0);

    let working = look.attention_motion.get("working").expect("the motion");
    assert_eq!(
        (
            working.motion.as_str(),
            working.fade_to.as_str(),
            working.cycle
        ),
        ("gradient", "#123456", 4.0)
    );
    assert_eq!(
        look.own_accent(SessionAttention::Working),
        "#0A85FF",
        "the colour is not written"
    );
}

/// Told to move as the lamp, a menu line takes the lamp's second colour too.
#[test]
fn a_menu_line_that_moves_as_its_lamp_fades_to_the_lamps_colour() {
    let mut look = standard_dark();
    look.set_menu_motion(MenuMotion::Lamp);
    assert_eq!(
        look.menu_mark_style(SessionPhase::WaitingForUser, &none())
            .fade_to,
        "#FFFB00"
    );
}

#[test]
fn a_background_that_is_no_colour_is_the_default_blue() {
    let look = read(r#"{"light": {"background": "sky"}}"#).light;
    assert_eq!(look.widget_background(), "#006996");
}

/// Not zero: an invisible widget cannot be found again by the person who made it invisible.
#[test]
fn the_opacity_set_is_held_to_its_range() {
    let mut look = standard_dark();
    look.set_widget_opacity(0.0);
    assert_eq!(look.opacity, 0.05);
    look.set_widget_opacity(f64::NAN);
    assert_eq!(look.opacity, 0.82);
}

/// A lamp's colour or movement spelled wrong is the phase's own; the rest is the file's.
#[test]
fn a_lamps_wrong_spelling_is_the_phases_own() {
    let look = read(
        r##"{"dark": {"lamps": {"failed": {"color": "red", "motion": "blink", "fadeTo": "#123456", "cycle": 4}}}}"##,
    )
    .dark;
    let failed = look.lamp_style(SessionPhase::Failed);
    assert_eq!(
        (failed.color.as_str(), failed.motion),
        ("#FF453A", LampMotion::Dim)
    );
    assert_eq!((failed.fade_to.as_str(), failed.cycle), ("#123456", 4.0));
}

/// A lamp differs from the built-in one by its second colour or its cycle alone.
#[test]
fn a_lamp_that_differs_only_in_its_fade_or_its_cycle_is_not_the_default() {
    let mut look = standard_dark();
    look.change_lamp_style(SessionPhase::Idle, |style| {
        "#000000".clone_into(&mut style.fade_to);
    });
    assert!(!look.lamps_are_default());

    let mut look = standard_dark();
    look.change_lamp_style(SessionPhase::Idle, |style| style.cycle = 3.0);
    assert!(!look.lamps_are_default());
}

#[test]
fn an_empty_cell_does_not_breathe_either() {
    assert_eq!(
        breathing(&cells(&standard_dark(), counts(0, 0, 1, 1))),
        [] as [usize; 0]
    );
}

/// The sphere's switches are the file's; only its numbers are held to a range.
#[test]
fn the_spheres_switches_survive_its_numbers_being_held() {
    let look = read(r#"{"dark": {"sphere": {"halo": false, "sway": false, "swell": false, "haloBreathes": false}}}"#).dark;
    let motion = look.sphere_motion();
    assert!(!(motion.halo || motion.sway || motion.swell || motion.halo_breathes));
}

/// The Timing page's table as Swift spells it: title, key, range and unit, and the default.
#[test]
fn the_timing_page_offers_swifts_numbers() {
    use agent_watch_core::theme::{DotTiming, MenuBarTiming, TimingField};
    fn rows<Group: Default>(fields: &[TimingField<Group>]) -> Vec<String> {
        let standard = Group::default();
        fields
            .iter()
            .map(|field| {
                format!(
                    "{} | {} | {}...{} {:?} | {}",
                    field.title,
                    field.key,
                    field.range.start(),
                    field.range.end(),
                    field.unit,
                    (field.get)(&standard)
                )
            })
            .collect()
    }
    assert_eq!(
        rows(&WidgetTiming::fields()),
        [
            "Highlight lasts | highlightSeconds | 1...15 Seconds | 5",
            "Highlight pulse | highlightPulseSeconds | 0.2...2 Seconds | 0.5",
            "Highlight fades to | highlightPulseLow | 0...1 Fraction | 0.2",
            "Row card opens after | hoverCardDelay | 0...3 Seconds | 0.5",
            "Row moves in | rowMoveSeconds | 0.1...2 Seconds | 0.45",
            "Order example changes every | orderExampleStep | 1...6 Seconds | 2",
            "Dimming disc lamp fades to | lampDimDisc | 0...1 Fraction | 0.55",
            "Dimming ring lamp fades to | lampDimRing | 0...1 Fraction | 0.3",
            "Hovered row wash, light | hoverWashLight | 0...0.5 Fraction | 0.08",
            "Hovered row wash, dark | hoverWashDark | 0...0.5 Fraction | 0.12",
            "Counter border, needs you | counterBorder | 0...1 Fraction | 0.6",
            "Counter border, otherwise | counterBorderQuiet | 0...1 Fraction | 0.25",
            "Glass tint | glassTint | 0...1 Fraction | 0.5",
        ]
    );
    assert_eq!(
        rows(&MenuBarTiming::fields()),
        [
            "Empty mark | emptyMark | 0...1 Fraction | 0.4",
            "Needs You dims by | dimNeedsYou | 0...1 Fraction | 0.65",
            "Other states dim by | dimOthers | 0...1 Fraction | 0.45",
        ]
    );
    assert_eq!(
        rows(&DotTiming::fields()),
        [
            "Ring diameter | ringDiameter | 20...34 Points | 24",
            "Distance from the side | inset | 0...80 Points | 28",
        ]
    );
}

/// Each number of the page is read from the file under its own key.
#[test]
fn each_timing_number_is_read_under_its_key() {
    let timing = read(
        r#"{"timing": {"widget": {"hoverCardDelay": 1.5, "glassTint": 0.25}, "menuBar": {"dimOthers": 0.1}, "dot": {"inset": 3}}}"#,
    )
    .timing;
    assert_eq!(
        (timing.widget.hover_card_delay, timing.widget.glass_tint),
        (1.5, 0.25)
    );
    assert_eq!(
        (timing.widget.row_move_seconds, timing.menu_bar.dim_others),
        (0.45, 0.1)
    );
    assert_eq!((timing.dot.inset, timing.dot.ring_diameter), (3.0, 24.0));
}

/// The phases' names as the settings window shows them.
#[test]
fn the_phases_are_named_as_swift_names_them() {
    assert_eq!(
        SessionPhase::ALL.map(phase_settings_name).join(", "),
        "Idle, Planning, Working, Waiting for you, Waiting for subtasks, Completed, Failed, \
         Limit reached, Terminal closed, No signal, Session closed"
    );
    assert_eq!(
        phase_explanation(SessionPhase::WaitingForUser),
        "The turn has stopped until you answer — a permission request, a choice, or an MCP \
         server's question."
    );
}

/// What the built-in theme gives each state when nothing is chosen.
#[test]
fn the_states_own_colours_and_movements_as_shipped() {
    let look = standard_dark();
    let own: Vec<String> = SessionAttention::ALL
        .into_iter()
        .map(|state| look.own_accent(state))
        .collect();
    assert_eq!(own, ["#FF9F0A", "#0A85FF", "#30D159", "#9E9E9E", "#9E9E9E"]);
    let closed = look.mark_style(SessionAttention::Closed, &none());
    assert_eq!(
        (closed.motion, closed.cycle, closed.fade_to.as_str()),
        (LampMotion::Steady, 1.4, "#FFFFFF")
    );
    assert_eq!(look.widget_material(), WidgetMaterial::Glass);
    assert_eq!(look.menu_motion(), MenuMotion::Still);
}
