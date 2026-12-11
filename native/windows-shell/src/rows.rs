//! What the widget's rows and the icon's summary say, from the engine's sessions. Every rule is
//! the core's: the order, the name, the time since the last event and the lamp's colour; this
//! only puts them together for the window, so it can be checked without one.

use agent_watch_core::menu::{MenuSessionLine, menu_session_lines, summary_line};
use agent_watch_core::session::SessionAttentionCounts;
use agent_watch_core::theme::{Look, srgb_bytes};
use agent_watch_core::theme_look::{self, IconCell, phase_counts};
use agent_watch_core::widget_row_parts::accessible_row_name;
use agent_watch_core::widget_text::{compact_elapsed_between, row_name};
use agent_watch_core::{Moment, SessionOrdering, SessionSnapshot};

use crate::settings::Settings;

/// One row as the window draws it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RowView {
    pub id: String,
    pub elapsed: String,
    /// The lamp's colour as `0xRRGGBB`.
    pub lamp: u32,
    pub title: String,
    pub spoken: String,
}

/// What a row shows when the session has no name and the layout keeps no stand-in, as the core's
/// accessible name says it.
const UNNAMED: &str = "Session";

/// The rows of `sessions`, in the order the settings name. The order is remembered across calls
/// by `ordering`, as the core asks; each lamp is the theme's for the session's phase.
pub fn rows<'a>(
    sessions: impl IntoIterator<Item = &'a SessionSnapshot>,
    ordering: &mut SessionOrdering,
    settings: &Settings,
    look: &Look,
    now: Moment,
) -> Vec<RowView> {
    ordering
        .order(sessions, settings.order, &settings.blocks, now)
        .into_iter()
        .map(|snapshot| RowView {
            id: snapshot.id().to_owned(),
            elapsed: compact_elapsed_between(now, snapshot.last_observed_at),
            lamp: rgb(&look.lamp_style(snapshot.phase).color),
            title: row_name(snapshot, &settings.layout, true).unwrap_or_else(|| UNNAMED.to_owned()),
            spoken: accessible_row_name(snapshot, &settings.layout),
        })
        .collect()
}

/// The icon's summary: the same sentence as the menu's first line on macOS.
pub fn summary<'a>(sessions: impl IntoIterator<Item = &'a SessionSnapshot>) -> String {
    let sessions: Vec<SessionSnapshot> = sessions.into_iter().cloned().collect();
    summary_line(SessionAttentionCounts::of(&sessions))
}

/// The icon's cells: the states the settings show, in the colours of `look`.
pub fn icon_cells(sessions: &[SessionSnapshot], settings: &Settings, look: &Look) -> Vec<IconCell> {
    theme_look::icon_cells(
        SessionAttentionCounts::of(sessions),
        &settings.icon_attentions,
        look,
        &phase_counts(sessions),
        &settings.theme.timing.menu_bar,
    )
}

/// The menu's lines for `sessions`, handed in the widget's order so a line sits where its row
/// does, for the states the settings list. Nothing here can end an agent yet, so a headless
/// run's line says so and is disabled.
pub fn menu_lines(sessions: &[SessionSnapshot], settings: &Settings) -> Vec<MenuSessionLine> {
    menu_session_lines(sessions, &settings.menu_attentions, |_| false)
}

/// A colour as `0xRRGGBB`; what is not one is the grey of a lamp with nothing to say.
pub fn rgb(colour: &str) -> u32 {
    srgb_bytes(colour).map_or(0x0098_989D, |[red, green, blue, _]| {
        u32::from_be_bytes([0, red, green, blue])
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use agent_watch_core::widget_row::RowLayout;
    use agent_watch_core::{AgentSource, SessionPhase};

    fn session(
        id: &str,
        arrival: i64,
        phase: SessionPhase,
        title: Option<&str>,
    ) -> SessionSnapshot {
        let mut snapshot = SessionSnapshot::new(
            id,
            AgentSource::Claude,
            arrival,
            Moment::from_unix_seconds(1_700_000_000),
        );
        snapshot.phase = phase;
        snapshot.title = title.map(str::to_owned);
        snapshot.project_name = Some("agentwatcher".to_owned());
        snapshot
    }

    #[test]
    fn rows_come_in_arrival_order_with_the_cores_words() {
        let sessions = [
            session(
                "b",
                2,
                SessionPhase::WaitingForUser,
                Some("Fix the login test"),
            ),
            session("a", 1, SessionPhase::Executing, None),
        ];
        let now = Moment::from_unix_seconds(1_700_000_000 + 90);
        let settings = Settings::standard();
        let rows = rows(
            &sessions,
            &mut SessionOrdering::new(),
            &settings,
            settings.look(true),
            now,
        );
        let ids: Vec<&str> = rows.iter().map(|row| row.id.as_str()).collect();
        assert_eq!(ids, ["a", "b"]);
        assert_eq!(rows[1].title, "Fix the login test");
        assert_eq!(
            rows[0].title,
            row_name(&sessions[1], &RowLayout::standard(), true).unwrap_or_default()
        );
        assert_eq!(
            rows[0].elapsed,
            compact_elapsed_between(now, sessions[1].last_observed_at)
        );
        assert_eq!(rows[0].lamp, 0x0000_FF5C);
        assert_eq!(rows[1].lamp, 0x00FF_9F0A);
        assert_eq!(
            rows[1].spoken,
            accessible_row_name(&sessions[0], &RowLayout::standard())
        );
    }

    #[test]
    fn the_summary_is_the_menus_first_line() {
        let sessions = [session("a", 1, SessionPhase::Executing, None)];
        assert_eq!(
            summary(&sessions),
            summary_line(SessionAttentionCounts::of(&sessions))
        );
        assert_eq!(summary([]), summary_line(SessionAttentionCounts::EMPTY));
    }
}
