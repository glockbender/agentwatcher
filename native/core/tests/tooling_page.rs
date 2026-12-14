//! The Tooling page as data and its guide — the agent cases of `ToolingReportTests`, the
//! `ToolingSetupTests` cases that are not about drawing, and the two `HUDRowLayoutTests` cases
//! about the page's words — with the disk played by a reading the test hands in.
//!
//! The IDE cases of `ToolingReportTests` are step 5.6's, with the IDE section.

use std::collections::BTreeSet;

use agent_watch_core::agent_install::{InstallationState, SetupStep};
use agent_watch_core::settings_pages::IconHome;
use agent_watch_core::tooling_page::{
    Action, FolderReading, Press, Row, Section, ToolingModel, ToolingReading, agent_sections,
    sender_note,
};
use agent_watch_core::tooling_text::{
    MISSING_FOLDER_TEXT, OTHER_FOLDERS_TITLE, agent_installation_text, complaint,
    folder_hooks_title, hook_action_title, hook_next_step, hook_state_text,
    hooks_installed_message, other_folders_text, setup_connection_text, setup_widget_toggle_text,
};
use agent_watch_core::wire::AgentSource;

const CLAUDE: AgentSource = AgentSource::Claude;
const CODEX: AgentSource = AgentSource::Codex;

fn incomplete() -> InstallationState {
    InstallationState::Incomplete {
        missing: vec!["Stop".to_owned()],
    }
}

fn stale(path: &str) -> InstallationState {
    InstallationState::Stale {
        sender_paths: vec![path.to_owned()],
    }
}

/// The page as `ToolingReportTests` builds it: one state for every agent's default folder, and
/// the listed folders all Codex's. The home is not the folders' own, as on the machine the
/// Swift tests run on.
fn report(hook_state: &InstallationState, folders: &[FolderReading]) -> Vec<Section> {
    report_at(hook_state, folders, Some("/Users/tester"))
}

fn report_at(
    hook_state: &InstallationState,
    folders: &[FolderReading],
    home: Option<&str>,
) -> Vec<Section> {
    agent_sections(
        |_| hook_state.clone(),
        |source| format!("/Users/someone/.{}/hooks.json", source.name()),
        |source| {
            if source == CODEX {
                folders.to_vec()
            } else {
                Vec::new()
            }
        },
        home,
    )
}

fn folder(path: &str, exists: bool, state: InstallationState) -> FolderReading {
    FolderReading {
        folder: path.to_owned(),
        is_default: false,
        exists,
        state,
        hooks_path: format!("{path}/hooks.json"),
    }
}

fn rows(sections: &[Section]) -> Vec<&Row> {
    sections.iter().flat_map(|section| &section.rows).collect()
}

fn section<'a>(sections: &'a [Section], title: &str) -> &'a Section {
    sections
        .iter()
        .find(|section| section.title == title)
        .expect("every agent has a section")
}

fn presses(actions: &[Action]) -> Vec<Press> {
    actions.iter().map(|action| action.press.clone()).collect()
}

// MARK: - ToolingReportTests

#[test]
fn the_page_offers_default_hooks_for_each_agent() {
    let sections = report(&InstallationState::Absent, &[]);

    assert_eq!(
        sections
            .iter()
            .map(|section| section.title.as_str())
            .collect::<Vec<_>>(),
        AgentSource::ALL.map(AgentSource::shown_name).to_vec(),
        "one section per agent, in the order the agents are declared"
    );
    assert_eq!(
        rows(&sections)
            .iter()
            .flat_map(|row| presses(&row.actions))
            .collect::<Vec<_>>(),
        AgentSource::ALL
            .into_iter()
            .flat_map(|source| [Press::DefaultHooks(source), Press::AddFolder(source)])
            .collect::<Vec<_>>()
    );
}

