//! What the settings window does to a theme — the `ThemeEditingTests` cases about the theme, with
//! the window played by the steps its shell takes — and the rules of the editor's fields and
//! notes.

use std::collections::BTreeMap;

use agent_watch_core::json::JsonValue;
use agent_watch_core::theme::{
    LampMotion, Look, MenuMotion, OPACITY_RANGE, Sphere, Theme, TimingUnit, WidgetMaterial,
    default_lamp_style,
};
use agent_watch_core::theme_editor::{
    Edit, FOLDER_NOTE, PREVIEW_COUNTS, PREVIEW_COUNTS_SECONDS, PREVIEW_LINES, SAMPLE_PHASES,
    ThemeScope, corner_written, cycle_applies, edited, fade_to_applies, material_note, name_note,
    opacity_applies, opacity_text, preview_lines_move, slider_text, state_colour_help, themes_note,
};
use agent_watch_core::theme_store::{
    NEW_NAME, ThemeProblem, ThemeShelf, available_file, select, write_target,
};
use agent_watch_core::widget_settings::SettingWrite;
use agent_watch_core::{SessionAttention, SessionPhase};

/// The settings window over a shelf and a settings file, taking the steps its shell takes.
struct Window {
    shelf: ThemeShelf,
    settings: BTreeMap<String, JsonValue>,
    scope: ThemeScope,
    problem: Option<ThemeProblem>,
    /// The files the folder holds, by name.
    files: Vec<String>,
}

impl Window {
    fn new() -> Self {
        Self {
            shelf: ThemeShelf::default(),
            settings: BTreeMap::new(),
            scope: ThemeScope::Both,
            problem: None,
            files: Vec::new(),
        }
    }

    fn write(&mut self, write: SettingWrite) {
        self.settings.insert(write.key.to_owned(), write.value);
    }

    fn theme(&self) -> Theme {
        self.shelf.theme(&self.settings)
    }

    fn create(&mut self, source: &Theme, name: &str) -> Theme {
        let theme = self.shelf.new_theme(source, name);
        self.add(theme.clone());
        theme
    }

    fn add(&mut self, theme: Theme) {
        let file = available_file(&theme.name, |file| {
            self.files.iter().any(|held| held == file)
        });
        self.files.push(file.clone());
        let write = self.shelf.added(theme, &file);
        self.write(write);
    }

    fn change_theme(&mut self, change: impl Fn(&mut Theme)) {
        let Some(Edit {
            copy,
            theme,
            previous,
        }) = edited(&self.shelf, &self.settings, change)
        else {
            return;
        };
        if let Some(copy) = copy {
            self.add(copy);
        }
        match self.shelf.save(&theme, &previous) {
            Ok(Some(saved)) => {
                let target = write_target(self.shelf.file(&previous), &saved.name, |file| {
                    self.files.iter().any(|held| held == file)
                });
                self.files
                    .retain(|held| Some(held) != target.removes.as_ref());
                if !self.files.contains(&target.file) {
                    self.files.push(target.file.clone());
                }
                if let Some(write) =
                    self.shelf
                        .saved(saved, &previous, &target.file, &self.settings)
                {
                    self.write(write);
                }
                self.problem = None;
            }
            Ok(None) => self.problem = None,
            Err(problem) => self.problem = Some(problem),
        }
    }

    fn edit_theme(&mut self, change: impl Fn(&mut Look)) {
        let scope = self.scope;
        self.change_theme(|theme| scope.apply(theme, &change));
    }
}

// MARK: - ThemeEditingTests

/// The built-in theme is never written. The first change makes a copy of it, puts the copy in
/// use, and lands in both of its looks unless told otherwise.
#[test]
fn the_first_change_to_the_built_in_theme_goes_into_a_copy_and_both_looks() {
    let mut window = Window::new();

    window.edit_theme(|look| look.set_widget_opacity(0.5));

    let theme = window.theme();
    assert_eq!(theme.name, "Default copy");
    assert!((theme.light.widget_opacity() - 0.5).abs() < 0.0001);
    assert!((theme.dark.widget_opacity() - 0.5).abs() < 0.0001);
    assert_eq!(window.problem, None);
    assert_eq!(
        window.shelf.themes().first(),
        Some(&Theme::standard()),
        "the built-in theme itself did not change"
    );
    assert_eq!(window.files, ["Default copy.json"]);
}

