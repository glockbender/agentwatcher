//! The Tooling page drawn and its presses carried out, over `tooling`'s reading of the agents.

use std::cell::RefCell;

use agent_watch_core::agent_program::{CHOICE_TITLE, choice_hint};
use agent_watch_core::setup_guide;
use agent_watch_core::virtual_key_shortcut;
use agent_watch_core::widget_settings::{agent_program, set_agent_program};
use agent_watch_core::wire::AgentSource;
use slint::ComponentHandle;

use crate::models::strings;
use crate::settings_pages::settings_owner;
use crate::ui::{
    AgentChoice, AppWindow, ProgramChoice, Tooling, ToolingAction, ToolingRow, ToolingSection,
};
use crate::{APP, App, agent_icons, codex_trust, log_event, system, tooling, write_settings};

/// The Tooling page came on screen: the disk read again, and the guide started when nothing is
/// connected.
pub fn tooling_page_opened() {
    with_tooling(tooling::Tooling::page_opened);
}

/// A change to the Tooling page's state, then the page drawn again from it.
pub fn with_tooling(
    change: impl FnOnce(
        &mut tooling::Tooling,
        &std::collections::BTreeMap<String, agent_watch_core::JsonValue>,
    ),
) {
    APP.with(|app| {
        let mut app = app.borrow_mut();
        let Some(app) = app.as_mut() else {
            return;
        };
        let values = app.settings.values().clone();
        change(&mut app.tooling, &values);
        fill_tooling(app);
    });
}

/// A press of the Tooling page that writes, its lines into the event log and a setting it
/// changes into the file; then the disk read again, since every row can change with any press.
pub fn tooling_press(press: &agent_watch_core::tooling_page::Press) {
    use agent_watch_core::codex_trust::Purpose;
    use agent_watch_core::tooling_page::Press;
    if let Press::AddFolder(source) = press {
        add_agent_folder(*source);
        return;
    }
    if let Press::TrustCodexHooks { folder } = press {
        codex_trust::pressed(folder.into(), Purpose::Reporting);
        return;
    }
    let outcome = APP.with(|app| {
        let mut app = app.borrow_mut();
        let app = app.as_mut()?;
        let values = app.settings.values().clone();
        Some(app.tooling.press(press, &values))
    });
    let Some((lines, write)) = outcome else {
        return;
    };
    for line in &lines {
        log_event(line);
    }
    if let Some(write) = write {
        write_settings(&[write]);
    }
    with_tooling(tooling::Tooling::reread);
}

/// `Add Folder…`: Windows' folder browser on a thread of its own, as a theme's import, and the
/// chosen folder listed.
pub fn add_agent_folder(source: AgentSource) {
    let owner = settings_owner();
    std::thread::spawn(move || {
        let title = format!("Choose a folder {} is started with", source.shown_name());
        let Some(chosen) = agent_watch_windows::choose_folder(owner.unwrap_or(0), &title) else {
            return;
        };
        let _ = slint::invoke_from_event_loop(move || {
            let outcome = APP.with(|app| {
                let app = app.borrow();
                let app = app.as_ref()?;
                Some(
                    app.tooling
                        .add_folder(source, &chosen, app.settings.values()),
                )
            });
            let Some((line, write)) = outcome else {
                return;
            };
            log_event(&line);
            if let Some(write) = write {
                write_settings(&[write]);
            }
            with_tooling(tooling::Tooling::reread);
        });
    });
}

/// A line of `Program to start` chosen: kept, and the page read again with it.
fn program_chosen(section: i32, option: i32) {
    let chosen = APP.with(|app| {
        let app = app.borrow();
        let source = *AgentSource::ALL.get(usize::try_from(section).ok()?)?;
        let options = app.as_ref()?.tooling.programs(source)?.options();
        let option = options.into_iter().nth(usize::try_from(option).ok()?)?;
        Some((source, option.stored))
    });
    let Some((source, stored)) = chosen else {
        return;
    };
    write_settings(&[set_agent_program(source, &stored)]);
    with_tooling(|tooling, settings| {
        tooling.reread(settings);
        if agent_program(settings, source) != Some(stored.as_str()) {
            tooling.program_not_saved();
        }
    });
}

pub fn wire_tooling_page(window: &AppWindow) {
    codex_trust::wire(window);
    let page = window.global::<Tooling>();
    page.on_pressed(|index| {
        let press = TOOLING_PRESSES.with(|presses| {
            usize::try_from(index)
                .ok()
                .and_then(|index| presses.borrow().get(index).cloned())
        });
        if let Some(press) = press {
            tooling_press(&press);
        }
    });
    page.on_program_chosen(program_chosen);
    page.on_start_setup(|| with_tooling(|tooling, _| tooling.start_setup()));
    page.on_choose(|index| {
        with_tooling(|tooling, _| tooling.choose(usize::try_from(index).unwrap_or(usize::MAX)));
    });
    page.on_back(|| with_tooling(|tooling, _| tooling.back()));
    page.on_finish(|| with_tooling(|tooling, _| tooling.finish()));
    page.on_continue_on(|| with_tooling(|tooling, _| tooling.continue_on()));
    page.on_connect(|| {
        let press = APP.with(|app| app.borrow().as_ref()?.tooling.connect_press());
        if let Some(press) = press {
            tooling_press(&press);
        }
    });
}