/// Which file each integration writes into: what the menu line could not carry. The row that
/// offers another folder is not an integration and writes into nothing.
#[test]
fn every_row_names_the_file_it_writes() {
    let listed = [folder(
        "/Users/someone/.codex-work",
        true,
        InstallationState::Absent,
    )];
    let sections = report(&InstallationState::Absent, &listed);
    let rows: Vec<_> = rows(&sections)
        .into_iter()
        .filter(|row| row.title != OTHER_FOLDERS_TITLE)
        .collect();

    assert_eq!(rows.len(), 3);
    for row in rows {
        assert!(
            row.details
                .iter()
                .any(|detail| detail.contains("hooks.json")),
            "{} does not say which file it writes: {:?}",
            row.title,
            row.details
        );
    }
}

/// The state the app must not offer to fix: its only repair is a write, over a file whose
/// contents nobody can state.
#[test]
fn a_file_nobody_can_read_offers_no_press_and_says_why() {
    let sections = report(&InstallationState::Unreadable, &[]);
    let hooks = rows(&sections)
        .into_iter()
        .find(|row| row.title == "Hooks")
        .expect("a hooks row");

    assert!(hooks.actions.is_empty());
    let next_step = hooks.next_step.as_deref().expect("a step");
    assert!(
        next_step.contains(".claude/hooks.json"),
        "and says which file to go and look at"
    );
}

/// Installed and never heard from: the answer differs by agent.
#[test]
fn an_installation_that_has_delivered_nothing_says_what_is_left_to_do() {
    let sections = report(&InstallationState::Unheard, &[]);
    let steps: Vec<_> = rows(&sections)
        .into_iter()
        .filter_map(|row| row.next_step.clone())
        .collect();

    assert!(
        steps.iter().any(|step| step.contains("/reload-plugins")),
        "Claude Code loads a plugin once"
    );
    assert!(
        steps.iter().any(|step| step.contains("trust")),
        "Codex fires nothing until it is told to trust"
    );
}

#[test]
fn the_press_says_what_it_will_do_rather_than_always_saying_install() {
    assert_eq!(
        hook_action_title(&InstallationState::Absent),
        Some("Install")
    );
    assert_eq!(
        hook_action_title(&InstallationState::Installed),
        Some("Remove")
    );
    assert_eq!(
        hook_action_title(&InstallationState::Unheard),
        Some("Remove")
    );
    assert_ne!(hook_action_title(&incomplete()), Some("Install"));
    assert_ne!(hook_action_title(&stale("/gone")), Some("Install"));
    assert_eq!(hook_action_title(&InstallationState::Unreadable), None);
}

/// A listed folder gets a row of its own, named by the folder, with the press any hooks row
/// has and one more; and every agent says where to add one.
#[test]
fn a_listed_folder_has_its_own_row_and_every_agent_offers_to_add_one() {
    let work = folder(
        "/Users/someone/.codex-work",
        true,
        InstallationState::Unheard,
    );
    let sections = report(&InstallationState::Absent, &[work]);
    let codex = section(&sections, "Codex");

    assert_eq!(
        codex
            .rows
            .iter()
            .map(|row| row.title.as_str())
            .collect::<Vec<_>>(),
        [
            "Hooks",
            "Hooks in /Users/someone/.codex-work",
            OTHER_FOLDERS_TITLE
        ]
    );
    let row = &codex.rows[1];
    assert_eq!(
        row.details,
        ["Writes /Users/someone/.codex-work/hooks.json"]
    );
    assert_eq!(
        presses(&row.actions),
        [
            Press::FolderHooks {
                source: CODEX,
                folder: "/Users/someone/.codex-work".to_owned()
            },
            Press::ForgetFolder {
                source: CODEX,
                folder: "/Users/someone/.codex-work".to_owned()
            },
        ]
    );
    assert!(
        row.next_step
            .as_deref()
            .expect("a step")
            .contains("CODEX_HOME=/Users/someone/.codex-work"),
        "Codex approves hooks per folder, so the step says which Codex to start"
    );
    for section in &sections {
        let source = if section.title == "Codex" {
            CODEX
        } else {
            CLAUDE
        };
        let other = section
            .rows
            .iter()
            .find(|row| row.title == OTHER_FOLDERS_TITLE)
            .expect("every agent offers another folder");
        assert_eq!(presses(&other.actions), [Press::AddFolder(source)]);
    }
}

