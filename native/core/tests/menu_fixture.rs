//! What the status menu says and what its icon decides, against what the Swift app wrote:
//! `Fixtures/Menu`, recorded by `MenuFixtureTests` on macOS 27.2 before these rules moved to the
//! core (step 3.2 of the Windows plan).
//!
//! The sessions come in through the session memory file, as in `widget_text_fixture`. Where
//! Swift asks a session's reach, the fixture names whether the agent can be ended, which is all
//! the menu's lines read of it.

use std::path::PathBuf;

use agent_watch_core::memory_files::read_session_memory;
use agent_watch_core::menu::{
    attention_name, machine_line, menu_session_lines, summary_line, widget_line_title,
};
use agent_watch_core::menu_icon::{breath_fraction, grid_columns, sphere_layout};
use agent_watch_core::{
    JsonValue, MachineFigure, MemoryPressure, ResourceFigure, SessionAttention,
    SessionAttentionCounts, SessionSnapshot,
};

fn recorded_json(name: &str) -> JsonValue {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../Fixtures/Menu")
        .join(name);
    let bytes = std::fs::read(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    serde_json::from_slice(&bytes).expect("JSON")
}

fn sessions() -> Vec<SessionSnapshot> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../Fixtures/Menu/sessions.json");
    let bytes = std::fs::read(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    read_session_memory(&bytes).sessions
}

fn field<'a>(value: &'a JsonValue, key: &str) -> &'a JsonValue {
    value
        .as_object()
        .and_then(|object| object.get(key))
        .unwrap_or_else(|| panic!("no {key} in {value:?}"))
}

fn items(value: &JsonValue) -> &[JsonValue] {
    match value {
        JsonValue::Array(items) => items,
        other => panic!("not a list: {other:?}"),
    }
}

fn text(value: &JsonValue) -> &str {
    match value {
        JsonValue::String(text) => text,
        other => panic!("not a text: {other:?}"),
    }
}

fn number(value: &JsonValue) -> Option<f64> {
    match value {
        JsonValue::Null => None,
        JsonValue::Number(number) => Some(*number),
        other => panic!("not a number: {other:?}"),
    }
}

fn flag(value: &JsonValue) -> bool {
    match value {
        JsonValue::Bool(flag) => *flag,
        other => panic!("not a flag: {other:?}"),
    }
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "the fixture's counts and sizes are whole and small enough"
)]
fn whole(value: &JsonValue) -> u64 {
    number(value).unwrap_or_else(|| panic!("no number in {value:?}")) as u64
}

fn count(value: &JsonValue) -> usize {
    usize::try_from(whole(value)).unwrap_or_else(|_| panic!("too large: {value:?}"))
}

fn attention(name: &str) -> SessionAttention {
    SessionAttention::named(name).unwrap_or_else(|| panic!("no attention named {name}"))
}

/// Every session Swift wrote is read back: a memory file that does not read gives none, and the
/// lines below would compare nothing.
#[test]
fn every_recorded_session_is_read() {
    assert_eq!(sessions().len(), 20);
}

#[test]
fn the_summary_line_is_the_one_swift_wrote() {
    let menu = recorded_json("menu.json");
    let summaries = items(field(&menu, "summaries"));
    assert_eq!(summaries.len(), 256);
    for entry in summaries {
        let counts: Vec<usize> = items(field(entry, "counts")).iter().map(count).collect();
        let [needs_person, working, done, quiet] = counts[..] else {
            panic!("four counts: {counts:?}");
        };
        let counts = SessionAttentionCounts {
            needs_person,
            working,
            done,
            quiet,
        };
        assert_eq!(
            summary_line(counts),
            text(field(entry, "text")),
            "{counts:?}"
        );
    }
}

#[test]
fn the_names_and_the_widget_line_are_the_ones_swift_wrote() {
    let menu = recorded_json("menu.json");
    for entry in items(field(&menu, "names")) {
        assert_eq!(
            attention_name(attention(text(field(entry, "attention")))),
            text(field(entry, "name"))
        );
    }
    for entry in items(field(&menu, "widgetTitles")) {
        assert_eq!(
            widget_line_title(flag(field(entry, "isWidgetVisible"))),
            text(field(entry, "title"))
        );
    }
}