/// Told to, a change goes into one look only, and the editor shows that look.
#[test]
fn a_change_can_go_into_one_look_only() {
    let mut window = Window::new();
    window.scope = ThemeScope::Light;

    window.edit_theme(|look| look.set_background("#112233"));

    let theme = window.theme();
    assert_eq!(theme.light.background, "#112233");
    assert_eq!(theme.dark.background, Theme::standard().dark.background);
    assert_eq!(window.scope.edited_look(&theme, true).background, "#112233");
}

/// A name already taken is refused and said, and the theme keeps the one it had.
#[test]
fn a_rename_to_a_taken_name_is_refused_and_said() {
    let mut window = Window::new();
    window.create(&Theme::standard(), "Other");
    window.create(&Theme::standard(), "Mine");

    window.change_theme(|theme| "Other".clone_into(&mut theme.name));

    assert_eq!(window.theme().name, "Mine");
    assert_eq!(
        window.problem,
        Some(ThemeProblem::NameTaken("Other".to_owned()))
    );

    window.change_theme(|theme| "Renamed".clone_into(&mut theme.name));

    assert_eq!(window.theme().name, "Renamed");
    assert_eq!(window.problem, None);
    assert_eq!(window.files, ["Other.json", "Renamed.json"]);
}

/// A new theme is the built-in colours under a free name, in use. Which page opens is the
/// shell's.
#[test]
fn a_new_theme_opens_in_the_editor() {
    let mut window = Window::new();

    window.create(&Theme::standard(), NEW_NAME);

    assert_eq!(window.theme().name, "New Theme");
}

/// Editing a theme from the list puts it in use first: the editor changes what is on screen.
#[test]
fn editing_from_the_list_puts_the_theme_in_use() {
    let mut window = Window::new();
    let first = window.create(&Theme::standard(), "First");
    window.create(&Theme::standard(), "Second");

    window.write(select(&first));

    assert_eq!(window.theme().name, "First");
}

#[test]
fn deleting_from_the_list_falls_back_to_the_built_in_theme() {
    let mut window = Window::new();
    let mine = window.create(&Theme::standard(), "Mine");

    assert_eq!(window.shelf.deletable(&mine), Ok("Mine.json"));
    if let Some(write) = window.shelf.deleted(&mine, &window.settings) {
        window.write(write);
    }

    assert_eq!(window.theme(), Theme::standard());
    assert_eq!(window.shelf.custom_themes().count(), 0);
}

/// A change that changes nothing — Return in the name field, the colour a well already shows —
/// leaves the built-in theme uncopied and says nothing is wrong.
#[test]
fn a_change_that_changes_nothing_copies_nothing() {
    let mut window = Window::new();

    window.change_theme(|theme| "Default".clone_into(&mut theme.name));
    window.edit_theme(|look| {
        let background = look.background.clone();
        look.set_background(&background);
    });

    assert_eq!(window.theme(), Theme::standard());
    assert_eq!(window.shelf.themes(), [Theme::standard()]);
    assert_eq!(window.problem, None);
    assert!(window.files.is_empty());
}