/// A listed folder that is not on disk keeps its row: installing is off and says why,
/// forgetting stays on, because that is the repair.
#[test]
fn a_folder_that_is_not_there_cannot_be_installed_into_but_can_be_forgotten() {
    let gone = folder(
        "/Users/someone/.codex-gone",
        false,
        InstallationState::Absent,
    );
    let sections = report(&InstallationState::Absent, &[gone]);
    let row = &section(&sections, "Codex").rows[1];

    assert!(
        row.state.contains(MISSING_FOLDER_TEXT),
        "the reason is on the row, not only on hover"
    );
    assert_eq!(
        row.actions
            .iter()
            .map(|action| action.is_enabled)
            .collect::<Vec<_>>(),
        [false, true]
    );
}

// MARK: - HUDRowLayoutTests

/// Each answer is a different sentence, and the ones that mean something is wrong name what.
#[test]
fn the_tooling_page_says_which_state_each_integration_is_in() {
    let titles = [
        InstallationState::Absent,
        InstallationState::Installed,
        InstallationState::Unheard,
        incomplete(),
        stale("/gone/AgentWatchSend"),
        InstallationState::Unreadable,
    ]
    .map(|state| hook_state_text(&state));

    assert_eq!(
        titles.iter().collect::<BTreeSet<_>>().len(),
        6,
        "six states, six answers"
    );
    assert_ne!(titles[2], titles[1]);
    assert!(
        titles[2].contains("nothing"),
        "{} does not say what is missing",
        titles[2]
    );
    assert!(
        titles[3].contains("Stop"),
        "a missing hook is named, not counted"
    );
    assert!(
        titles[4].contains("/gone/AgentWatchSend"),
        "a stale entry shows where it points"
    );
    assert_eq!(
        titles
            .iter()
            .map(|title| title.chars().next().expect("a title"))
            .collect::<Vec<_>>(),
        ['N', 'I', '◑', '!', '!', '!'],
        "a mark only on waiting and on a problem: {titles:?}"
    );
}

/// With no integration at all the widget can show nothing and says why; with one, it never
/// mentions the rest.
#[test]
fn the_widget_speaks_up_only_when_nothing_can_report_to_it_at_all() {
    use InstallationState::{Absent, Installed, Unheard, Unreadable};

    assert!(complaint(&[Absent, Absent]).is_some());
    assert_eq!(
        complaint(&[Installed, Absent]),
        None,
        "one integration is enough, and the others are nobody's business"
    );
    assert_eq!(complaint(&[incomplete(), Absent]), None);
    assert_eq!(
        complaint(&[Installed, Unheard]),
        None,
        "one agent that has reported is enough; what the other has not done is its own business"
    );

    // Installed everywhere and heard from nowhere: installing is the one thing that cannot
    // help.
    let unheard = complaint(&[Unheard, Unheard]).expect("a complaint");
    assert_ne!(Some(unheard), complaint(&[Absent, Absent]));
    assert!(complaint(&[Unheard, Absent]).is_some());

    // Entries that cannot run.
    let stale_one = complaint(&[stale("/gone"), Absent]).expect("a complaint");
    assert_ne!(Some(stale_one), complaint(&[Absent, Absent]));

    // A file nobody can read comes ahead of both.
    let unreadable = complaint(&[Unreadable, Absent]).expect("a complaint");
    assert_ne!(unreadable, stale_one);
    assert_ne!(Some(unreadable), complaint(&[Absent, Absent]));
    assert!(
        complaint(&[Unreadable, stale("/gone")]).is_some(),
        "neither of these can report anything, so the widget still has nothing to show"
    );
}

// MARK: - ToolingSetupTests

/// A reading as `ToolingSetupTests` takes it: every agent in one state, and heard from only
/// when installed.
fn reading(hooks: &InstallationState) -> ToolingReading {
    ToolingReading {
        hook_states: AgentSource::ALL
            .into_iter()
            .map(|source| (source, hooks.clone()))
            .collect(),
        received_sources: if *hooks == InstallationState::Installed {
            AgentSource::ALL.into_iter().collect()
        } else {
            BTreeSet::new()
        },
    }
}

fn step(tooling: &ToolingModel) -> Option<SetupStep> {
    tooling.journey().map(|journey| journey.step())
}

