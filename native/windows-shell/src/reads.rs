//! What the app reads beside the event loop, and what each answer changes: the plan's usage, the
//! agents' memory and CPU, and the transcripts. When each is due is `usage`'s, `resources`' and
//! `transcripts`' to say.

use std::time::Duration;

use agent_watch_core::menu;
use agent_watch_core::session_reach;
use agent_watch_core::settings_pages::IconHome;
use agent_watch_core::transcript_updates;
use agent_watch_core::usage::AgentUsageLimits;
use agent_watch_core::widget_row::WidgetResources;
use agent_watch_core::widget_settings::agent_program;
use agent_watch_core::widget_text::short_usage_changes_at;
use agent_watch_core::wire::AgentSource;
use agent_watch_core::{Moment, ResourceReport, SessionSnapshot, resource_figures};
use agent_watch_windows::clock_text;

use crate::settings::Settings;
use crate::ui::UsageLine;
use crate::{APP, App, discovery, log_event, now, refresh, resources, transcripts, usage};

/// Every account's limits known now: the engine's and the default Codex folder's, as Swift's
/// widget and menu are handed them.
pub fn account_limits(app: &App) -> Vec<AgentUsageLimits> {
    [AgentSource::Claude, AgentSource::Codex]
        .into_iter()
        .filter_map(|source| app.engine.usage_limits(source))
        .chain(app.transcripts.default_codex_usage())
        .copied()
        .collect()
}

/// The accounts' limits as the icon's menu says them, or nothing.
pub fn menu_limits(app: &App, now: Moment) -> String {
    let shown = app.settings.shows_usage_limits_in_menu();
    usage::menu_text(&account_limits(app), shown, now, &clock_text)
}

/// Puts the accounts' limits under the widget's rows. A widget with no
/// row has none, as on macOS: it holds one sentence and the height of one row.
pub fn show_limits(app: &App, now: Moment) {
    let limits = account_limits(app);
    let lines = if app.ids.is_empty() {
        Vec::new()
    } else {
        usage::widget_lines(&limits, now, &clock_text)
    };
    let line = |index: usize| {
        let (full, short) = lines.get(index).cloned().unwrap_or_default();
        UsageLine {
            full: full.into(),
            short: short.into(),
        }
    };
    app.widget.set_usage_first(line(0));
    app.widget.set_usage_second(line(1));
    #[expect(
        clippy::cast_possible_truncation,
        reason = "a widget's length in logical pixels"
    )]
    app.widget
        .set_usage_height(app.settings.style().usage_height(lines.len()) as f32);
}

/// How long until the icon's menu says something else of the limits; `None` when it shows none or
/// their words are settled.
pub fn limits_change_in(app: &App, now: Moment) -> Option<Duration> {
    if !app.settings.shows_usage_limits_in_menu() {
        return None;
    }
    short_usage_changes_at(&account_limits(app), now)?.elapsed_since(now)
}

/// The read of Claude's snapshot to start now, if the sweep has work and one is due.
pub fn due_usage_read(app: &mut App, now: Moment) -> Option<usage::ReadJob> {
    let phases = app.engine.snapshots().values().map(|session| session.phase);
    if !session_reach::has_maintenance_work_in(phases, app.settings.retention) {
        return None;
    }
    let chosen = agent_program(app.settings.values(), AgentSource::Claude);
    app.usage.due_read(std::time::Instant::now(), now, chosen)
}

/// What the sweep does beside the rows: the read of the plan's usage when one is due, and the
/// search for agents the app has not heard from.
pub fn run_sweep(usage_read: Option<usage::ReadJob>) {
    if let Some(job) = usage_read {
        run_usage_read(job);
    }
    discovery::sweep();
}

/// Reads Claude's snapshot on a thread of its own.
pub fn run_usage_read(job: usage::ReadJob) {
    let not_run = job.not_run();
    let started = std::thread::Builder::new()
        .name("claude usage snapshot".into())
        .spawn(move || {
            let outcome = job.run();
            let _ = slint::invoke_from_event_loop(move || usage_read_finished(&outcome));
        });
    if started.is_err() {
        usage_read_finished(&not_run);
    }
}

/// The snapshot is read: the engine takes what it holds, and only then is a run of Claude Code
/// considered, since the snapshot may be fresher than anything a run would bring.
pub fn usage_read_finished(outcome: &usage::ReadOutcome) {
    let (changed, probe) = APP.with(|app| {
        let mut app = app.borrow_mut();
        let Some(app) = app.as_mut() else {
            return (false, None);
        };
        let changed = app
            .usage
            .finish_read(outcome)
            .is_some_and(|limits| app.engine.merge_usage_limits(limits));
        let sessions: Vec<SessionSnapshot> = app.engine.snapshots().values().cloned().collect();
        let known = app
            .engine
            .usage_limits(AgentSource::Claude)
            .map(|limits| limits.observed_at);
        let working = session_reach::claude_is_working(&sessions);
        let chosen = agent_program(app.settings.values(), AgentSource::Claude);
        let probe = app.usage.due_probe(now(), known, working, chosen);
        (changed, probe)
    });
    if let Some(probe) = probe {
        let started = std::thread::Builder::new()
            .name("claude usage run".into())
            .spawn(move || {
                let outcome = probe.run(now);
                let _ = slint::invoke_from_event_loop(move || usage_probe_finished(outcome));
            });
        if started.is_err() {
            usage_probe_finished(usage::ProbeOutcome::default());
        }
    }
    if changed {
        refresh();
    }
}