/// Into both looks, a change to one thing about a state's mark keeps what else each look has:
/// the light look's fade is not the dark look's.
#[test]
#[expect(
    clippy::float_cmp,
    reason = "the cycles are the numbers set, not ones computed"
)]
fn a_change_to_both_looks_keeps_what_each_look_has_of_its_own() {
    let mut window = Window::new();
    window.scope = ThemeScope::Light;
    window.edit_theme(|look| {
        look.set_mark_motion(
            SessionAttention::Working,
            LampMotion::Gradient,
            "#112233",
            3.0,
        );
        look.change_lamp_style(SessionPhase::Executing, |style| {
            "#445566".clone_into(&mut style.fade_to);
        });
    });
    window.scope = ThemeScope::Both;

    window.edit_theme(|look| {
        look.change_mark_style(SessionAttention::Working, |style| style.cycle = 6.0);
        look.change_lamp_style(SessionPhase::Executing, |style| style.cycle = 7.0);
    });

    let theme = window.theme();
    let none = BTreeMap::new();
    let light = theme.light.mark_style(SessionAttention::Working, &none);
    let dark = theme.dark.mark_style(SessionAttention::Working, &none);
    let standard = Theme::standard()
        .dark
        .mark_style(SessionAttention::Working, &none);
    assert_eq!((light.cycle, dark.cycle), (6.0, 6.0));
    assert_eq!(
        (light.fade_to.as_str(), light.motion),
        ("#112233", LampMotion::Gradient)
    );
    assert_eq!(dark.motion, standard.motion);
    assert_eq!(
        theme.light.lamp_style(SessionPhase::Executing).fade_to,
        "#445566"
    );
    assert_eq!(
        theme.dark.lamp_style(SessionPhase::Executing).fade_to,
        Theme::standard()
            .dark
            .lamp_style(SessionPhase::Executing)
            .fade_to
    );
    assert_eq!(theme.dark.lamp_style(SessionPhase::Executing).cycle, 7.0);
}

/// However far the slider goes, the widget stays findable: an opacity of nothing would be a
/// widget nobody can see to put back.
#[test]
fn the_opacity_cannot_reach_invisible() {
    let mut window = Window::new();

    window.edit_theme(|look| look.set_widget_opacity(0.0));

    assert!(*OPACITY_RANGE.start() > 0.0);
    assert!((window.theme().dark.widget_opacity() - OPACITY_RANGE.start()).abs() < 0.0001);
}

/// A colour chosen on one lamp's row changes that phase alone; Restore Default Lamps puts every
/// row back.
#[test]
fn a_lamp_changes_alone_and_the_reset_puts_every_lamp_back() {
    let mut window = Window::new();

    window.edit_theme(|look| {
        look.change_lamp_style(SessionPhase::Executing, |style| {
            "#123456".clone_into(&mut style.color);
        });
        look.change_lamp_style(SessionPhase::Failed, |style| {
            style.motion = LampMotion::Steady;
        });
    });

    let look = window.theme().dark;
    assert_eq!(look.lamp_style(SessionPhase::Executing).color, "#123456");
    assert_eq!(
        look.lamp_style(SessionPhase::Failed).motion,
        LampMotion::Steady
    );
    for phase in SessionPhase::ALL {
        if phase != SessionPhase::Executing && phase != SessionPhase::Failed {
            assert_eq!(
                look.lamp_style(phase),
                default_lamp_style(phase),
                "{phase:?}"
            );
        }
    }

    window.edit_theme(Look::restore_default_lamps);

    assert!(window.theme().dark.lamps_are_default());
    assert!(window.theme().light.lamps_are_default());
}

/// A file dropped into the folder, or a theme in use corrected there, is read when a page that
/// shows themes opens — and the widget is told when the theme in use changed.
#[test]
fn a_page_that_shows_themes_reads_the_folder_again() {
    let mut window = Window::new();
    window.create(&Theme::standard(), "Mine");
    let folder: [(&str, &[u8]); 2] = [
        (
            "Dropped.json",
            br##"{"name": "Dropped", "dark": {"background": "#112233"}}"##,
        ),
        (
            "Mine.json",
            br##"{"name": "Mine", "dark": {"background": "#445566"}}"##,
        ),
    ];

    assert!(window.shelf.reload(folder, &window.settings));
    assert!(
        window
            .shelf
            .themes()
            .iter()
            .any(|theme| theme.name == "Dropped")
    );
    assert_eq!(window.theme().dark.background, "#445566");

    assert!(
        !window.shelf.reload(folder, &window.settings),
        "read again, and nothing in use changed"
    );
}

// MARK: - The editor's fields and notes