/// Nothing in the guide writes: the model has no way to, and only `connect` hands back a press.
#[test]
fn restart_and_navigation_do_not_change_any_integration() {
    let mut tooling = ToolingModel::new();
    tooling.page_opened(reading(&InstallationState::Installed));
    assert_eq!(
        step(&tooling),
        None,
        "with something connected, the page opens on the overview"
    );

    tooling.start_setup();
    tooling.choose(CLAUDE);
    assert_eq!(step(&tooling), Some(SetupStep::Connect));
    tooling.continue_to_verification();
    assert_eq!(
        step(&tooling),
        Some(SetupStep::Ready),
        "an agent heard from already is past waiting"
    );
    tooling.back();
    tooling.start_setup();
    assert_eq!(step(&tooling), Some(SetupStep::Choose));
    tooling.finish_setup();

    assert_eq!(step(&tooling), None);
}

#[test]
fn install_is_explicit_and_existing_hooks_cannot_be_removed_by_the_guide() {
    let mut tooling = ToolingModel::new();
    tooling.page_opened(reading(&InstallationState::Absent));
    tooling.choose(CODEX);
    assert!(!tooling.can_continue());
    tooling.continue_to_verification();
    assert_eq!(
        step(&tooling),
        Some(SetupStep::Connect),
        "nothing to try before the hooks are written"
    );

    assert_eq!(
        tooling.connect(),
        Some(Press::InstallHooks(CODEX)),
        "the guide only ever installs; a remove is a press on the overview"
    );

    tooling.reread(reading(&InstallationState::Unheard));
    assert!(tooling.can_continue());
    tooling.continue_to_verification();
    assert_eq!(step(&tooling), Some(SetupStep::Verify));
}

/// With nothing connected the overview is a column of `Install` buttons, so a visit starts the
/// guide; a visit to a page somebody has already set up does not.
#[test]
fn a_visit_starts_the_guide_only_when_nothing_is_connected() {
    let mut empty = ToolingModel::new();
    empty.page_opened(reading(&InstallationState::Absent));
    assert_eq!(step(&empty), Some(SetupStep::Choose));

    let mut connected = ToolingModel::new();
    connected.page_opened(reading(&InstallationState::Unheard));
    assert_eq!(step(&connected), None);
}

/// The first event moves a waiting guide on; later ones change nothing on the page and are not
/// worth a look at the disk.
#[test]
fn the_first_event_moves_a_waiting_guide_on() {
    let mut tooling = ToolingModel::new();
    tooling.page_opened(reading(&InstallationState::Unheard));
    tooling.start_setup();
    tooling.choose(CLAUDE);
    tooling.continue_to_verification();
    assert_eq!(step(&tooling), Some(SetupStep::Verify));

    let both: BTreeSet<_> = AgentSource::ALL.into_iter().collect();
    assert!(tooling.wants_reading_after_events(&both));
    tooling.reread(reading(&InstallationState::Installed));
    assert_eq!(step(&tooling), Some(SetupStep::Ready));
    assert!(!tooling.wants_reading_after_events(&both));
}

/// The sender's path is an internal detail until the entries name this very copy of the app.
#[test]
fn the_sender_is_shown_only_when_the_hooks_name_this_copy() {
    assert_eq!(sender_note("/Applications/AgentWatch.app", false), None);
    let note = sender_note("/Applications/AgentWatch.app", true).expect("a note");
    assert_eq!(note.details, ["/Applications/AgentWatch.app"]);
    assert!(
        note.next_step
            .as_deref()
            .is_some_and(|step| step.contains("moved or deleted")),
        "and says what that costs"
    );
}

#[test]
fn the_guide_names_the_shortcut_only_while_it_works() {
    assert_eq!(
        setup_widget_toggle_text(Some("⌃⌥K"), IconHome::MenuBar),
        "⌃⌥K shows or hides the widget (you can change it in Settings → General)."
    );
    let without = setup_widget_toggle_text(None, IconHome::MenuBar);
    assert!(!without.contains("⌥⌘W"), "{without}");
    assert!(
        without.starts_with("Show Widget in the menu bar"),
        "{without}"
    );
}

