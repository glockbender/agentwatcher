//! Which program of an agent the app starts, and what a person can choose from.

use agent_watch_core::agent_program::{
    AgentPrograms, DESKTOP, DesktopProgram, ProgramOption, ProgramPath,
};

fn desktop(path: &str, version: Option<&str>, modified: Option<f64>) -> DesktopProgram {
    DesktopProgram {
        path: path.to_owned(),
        key: path.to_owned(),
        version: version.map(str::to_owned),
        modified,
    }
}

fn other(path: &str) -> ProgramPath {
    link(path, path)
}

/// A path that leads to another file.
fn link(path: &str, target: &str) -> ProgramPath {
    ProgramPath {
        path: path.to_owned(),
        key: target.to_owned(),
    }
}

fn used(programs: &AgentPrograms) -> Option<&str> {
    programs.used.as_ref().map(|program| program.path.as_str())
}

fn paths(programs: &AgentPrograms) -> Vec<&str> {
    programs
        .list
        .iter()
        .map(|program| program.path.as_str())
        .collect()
}

#[test]
fn the_desktop_apps_program_comes_first() {
    let programs = AgentPrograms::new(
        &[desktop("/app/claude", Some("2.1.354"), None)],
        &[other("/brew/claude"), other("/npm/claude")],
        None,
    );
    assert_eq!(
        paths(&programs),
        ["/app/claude", "/brew/claude", "/npm/claude"]
    );
    assert_eq!(used(&programs), Some("/app/claude"));
    assert_eq!(programs.selected(), Some(DESKTOP));
    assert_eq!(programs.note(), None);
}

#[test]
fn without_a_desktop_app_the_first_one_found_is_started() {
    let programs = AgentPrograms::new(&[], &[other("/brew/claude"), other("/npm/claude")], None);
    assert_eq!(used(&programs), Some("/brew/claude"));
    assert_eq!(programs.selected(), Some("/brew/claude"));
}

#[test]
fn the_highest_version_of_the_desktop_app_is_taken_by_its_parts() {
    let programs = AgentPrograms::new(
        &[
            desktop("/2.1.99", Some("2.1.99"), Some(9.0)),
            desktop("/2.1.354", Some("2.1.354"), Some(1.0)),
            desktop("/2.1.100", Some("2.1.100"), Some(5.0)),
        ],
        &[],
        None,
    );
    assert_eq!(paths(&programs), ["/2.1.354"]);
}

#[test]
fn programs_without_a_version_go_by_time_and_after_those_with_one() {
    let old = desktop("/old", None, Some(1.0));
    let new = desktop("/new", None, Some(2.0));
    let undated = desktop("/undated", None, None);
    let versioned = desktop("/versioned", Some("0.1"), None);
    let first = |programs: &[DesktopProgram]| {
        used(&AgentPrograms::new(programs, &[], None)).map(str::to_owned)
    };
    assert_eq!(
        first(&[undated.clone(), old.clone(), new.clone()]).as_deref(),
        Some("/new")
    );
    assert_eq!(
        first(&[new, versioned, old, undated]).as_deref(),
        Some("/versioned")
    );
}

/// On the owner's Mac `~/.local/bin/codex` is a link to the desktop app's program.
#[test]
fn a_link_to_a_known_program_is_not_a_second_one() {
    let programs = AgentPrograms::new(
        &[
            desktop("/app/2", Some("2"), None),
            desktop("/app/1", Some("1"), None),
        ],
        &[
            link("/bin/codex", "/app/2"),
            link("/bin/codex-old", "/app/1"),
            link("/brew/codex", "/cellar/codex"),
            link("/usr/codex", "/cellar/codex"),
        ],
        None,
    );
    assert_eq!(paths(&programs), ["/app/2", "/brew/codex"]);
}

#[test]
fn a_choice_is_started_and_the_desktop_one_outlives_its_version() {
    let others = [other("/brew/claude"), link("/npm/claude", "/lib/claude")];
    let before = [desktop("/app/1", Some("1"), None)];
    let after = [desktop("/app/2", Some("2"), None)];

    let chosen = AgentPrograms::new(&before, &others, Some(&other("/brew/claude")));
    assert_eq!(used(&chosen), Some("/brew/claude"));
    assert_eq!(chosen.selected(), Some("/brew/claude"));
    assert_eq!(chosen.missing, None);

    // The path in the file may be spelled another way: the keys tell.
    let spelled = AgentPrograms::new(&before, &others, Some(&link("/other/way", "/lib/claude")));
    assert_eq!(used(&spelled), Some("/npm/claude"));
    assert_eq!(spelled.selected(), Some("/npm/claude"));

    for desktop in [&before, &after] {
        let chosen = AgentPrograms::new(desktop, &others, Some(&other(DESKTOP)));
        assert_eq!(used(&chosen), Some(desktop[0].path.as_str()));
        assert_eq!(chosen.selected(), Some(DESKTOP));
    }
}

/// The installer of the command line may turn its program into a link to the desktop app's, and
/// leave it on an older version.
#[test]
fn a_chosen_path_that_leads_into_the_desktop_app_means_that_app() {
    let programs = AgentPrograms::new(
        &[
            desktop("/app/1", Some("1"), None),
            desktop("/app/2", Some("2"), None),
        ],
        &[link("/bin/codex", "/app/1"), other("/brew/codex")],
        Some(&link("/bin/codex", "/app/1")),
    );
    assert_eq!(used(&programs), Some("/app/2"));
    assert_eq!(programs.selected(), Some(DESKTOP));
    assert_eq!(programs.missing, None);
}

#[test]
fn a_choice_that_is_gone_is_kept_and_named_beside_what_is_started() {
    let programs = AgentPrograms::new(
        &[desktop("/app/claude", Some("2.1.354"), None)],
        &[],
        Some(&other("/brew/claude")),
    );
    assert_eq!(used(&programs), Some("/app/claude"));
    assert_eq!(programs.selected(), Some("/brew/claude"));
    assert_eq!(
        programs.options(),
        [
            ProgramOption {
                title: "/brew/claude \u{2014} not available".to_owned(),
                stored: "/brew/claude".to_owned(),
            },
            ProgramOption {
                title: "Desktop app \u{00b7} 2.1.354".to_owned(),
                stored: DESKTOP.to_owned(),
            },
        ]
    );
    assert_eq!(
        programs.note().as_deref(),
        Some(
            "The chosen program is not available now. Agent Watch uses /app/claude until it is back."
        )
    );

    let without_the_app = AgentPrograms::new(&[], &[other("/brew/claude")], Some(&other(DESKTOP)));
    assert_eq!(used(&without_the_app), Some("/brew/claude"));
    assert_eq!(
        without_the_app.options()[0].title,
        "Desktop app \u{2014} not available"
    );
}

#[test]
fn there_is_a_choice_only_between_two() {
    let one = AgentPrograms::new(&[], &[other("/brew/claude")], None);
    assert!(one.options().is_empty());

    let two = AgentPrograms::new(&[desktop("/app/codex", None, None)], &[other("/b")], None);
    let titles: Vec<String> = two
        .options()
        .into_iter()
        .map(|option| option.title)
        .collect();
    assert_eq!(titles, ["Desktop app", "/b"]);
}

#[test]
fn with_no_program_at_all_there_is_nothing_to_start_or_to_choose() {
    for chosen in [None, Some(other(DESKTOP)), Some(other("/brew/claude"))] {
        let programs = AgentPrograms::new(&[], &[], chosen.as_ref());
        assert_eq!(programs.used, None);
        assert!(programs.options().is_empty());
        assert_eq!(programs.note(), None);
    }
}