#[test]
fn the_editor_shows_the_look_it_writes_into() {
    let theme = Theme::standard();
    assert!(ThemeScope::Both.shows_dark(true));
    assert!(!ThemeScope::Both.shows_dark(false));
    assert!(!ThemeScope::Light.shows_dark(true));
    assert!(ThemeScope::Dark.shows_dark(false));
    assert_eq!(ThemeScope::Dark.edited_look(&theme, false), &theme.dark);
    assert_eq!(ThemeScope::Both.edited_look(&theme, false), &theme.light);
    assert_eq!(ThemeScope::default(), ThemeScope::Both);
    let titles: Vec<&str> = ThemeScope::ALL.into_iter().map(ThemeScope::title).collect();
    assert_eq!(titles, ["Light and Dark", "Light", "Dark"]);
}

/// Each material says what it does; glass the system cannot draw says so instead, and a panel
/// drawn solid has no opacity to set.
#[test]
fn the_material_note_and_the_opacity_follow_what_is_drawn() {
    let without = "Glass needs macOS 26. Until then the widget is drawn frosted, and a Mac that has it draws glass.";
    assert_eq!(material_note(WidgetMaterial::Glass, false), without);
    assert_eq!(material_note(WidgetMaterial::ClearGlass, false), without);
    assert_eq!(
        material_note(WidgetMaterial::Glass, true),
        "Glass is recommended: the desktop shows through, and the colour keeps text readable."
    );
    assert_eq!(
        material_note(WidgetMaterial::ClearGlass, true),
        "Clear glass shows more of the desktop. Best on a quiet wallpaper."
    );
    assert_eq!(
        material_note(WidgetMaterial::Frosted, false),
        "Frosted blurs what is behind the widget."
    );
    assert_eq!(
        material_note(WidgetMaterial::Solid, true),
        "Solid hides the desktop entirely, so opacity does not apply. Best on a busy wallpaper."
    );
    assert!(opacity_applies(WidgetMaterial::Glass, false));
    assert!(!opacity_applies(WidgetMaterial::Solid, true));
    assert_eq!(opacity_text(0.824), "82%");
    assert_eq!(opacity_text(0.826), "83%");
}

/// The second colour is the fade's, the cycle is a movement's; a state's colour taken from a
/// lamp is not chosen, and its help names the lamp.
#[test]
fn a_field_applies_only_where_it_does_something() {
    assert!(fade_to_applies(LampMotion::Gradient));
    assert!(!fade_to_applies(LampMotion::Dim));
    assert!(cycle_applies(LampMotion::Dim));
    assert!(cycle_applies(LampMotion::Gradient));
    assert!(!cycle_applies(LampMotion::Steady));
    assert_eq!(state_colour_help(None), "This state's own colour.");
    assert_eq!(
        state_colour_help(Some(SessionPhase::WaitingForUser)),
        "Taken from the Waiting for you lamp."
    );

    let mut sphere = Sphere {
        halo: true,
        halo_breathes: true,
        ..Sphere::default()
    };
    assert!(sphere.breath_applies());
    sphere.halo = false;
    assert!(!sphere.breath_applies());
    sphere.halo = true;
    sphere.halo_breathes = false;
    assert!(!sphere.breath_applies());
}

/// Under the name: what went wrong, else what a change to the built-in theme does, else what a
/// change does.
#[test]
fn the_name_note_says_the_problem_first_then_what_a_change_does() {
    let mut window = Window::new();
    assert_eq!(
        name_note(None, &window.theme()),
        "Default is built in. The first change makes a copy of it, and the copy is used from then on."
    );
    assert_eq!(name_note(Some("Wrong."), &window.theme()), "Wrong.");
    let mine = window.create(&Theme::standard(), "Mine");
    assert_eq!(
        name_note(None, &mine),
        "Every change is used and saved at once. A theme has a look for light and one for dark; “Light and Dark” changes both."
    );
}

#[test]
fn the_themes_note_says_the_problem_then_the_unreadable_files() {
    let unreadable = ["a.json: bad".to_owned(), "b.json: worse".to_owned()];
    assert_eq!(themes_note(Some("Wrong."), &unreadable), "Wrong.");
    assert_eq!(
        themes_note(None, &unreadable),
        "Some theme files could not be read: a.json: bad; b.json: worse"
    );
    assert_eq!(
        themes_note(None, &[]),
        "A theme holds every colour and animation, the widget's panel included, for light and dark."
    );
    assert_eq!(
        FOLDER_NOTE,
        "Themes are JSON files in the Themes folder, so they can also be shared and edited by hand."
    );
}