/// Windows has no menu bar: the guide sends a person to the tray icon's menu and names the PC.
#[test]
fn windows_names_its_own_machine_and_menu() {
    assert!(
        setup_widget_toggle_text(None, IconHome::Tray)
            .starts_with("Show Widget in the tray icon's menu brings the widget back.")
    );
    assert_eq!(
        agent_installation_text(Some(r"C:\Users\a\.local\bin\claude.exe"), IconHome::Tray),
        "✓ Installed on this PC"
    );
}

// MARK: - Only here

/// The default folder's row names its file in a sentence, and says the default folder's step:
/// the agent reads these hooks without being started any special way.
#[test]
fn the_default_folders_row_speaks_of_the_default_folder() {
    let sections = report(&InstallationState::Unheard, &[]);

    for (title, step) in [
        (
            "Claude Code",
            "Claude Code loads a plugin once per session. Run /reload-plugins, or start a new session.",
        ),
        (
            "Codex",
            "Open Codex and accept its prompt to trust these hooks. Until then they do not run.",
        ),
    ] {
        let hooks = &section(&sections, title).rows[0];
        assert_eq!(hooks.next_step.as_deref(), Some(step), "{title}");
        assert_eq!(
            hooks.details,
            [format!(
                "Writes /Users/someone/.{}/hooks.json",
                if title == "Codex" { "codex" } else { "claude" }
            )]
        );
    }
}

/// Every word of a hook row, as the Swift app says it.
#[test]
fn a_hook_row_says_what_the_swift_app_says() {
    assert_eq!(hook_state_text(&InstallationState::Absent), "Not installed");
    assert_eq!(
        hook_state_text(&InstallationState::Installed),
        "Installed · events are arriving"
    );
    assert_eq!(
        hook_state_text(&InstallationState::Unheard),
        "◑ Installed · nothing has arrived yet"
    );
    assert_eq!(
        hook_state_text(&InstallationState::Incomplete {
            missing: vec!["Stop".to_owned(), "PreToolUse".to_owned()]
        }),
        "! Hooks missing: Stop, PreToolUse"
    );
    assert_eq!(
        hook_state_text(&InstallationState::Stale {
            sender_paths: vec!["/a".to_owned(), "/b".to_owned()]
        }),
        "! Points to a program that is gone: /a, /b"
    );
    assert_eq!(
        hook_state_text(&InstallationState::Unreadable),
        "! The file exists but cannot be read"
    );
    assert_eq!(hook_action_title(&incomplete()), Some("Repair"));
    assert_eq!(
        hook_action_title(&stale("/gone")),
        Some("Point at this build")
    );
}

/// What is left to do differs by agent and by folder: a listed folder's hooks reach only an
/// agent started with it. The other states leave nothing to say.
#[test]
fn the_step_left_to_do_names_the_agent_and_the_folder() {
    let unheard = InstallationState::Unheard;
    let step = |source, folder| hook_next_step(&unheard, source, "/h.json", folder);

    assert_eq!(
        step(CLAUDE, None).as_deref(),
        Some(
            "Claude Code loads a plugin once per session. Run /reload-plugins, or start a new session."
        )
    );
    assert_eq!(
        step(CLAUDE, Some("/w")).as_deref(),
        Some(
            "Claude Code loads a plugin once per session. Start a new session with \
             CLAUDE_CONFIG_DIR=/w, or run /reload-plugins in one."
        )
    );
    assert_eq!(
        step(CODEX, None).as_deref(),
        Some("Open Codex and accept its prompt to trust these hooks. Until then they do not run.")
    );
    assert_eq!(
        step(CODEX, Some("/w")).as_deref(),
        Some(
            "Start Codex with CODEX_HOME=/w and accept its prompt to trust these hooks. Until then they do not run."
        )
    );
    assert_eq!(
        hook_next_step(&InstallationState::Unreadable, CODEX, "/h.json", Some("/w")).as_deref(),
        Some(
            "Agent Watch does not change a file it cannot read. Fix or move /h.json, then open this page again."
        )
    );
    for state in [
        InstallationState::Absent,
        InstallationState::Installed,
        incomplete(),
        stale("/gone"),
    ] {
        assert_eq!(
            hook_next_step(&state, CLAUDE, "/h.json", None),
            None,
            "{state:?}"
        );
    }
}