#[test]
fn the_session_lines_are_the_ones_swift_wrote() {
    let menu = recorded_json("menu.json");
    let sessions = sessions();
    let mut compared = 0;
    for entry in items(field(&menu, "sessionLines")) {
        let listing: Vec<SessionAttention> = items(field(entry, "listing"))
            .iter()
            .map(|name| attention(text(name)))
            .collect();
        let can_end = flag(field(entry, "canEnd"));
        let lines = menu_session_lines(&sessions, &listing, |_| can_end);
        let recorded = items(field(entry, "lines"));
        assert_eq!(lines.len(), recorded.len(), "{listing:?} {can_end}");
        for (line, recorded) in lines.iter().zip(recorded) {
            let context = format!("{listing:?} {can_end} {}", line.session_id);
            assert_eq!(
                line.session_id,
                text(field(recorded, "sessionID")),
                "{context}"
            );
            assert_eq!(
                line.attention.name(),
                text(field(recorded, "attention")),
                "{context}"
            );
            assert_eq!(
                line.phase.name(),
                text(field(recorded, "phase")),
                "{context}"
            );
            assert_eq!(line.title, text(field(recorded, "title")), "{context}");
            assert_eq!(
                line.is_enabled,
                flag(field(recorded, "isEnabled")),
                "{context}"
            );
            assert_eq!(
                line.leads_to_question,
                flag(field(recorded, "leadsToQuestion")),
                "{context}"
            );
            compared += 1;
        }
    }
    assert_eq!(compared, 60);
}

#[test]
fn the_machine_line_is_the_one_swift_wrote() {
    let menu = recorded_json("menu.json");
    let nothing = ResourceFigure {
        footprint: 0,
        cpu_load: None,
    };
    for entry in items(field(&menu, "machineLines")) {
        let pressure = match field(entry, "pressure") {
            JsonValue::Null => None,
            name => Some(match text(name) {
                "normal" => MemoryPressure::Normal,
                "warning" => MemoryPressure::Warning,
                "critical" => MemoryPressure::Critical,
                other => panic!("no pressure named {other}"),
            }),
        };
        let figure = MachineFigure {
            physical: whole(field(entry, "physical")),
            used: whole(field(entry, "used")),
            swap_used: whole(field(entry, "swapUsed")),
            pressure,
            cores: number(field(entry, "cores")).map(|_| {
                u32::try_from(whole(field(entry, "cores"))).unwrap_or_else(|_| panic!("cores"))
            }),
            load: number(field(entry, "load")),
            agents: nothing,
            applications: nothing,
            agent_watch: None,
            left_behind: nothing,
            everything_else: nothing,
        };
        let line = machine_line("Mac", &figure);
        assert_eq!(line.title, text(field(entry, "title")), "{figure:?}");
        assert_eq!(line.tooltip, text(field(entry, "tooltip")), "{figure:?}");
    }
}

#[test]
fn the_icon_decides_what_swift_decided() {
    let icon = recorded_json("icon.json");
    for entry in items(field(&icon, "grids")) {
        let columns: Vec<Vec<usize>> = items(field(entry, "columns"))
            .iter()
            .map(|column| items(column).iter().map(count).collect())
            .collect();
        assert_eq!(grid_columns(count(field(entry, "count"))), columns);
    }
    for entry in items(field(&icon, "spheres")) {
        let counts: Vec<usize> = items(field(entry, "counts")).iter().map(count).collect();
        let first = flag(field(entry, "needsPersonFirst"));
        let shares = sphere_layout(&counts, first);
        let recorded = items(field(entry, "shares"));
        assert_eq!(shares.len(), recorded.len(), "{counts:?} {first}");
        for (share, recorded) in shares.iter().zip(recorded) {
            assert_eq!(
                Some(share.share),
                number(field(recorded, "share")),
                "{counts:?} {first}"
            );
            assert_eq!(
                Some(share.angle),
                number(field(recorded, "angle")),
                "{counts:?} {first}"
            );
        }
    }
    for entry in items(field(&icon, "breaths")) {
        let depth = number(field(entry, "depth")).unwrap_or_default();
        let phase = number(field(entry, "phase")).unwrap_or_default();
        assert_eq!(
            Some(breath_fraction(depth, phase)),
            number(field(entry, "fraction")),
            "{depth} {phase}"
        );
    }
}