thread_local! {
    /// The presses of the Tooling page as last drawn, by the index each button carries.
    static TOOLING_PRESSES: RefCell<Vec<agent_watch_core::tooling_page::Press>> =
        const { RefCell::new(Vec::new()) };
}

/// The Tooling page drawn from the reading in hand. Only after a change, never on the clock: a
/// list made again under a press would lose the press.
pub fn fill_tooling(app: &mut App) {
    let Some(window) = &app.window else {
        return;
    };
    let shortcut = app
        .shortcuts
        .active()
        .map(virtual_key_shortcut::VirtualKeyShortcut::displayed);
    let drawing = app.tooling.drawing(shortcut.as_deref());
    let page = window.global::<Tooling>();
    let mut index = 0;
    let sections: Vec<ToolingSection> = drawing
        .sections
        .iter()
        .enumerate()
        .map(|(position, section)| ToolingSection {
            title: section.title.as_str().into(),
            hint: AgentSource::ALL
                .get(position)
                .map_or("", |source| app.tooling.installation_hint(*source))
                .into(),
            choice: AgentSource::ALL
                .get(position)
                .map_or_else(ProgramChoice::default, |source| {
                    program_choice(&app.tooling, *source)
                }),
            rows: std::rc::Rc::new(slint::VecModel::from(
                section
                    .rows
                    .iter()
                    .map(|row| tooling_row(row, &mut index))
                    .collect::<Vec<_>>(),
            ))
            .into(),
        })
        .collect();
    TOOLING_PRESSES.with(|presses| *presses.borrow_mut() = drawing.presses);
    page.set_sections(std::rc::Rc::new(slint::VecModel::from(sections)).into());
    let error = app
        .tooling
        .last_error()
        .map(str::to_owned)
        .or_else(|| codex_trust::problem().map(|(_, text)| text));
    page.set_error(error.unwrap_or_default().into());
    page.set_setup_title(setup_guide::OVERVIEW_TITLE.into());
    page.set_setup_button(setup_guide::OVERVIEW_BUTTON.into());
    page.set_setup_footnote(setup_guide::OVERVIEW_FOOTNOTE.into());
    page.set_guiding(drawing.guide.is_some());
    let Some(guide) = drawing.guide else {
        return;
    };
    let dark = app.settings.is_dark(system::taskbar_is_dark());
    let pixels = agent_icons::pixels(window.window().scale_factor(), 28.0);
    page.set_guide_heading(setup_guide::HEADING.into());
    page.set_guide_title(setup_guide::TITLE.into());
    page.set_guide_text(setup_guide::TEXT.into());
    page.set_step_titles(strings(setup_guide::STEP_TITLES.iter().copied()));
    page.set_step(i32::try_from(guide.step).unwrap_or(0));
    let choices: Vec<AgentChoice> = guide
        .choices
        .iter()
        .map(|choice| AgentChoice {
            name: choice.source.shown_name().into(),
            logo: app.agent_icons.image(choice.source, dark, pixels),
            installed: choice.installed.into(),
            path: choice.path.as_str().into(),
            connection: choice.connection.into(),
            button: choice.button.as_str().into(),
        })
        .collect();
    page.set_choices(std::rc::Rc::new(slint::VecModel::from(choices)).into());
    page.set_step_heading(guide.heading.as_str().into());
    page.set_step_lines(strings(guide.lines.iter().map(String::as_str)));
    page.set_step_detail(guide.detail.as_str().into());
    page.set_step_button(guide.button.as_str().into());
    let notes: Vec<ToolingRow> = guide
        .notes
        .iter()
        .map(|(heading, text)| ToolingRow {
            title: heading.as_str().into(),
            state: text.as_str().into(),
            ..ToolingRow::default()
        })
        .collect();
    page.set_step_notes(std::rc::Rc::new(slint::VecModel::from(notes)).into());
    page.set_back_text(setup_guide::BACK.into());
    page.set_finish_text(guide.finish.into());
    page.set_continue_text(setup_guide::CONTINUE.into());
    page.set_can_continue(guide.can_continue);
}

/// The list a person chooses the agent's program from, empty when there is nothing to choose.
fn program_choice(tooling: &tooling::Tooling, source: AgentSource) -> ProgramChoice {
    let Some(programs) = tooling.programs(source) else {
        return ProgramChoice::default();
    };
    let options = programs.options();
    let selected = options
        .iter()
        .position(|option| programs.selected() == Some(option.stored.as_str()));
    ProgramChoice {
        title: CHOICE_TITLE.into(),
        options: strings(options.iter().map(|option| option.title.as_str())),
        selected: selected.and_then(|at| i32::try_from(at).ok()).unwrap_or(-1),
        hint: choice_hint(source).into(),
        note: programs.note().unwrap_or_default().into(),
    }
}

pub fn tooling_row(row: &agent_watch_core::tooling_page::Row, index: &mut i32) -> ToolingRow {
    let actions: Vec<ToolingAction> = row
        .actions
        .iter()
        .map(|action| {
            let made = ToolingAction {
                title: action.title.as_str().into(),
                enabled: action.is_enabled,
                hint: action.hint.as_deref().unwrap_or_default().into(),
                index: *index,
            };
            *index += 1;
            made
        })
        .collect();
    ToolingRow {
        title: row.title.as_str().into(),
        state: row.state.as_str().into(),
        details: strings(row.details.iter().map(String::as_str)),
        next_step: row.next_step.as_deref().unwrap_or_default().into(),
        actions: std::rc::Rc::new(slint::VecModel::from(actions)).into(),
    }
}