/// A listed folder's row says its folder's step, not the default folder's, and its unreadable
/// file by its own path.
#[test]
fn a_listed_folder_row_speaks_of_its_own_folder() {
    let listed = [
        folder("/w", true, InstallationState::Unheard),
        folder("/u", true, InstallationState::Unreadable),
        FolderReading {
            is_default: true,
            ..folder("/d", true, InstallationState::Unheard)
        },
    ];
    let sections = report(&InstallationState::Installed, &listed);
    let codex = section(&sections, "Codex");

    assert_eq!(
        codex
            .rows
            .iter()
            .map(|row| row.title.as_str())
            .collect::<Vec<_>>(),
        ["Hooks", "Hooks in /w", "Hooks in /u", OTHER_FOLDERS_TITLE],
        "the default folder is the first row, not a listed one"
    );
    assert_eq!(codex.rows[0].next_step, None);
    assert!(
        codex.rows[1]
            .next_step
            .as_deref()
            .is_some_and(|step| step.contains("CODEX_HOME=/w"))
    );
    assert_eq!(
        codex.rows[1].state,
        hook_state_text(&InstallationState::Unheard)
    );
    assert!(
        codex.rows[2]
            .next_step
            .as_deref()
            .is_some_and(|step| step.contains("Fix or move /u/hooks.json")),
        "{:?}",
        codex.rows[2].next_step
    );
    assert_eq!(
        presses(&codex.rows[2].actions),
        [Press::ForgetFolder {
            source: CODEX,
            folder: "/u".to_owned()
        }],
        "nothing to install into a file nobody can read; forgetting is still there"
    );
    assert_eq!(
        codex.rows[0].actions,
        [Action {
            title: "Remove".to_owned(),
            press: Press::DefaultHooks(CODEX),
            is_enabled: true,
            hint: None
        }]
    );
}

/// A folder that is not on disk still offers what does not create it: removing hooks the
/// reading says are there. The reason stays on the button even then, as the Swift app has it.
#[test]
fn a_missing_folder_still_offers_what_does_not_write_into_it() {
    let missing = [
        folder("/a", false, InstallationState::Installed),
        folder("/b", false, incomplete()),
        folder("/c", true, InstallationState::Absent),
    ];
    let sections = report(&InstallationState::Absent, &missing);
    let codex = section(&sections, "Codex");

    assert_eq!(
        MISSING_FOLDER_TEXT,
        "The folder is not there. Check the path, or forget the folder."
    );
    let remove = &codex.rows[1].actions[0];
    assert_eq!(remove.title, "Remove");
    assert!(remove.is_enabled);
    assert_eq!(remove.hint.as_deref(), Some(MISSING_FOLDER_TEXT));
    assert_eq!(
        codex.rows[1].state,
        format!("! {MISSING_FOLDER_TEXT}"),
        "the row says the folder is gone, whatever the reading of its hooks"
    );

    let repair = &codex.rows[2].actions[0];
    assert_eq!(repair.title, "Repair");
    assert!(
        !repair.is_enabled,
        "a repair writes, and would create the folder"
    );

    let install = &codex.rows[3].actions[0];
    assert!(install.is_enabled);
    assert_eq!(install.hint, None, "a folder that is there needs no reason");

    let forget = &codex.rows[3].actions[1];
    assert_eq!(forget.title, "Forget Folder");
    assert!(forget.is_enabled);
    assert_eq!(
        forget.hint.as_deref(),
        Some("Takes Agent Watch's hooks out of this folder too, then takes it off the list.")
    );
}