/// Each number of the Timing page in its unit; points are written whole, and the beacon's corner
/// as the file spells it.
#[test]
#[expect(clippy::float_cmp, reason = "a rounded number is whole")]
fn the_timing_page_shows_and_writes_each_number_in_its_unit() {
    assert_eq!(TimingUnit::Seconds.text(1.26), "1.3 s");
    assert_eq!(TimingUnit::Fraction.text(0.5), "0.50 ");
    assert_eq!(TimingUnit::Points.text(24.0), "24 pt");
    assert_eq!(slider_text(1.4, 1, "s"), "1.4 s");
    assert_eq!(TimingUnit::Points.written(23.5), 24.0);
    assert_eq!(TimingUnit::Seconds.written(0.25), 0.25);
    assert_eq!(TimingUnit::Fraction.written(0.25), 0.25);
    assert_eq!(corner_written(true), "topRight");
    assert_eq!(corner_written(false), "topLeft");
}

/// Restore Default Timing and Restore Default Sphere are changes like any other: the built-in
/// theme is copied first, and a theme already at its defaults is not written.
#[test]
fn restoring_the_defaults_is_a_change_like_any_other() {
    let mut window = Window::new();
    window.change_theme(|theme| theme.timing = Theme::standard().timing);
    window.edit_theme(|look| look.sphere = Sphere::default());
    assert!(window.files.is_empty());

    window.edit_theme(|look| look.sphere.sway = !Sphere::default().sway);
    window.edit_theme(|look| look.sphere = Sphere::default());
    assert_eq!(window.theme().dark.sphere, Sphere::default());
    assert_eq!(window.theme().name, "Default copy");
}

// MARK: - The editor's examples

/// The examples play Swift's made-up sessions, so both shells show the same day.
#[test]
#[expect(clippy::float_cmp, reason = "the period is the number written")]
fn the_examples_play_the_same_made_up_sessions() {
    assert_eq!(
        SAMPLE_PHASES,
        [
            SessionPhase::WaitingForUser,
            SessionPhase::Executing,
            SessionPhase::Completed
        ]
    );
    let counts = PREVIEW_COUNTS.map(|counts| {
        (
            counts.needs_person,
            counts.working,
            counts.done,
            counts.quiet,
        )
    });
    assert_eq!(
        counts,
        [(1, 3, 1, 6), (2, 3, 1, 5), (1, 3, 2, 5), (0, 3, 3, 5)]
    );
    assert_eq!(PREVIEW_COUNTS_SECONDS, 3.0);
    assert_eq!(
        PREVIEW_LINES,
        [
            ("Rewrite the ingress", SessionPhase::WaitingForUser),
            ("Port the probe", SessionPhase::Failed),
            ("Monitoring AI sessions", SessionPhase::Executing),
            ("Docs for the project", SessionPhase::Completed),
            ("Background script", SessionPhase::Idle),
        ]
    );
}

/// The menu example draws frames only while one of its marks moves: a still mark drawn again a
/// dozen times a second would be work with nothing to show for it.
#[test]
fn the_menu_example_draws_frames_only_while_a_mark_moves() {
    let none = BTreeMap::new();
    let mut look = Theme::standard().dark;
    assert!(
        !preview_lines_move(&look, &none),
        "the built-in menu holds still"
    );

    look.set_menu_motion(MenuMotion::State);
    assert!(preview_lines_move(&look, &none));

    for attention in [
        SessionAttention::NeedsPerson,
        SessionAttention::Working,
        SessionAttention::Done,
        SessionAttention::Quiet,
    ] {
        look.set_mark_motion(attention, LampMotion::Steady, "#FFFFFF", 1.4);
    }
    assert!(!preview_lines_move(&look, &none));

    look.set_mark_motion(SessionAttention::Quiet, LampMotion::Dim, "#FFFFFF", 1.4);
    assert!(preview_lines_move(&look, &none), "the idle line moves too");
}