pub fn usage_probe_finished(outcome: usage::ProbeOutcome) {
    let changed = APP.with(|app| {
        app.borrow_mut().as_mut().is_some_and(|app| {
            app.usage
                .finish_probe(outcome)
                .is_some_and(|limits| app.engine.merge_usage_limits(limits))
        })
    });
    if changed {
        refresh();
    }
}

/// What the icon's menu says about memory and CPU, as Swift's `StatusMenu` does: the agents'
/// figure beside the summary, and the PC's line above the widget's, each while watching and its
/// switch are on and a report holds it; an empty text for nothing. Windows' menu has no
/// tooltips, so the PC's swap and pressure are left to the Resources page.
pub fn tray_resources(settings: &Settings, report: Option<&ResourceReport>) -> (String, String) {
    let Some(report) = report.filter(|_| settings.watches_resources()) else {
        return (String::new(), String::new());
    };
    let figure = if settings.shows_resources_in_menu() {
        resource_figures::format::short(report.agents())
    } else {
        String::new()
    };
    let machine = report
        .machine_figure()
        .filter(|_| settings.shows_machine_resources_in_menu())
        .map(|figure| menu::machine_line(IconHome::Tray.machine_name(), &figure).title)
        .unwrap_or_default();
    (figure, machine)
}

/// What the widget says about memory and CPU now: the settings' switches and the latest report.
pub fn widget_resources(app: &App) -> WidgetResources {
    WidgetResources {
        is_watching: app.settings.watches_resources(),
        shows_in_card: app.settings.shows_resources_in_card(),
        report: app.resources.report().cloned(),
        leaves_app_threads_out: true,
    }
}

/// Runs the resource monitor's steps with the app borrowed only while they are taken: logs what
/// it asks to, and redraws when a report came or went.
pub fn run_resource_steps(steps: resources::Steps) {
    if steps.is_empty() {
        return;
    }
    let shown = APP.with(|app| {
        app.borrow_mut().as_mut().map(|app| {
            app.resources
                .run(steps, resource_timer_fired, resource_pass_finished)
        })
    });
    let Some(shown) = shown else {
        return;
    };
    for line in &shown.log {
        log_event(line);
    }
    if shown.changed {
        refresh();
    }
}

pub fn resource_timer_fired() {
    let steps = APP.with(|app| {
        app.borrow_mut()
            .as_mut()
            .map(|app| app.resources.tick(now()))
    });
    run_resource_steps(steps.unwrap_or_default());
}

/// A pass now rather than at the next tick; nothing while nothing is read.
pub fn sample_resources_soon() {
    let steps = APP.with(|app| {
        app.borrow_mut()
            .as_mut()
            .map(|app| app.resources.sample_soon(now()))
    });
    run_resource_steps(steps.unwrap_or_default());
}

pub fn resource_pass_finished(finished: resources::Finished) {
    let steps = APP.with(|app| {
        app.borrow_mut()
            .as_mut()
            .map(|app| app.resources.finish(finished, now()))
    });
    run_resource_steps(steps.unwrap_or_default());
}

/// Runs the transcript watcher's steps with the app borrowed only while they are taken, and
/// redraws when what the reads found changed a row.
pub fn run_transcript_steps(steps: transcripts::Steps) {
    if steps.is_empty() {
        return;
    }
    let mut notes = Vec::new();
    let changed = APP.with(|app| {
        let mut app = app.borrow_mut();
        let Some(app) = app.as_mut() else {
            return false;
        };
        let updates = app.transcripts.run(
            steps,
            now(),
            transcript_timer_fired,
            transcript_read_finished,
        );
        transcript_updates::apply(&mut app.engine, &updates, &mut notes)
    });
    for note in &notes {
        log_event(note);
    }
    if changed {
        refresh();
    }
}

pub fn transcript_timer_fired(generation: u64) {
    let steps = APP.with(|app| {
        app.borrow_mut()
            .as_mut()
            .map(|app| app.transcripts.timer_fired(generation, now()))
    });
    run_transcript_steps(steps.unwrap_or_default());
}

pub fn transcript_read_finished(
    generation: u64,
    results: Vec<agent_watch_core::transcript_watcher::ReadResult<std::path::PathBuf>>,
) {
    let steps = APP.with(|app| {
        app.borrow_mut()
            .as_mut()
            .map(|app| app.transcripts.finish(generation, results, now()))
    });
    run_transcript_steps(steps.unwrap_or_default());
}