/// A folder inside the account's home is written from `~`; one elsewhere is written whole.
#[test]
fn a_folder_inside_the_home_is_written_from_a_tilde() {
    let home = Some("/Users/someone");

    assert_eq!(
        folder_hooks_title("/Users/someone/.codex-work", home),
        "Hooks in ~/.codex-work"
    );
    assert_eq!(folder_hooks_title("/Users/someone", home), "Hooks in ~");
    assert_eq!(
        folder_hooks_title("/opt/codex", home),
        "Hooks in /opt/codex"
    );
    assert_eq!(
        folder_hooks_title("/Users/someone/.codex-work", None),
        "Hooks in /Users/someone/.codex-work",
        "with no home to write it from"
    );
    assert_eq!(
        folder_hooks_title("/Users/someone/.codex-work", Some("")),
        "Hooks in /Users/someone/.codex-work"
    );

    let listed = [folder(
        "/Users/someone/.codex-work",
        true,
        InstallationState::Absent,
    )];
    let sections = report_at(&InstallationState::Absent, &listed, home);
    assert_eq!(
        section(&sections, "Codex").rows[1].title,
        "Hooks in ~/.codex-work"
    );
}

/// The row that offers another folder says which variable starts an agent with one.
#[test]
fn the_row_for_another_folder_names_the_variable() {
    assert_eq!(
        other_folders_text(CLAUDE),
        "Claude Code started with CLAUDE_CONFIG_DIR=<folder> reads hooks from that folder only. \
         Add the folder to install them there too."
    );
    assert_eq!(
        other_folders_text(CODEX),
        "Codex started with CODEX_HOME=<folder> reads hooks from that folder only. Add the \
         folder to install them there too."
    );
    let sections = report(&InstallationState::Absent, &[]);
    let other = section(&sections, "Codex").rows.last().expect("a row");
    assert_eq!(other.title, "Other folders");
    assert_eq!(other.state, other_folders_text(CODEX));
    assert_eq!(other.actions[0].title, "Add Folder…");
    assert!(other.details.is_empty() && other.next_step.is_none());
}

/// The four sentences of the empty widget, as the Swift app says them, and their order.
#[test]
fn the_empty_widget_says_what_the_swift_app_says() {
    use InstallationState::{Absent, Unheard, Unreadable};

    assert_eq!(
        complaint(&[Absent, Absent]),
        Some("Install hooks from Tooling in Settings.")
    );
    assert_eq!(
        complaint(&[Unheard, Absent]),
        Some("Hooks are installed, but no event has arrived. See Tooling.")
    );
    assert_eq!(
        complaint(&[Unheard, stale("/gone")]),
        Some("Reinstall from Tooling — Agent Watch moved.")
    );
    assert_eq!(
        complaint(&[stale("/gone"), Unreadable, Unheard]),
        Some("A hook configuration file cannot be read. See Tooling.")
    );
    assert_eq!(
        complaint(&[]),
        Some("Install hooks from Tooling in Settings."),
        "no folder at all is nothing installed"
    );
    assert_eq!(complaint(&[Unreadable, incomplete()]), None);
}

/// After an install, the half-sentence each agent needs.
#[test]
fn the_message_after_an_install_says_what_is_left() {
    assert_eq!(
        hooks_installed_message(CLAUDE, None),
        "Claude hooks installed — run /reload-plugins or start a new session"
    );
    assert_eq!(
        hooks_installed_message(CODEX, None),
        "Codex hooks installed — approve them in Codex, or nothing will fire"
    );
    assert_eq!(
        hooks_installed_message(CLAUDE, Some("/w")),
        "Claude hooks installed in /w — start a new session with CLAUDE_CONFIG_DIR=/w"
    );
    assert_eq!(
        hooks_installed_message(CODEX, Some("/w")),
        "Codex hooks installed in /w — start Codex with CODEX_HOME=/w and approve them"
    );
}

/// The guide's words for an agent and its connection.
#[test]
fn the_guide_says_what_the_swift_app_says() {
    assert_eq!(
        agent_installation_text(None, IconHome::MenuBar),
        "○ Not found in common locations · you can still connect it"
    );
    assert_eq!(
        agent_installation_text(Some("/bin/codex"), IconHome::MenuBar),
        "✓ Installed on this Mac"
    );
    assert_eq!(
        [
            InstallationState::Installed,
            InstallationState::Unheard,
            InstallationState::Absent,
            incomplete(),
            stale("/gone"),
            InstallationState::Unreadable,
        ]
        .map(|state| setup_connection_text(&state)),
        [
            "✓ Connection installed",
            "◑ Connection installed · waiting for the first event",
            "○ Not connected yet",
            "! Connection needs repair",
            "! Connection needs repair",
            "! Configuration cannot be read",
        ]
    );
    assert_eq!(
        setup_widget_toggle_text(None, IconHome::MenuBar),
        "Show Widget in the menu bar brings the widget back. A shortcut can be set in Settings → \
         General."
    );
}

/// The sender note, whole.
#[test]
fn the_sender_note_says_what_the_swift_app_says() {
    assert_eq!(
        sender_note("/x/AgentWatchSend", true),
        Some(Row {
            title: "Sender".to_owned(),
            status: None,
            state: "The hooks name this copy of Agent Watch directly.".to_owned(),
            details: vec!["/x/AgentWatchSend".to_owned()],
            next_step: Some("! They stop working if it is moved or deleted.".to_owned()),
            actions: Vec::new(),
        })
    );
}

/// Before its first reading, and when nothing answers, the page claims nothing: every agent's
/// file reads as one nobody can read, and so nothing is offered.
#[test]
fn a_reading_that_says_nothing_about_an_agent_offers_nothing() {
    let unavailable = ToolingReading::unavailable();
    assert_eq!(
        unavailable.hook_state(CLAUDE),
        InstallationState::Unreadable
    );

    let mut tooling = ToolingModel::new();
    assert_eq!(tooling.reading(), &unavailable);
    tooling.page_opened(ToolingReading::unavailable());
    assert_eq!(
        step(&tooling),
        None,
        "an unreadable file is not an empty installation"
    );

    let mut partial = reading(&InstallationState::Absent);
    partial.hook_states.remove(&CODEX);
    tooling.page_opened(partial);
    assert_eq!(
        step(&tooling),
        None,
        "nothing known about one agent is not nothing connected"
    );
}

/// The guide offers no press and no way on before an agent is chosen, and a visit does not
/// start a guide that is already under way over again.
#[test]
fn the_guide_does_nothing_for_an_agent_not_chosen() {
    let mut tooling = ToolingModel::new();
    assert_eq!(tooling.connect(), None);
    tooling.page_opened(reading(&InstallationState::Absent));
    assert_eq!(
        tooling.connect(),
        None,
        "the guide is open, and nothing is chosen"
    );
    assert!(!tooling.can_continue());

    tooling.choose(CLAUDE);
    tooling.page_opened(reading(&InstallationState::Absent));
    assert_eq!(
        step(&tooling),
        Some(SetupStep::Connect),
        "a guide followed beside a terminal is still on its step"
    );

    tooling.reread(reading(&InstallationState::Installed));
    assert!(tooling.can_continue());
    tooling.reread(reading(&incomplete()));
    assert!(!tooling.can_continue(), "only hooks that are all there");

    tooling.finish_setup();
    tooling.choose(CODEX);
    tooling.back();
    tooling.continue_to_verification();
    assert_eq!(step(&tooling), None, "with no guide, nothing moves");
}

/// A guide past waiting goes back to waiting when the reading stops saying it works, and the
/// events worth a reading are any change in who has been heard from.
#[test]
fn a_guide_follows_every_reading() {
    let mut tooling = ToolingModel::new();
    tooling.page_opened(reading(&InstallationState::Installed));
    tooling.start_setup();
    tooling.choose(CODEX);
    tooling.continue_to_verification();
    assert_eq!(step(&tooling), Some(SetupStep::Ready));

    let mut unheard_codex = reading(&InstallationState::Installed);
    unheard_codex.received_sources.remove(&CODEX);
    tooling.reread(unheard_codex);
    assert_eq!(step(&tooling), Some(SetupStep::Verify));

    let claude_only: BTreeSet<_> = [CLAUDE].into_iter().collect();
    assert!(!tooling.wants_reading_after_events(&claude_only));
    assert!(tooling.wants_reading_after_events(&BTreeSet::new()));

    tooling.back();
    assert_eq!(
        step(&tooling),
        Some(SetupStep::Connect),
        "back from waiting is back to connecting"
    );
}
