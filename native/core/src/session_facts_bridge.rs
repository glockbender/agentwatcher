//! What a row's fields mean, for a shell that keeps the rows as plain records: the state a phase
//! belongs to, the place a click reaches, the process the session lives and dies with, whether it
//! is shown at all. The rules are `SessionSnapshot`'s own (`session`, `widget_row`).
//!
//! A session is sent as the few fields its answer reads, not whole: the widget asks at every
//! event about every row.

use std::collections::BTreeMap;

use serde::Deserialize;
use serde_json::{Value, json};

use crate::freshness::tracks_freshness;
use crate::memory_files::Swift;
use crate::resource_attribution::root_process_ids;
use crate::row_bridge::Figure;
use crate::session::{
    SessionAttention, SessionAttentionCounts, SessionPhase, SessionSnapshot, SessionThreadKind,
    is_shown,
};
use crate::session_reach::lives_in_its_app;
use crate::time::Moment;
use crate::widget_row::{is_app_thread, owns_only_commands, row_figure};
use crate::wire::{AgentSource, SessionClientKind};
use crate::working_copies::{FolderSource, folder_source, is_project_candidate};

#[derive(Deserialize)]
#[serde(tag = "rule", rename_all = "camelCase")]
pub(crate) enum Rule {
    /// What each phase means, and the states a person is shown, in their order.
    Vocabulary,
    /// What each session's fields mean, in the order given.
    Facts { sessions: Vec<Session> },
    /// How many of the sessions are in each state.
    Counts { sessions: Vec<Session> },
    /// The places in the list of the sessions a person is shown.
    #[serde(rename_all = "camelCase")]
    Shown {
        sessions: Vec<Session>,
        including_headless_runs: bool,
    },
    /// What each row says of memory and processor, from what the latest reading holds of it.
    Figures {
        sessions: Vec<Session>,
        held: Vec<Option<Figure>>,
    },
}

/// The fields of a session its facts are read from.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Session {
    id: String,
    source: AgentSource,
    phase: String,
    has_open_codex_question: bool,
    client_kind: Option<SessionClientKind>,
    thread_kind: Option<Swift<SessionThreadKind>>,
    #[serde(rename = "agentProcessID")]
    agent_process_id: Option<i32>,
    #[serde(rename = "sharedHostProcessID")]
    shared_host_process_id: Option<i32>,
    #[serde(rename = "viewerProcessID")]
    viewer_process_id: Option<i32>,
    continued_by: Option<Vec<String>>,
}

pub(crate) fn answer(rule: Rule) -> Option<Value> {
    Some(match rule {
        Rule::Vocabulary => json!({
            "phases": SessionPhase::ALL.map(|phase| json!({
                "phase": phase.name(),
                "attention": phase.attention().name(),
                "claimsWork": phase.claims_work(),
                "tracksFreshness": tracks_freshness(phase),
            })),
            "counted": SessionAttention::COUNTED.map(SessionAttention::name),
        }),
        Rule::Facts { sessions } => {
            json!(rows(sessions)?.iter().map(facts).collect::<Vec<_>>())
        }
        Rule::Counts { sessions } => {
            let counts = SessionAttentionCounts::of(&rows(sessions)?);
            json!({
                "needsPerson": counts.needs_person,
                "working": counts.working,
                "done": counts.done,
                "quiet": counts.quiet,
            })
        }
        Rule::Shown {
            sessions,
            including_headless_runs,
        } => {
            let rows = rows(sessions)?;
            json!(
                rows.iter()
                    .enumerate()
                    .filter(|(_, row)| is_shown(row, including_headless_runs))
                    .map(|(place, _)| place)
                    .collect::<Vec<_>>()
            )
        }
        Rule::Figures { sessions, held } => json!(
            rows(sessions)?
                .iter()
                .zip(held)
                .map(|(row, held)| row_figure(row, held.map(Figure::figure)).map(Figure::of))
                .collect::<Vec<_>>()
        ),
    })
}

fn facts(row: &SessionSnapshot) -> Value {
    json!({
        "attention": row.attention().name(),
        "hostKind": row.host_kind(),
        "hostProcessID": row.host_process_id(),
        "livingProcessID": row.living_process_id(),
        "rootProcessIDs": root_process_ids(row),
        "runsInASharedServer": row.runs_in_a_shared_server(),
        "ownsOnlyCommands": owns_only_commands(row),
        "isAppThread": is_app_thread(row),
        "isProjectCandidate": is_project_candidate(row),
        "folderSource": match folder_source(row) {
            Some(FolderSource::Chat) => "chat",
            Some(FolderSource::Process) => "process",
            None => "nowhere",
        },
        "isAppsOwn": lives_in_its_app(row),
        "transcriptLabel": row.transcript_label(),
    })
}

fn rows(sessions: Vec<Session>) -> Option<Vec<SessionSnapshot>> {
    sessions.into_iter().map(Session::row).collect()
}

impl Session {
    fn row(self) -> Option<SessionSnapshot> {
        let mut row = SessionSnapshot::new(&self.id, self.source, 0, Moment::from_unix_seconds(0));
        row.phase = SessionPhase::named(&self.phase)?;
        if self.has_open_codex_question {
            row.set_pending_codex_questions(Some(BTreeMap::from([(
                String::new(),
                Moment::from_unix_seconds(0),
            )])));
        }
        row.client_kind = self.client_kind;
        row.thread_kind = self.thread_kind.map(Into::into);
        row.agent_process_id = self.agent_process_id;
        row.shared_host_process_id = self.shared_host_process_id;
        row.viewer_process_id = self.viewer_process_id;
        row.continued_by = self.continued_by;
        Some(row)
    }
}

#[cfg(test)]
mod tests {
    use super::{Rule, answer};
    use serde_json::{Value, json};

    fn ask(question: Value) -> Option<Value> {
        answer(serde_json::from_value::<Rule>(question).ok()?)
    }

    fn row(changes: &Value) -> Value {
        let mut row = json!({
            "id": "claude:s1", "source": "claude", "phase": "idle", "hasOpenCodexQuestion": false,
        });
        for (key, value) in changes.as_object().expect("an object") {
            row[key] = value.clone();
        }
        row
    }

    #[test]
    fn a_sessions_facts_are_what_its_fields_mean() {
        let background = row(&json!({
            "clientKind": "background", "agentProcessID": 100, "viewerProcessID": 200,
            "continuedBy": ["s2"],
        }));
        let thread = row(&json!({
            "id": "codex:t", "source": "codex", "phase": "executing", "hasOpenCodexQuestion": true,
            "sharedHostProcessID": 7,
        }));
        assert_eq!(
            ask(json!({ "rule": "facts", "sessions": [background, thread] })),
            Some(json!([
                {
                    "attention": "quiet", "hostKind": "cli", "hostProcessID": 200,
                    "livingProcessID": 100, "rootProcessIDs": [100, 200],
                    "runsInASharedServer": false, "ownsOnlyCommands": false,
                    "isAppThread": false, "isProjectCandidate": false, "isAppsOwn": false,
                    "folderSource": "process", "transcriptLabel": "s2",
                },
                {
                    "attention": "needsPerson", "hostKind": null, "hostProcessID": null,
                    "livingProcessID": 7, "rootProcessIDs": [], "runsInASharedServer": true,
                    "ownsOnlyCommands": true, "isAppThread": false, "isAppsOwn": false,
                    "isProjectCandidate": false, "folderSource": "chat", "transcriptLabel": "t",
                },
            ]))
        );
    }

    #[test]
    fn a_projects_chat_is_a_persons_own_open_one_in_a_desktop_client() {
        let chat = json!({ "id": "codex:t", "source": "codex", "clientKind": "desktop" });
        let (chat_files, none) = (json!("chat"), json!("nowhere"));
        for (change, candidate, folder) in [
            (json!({}), true, &chat_files),
            (json!({ "threadKind": "user" }), true, &chat_files),
            (json!({ "threadKind": "subagent" }), false, &chat_files),
            (json!({ "threadKind": "review" }), false, &chat_files),
            (json!({ "phase": "sessionClosed" }), false, &none),
            (json!({ "phase": "terminalClosed" }), false, &none),
            (json!({ "clientKind": "cli" }), false, &json!("process")),
        ] {
            let mut session = row(&chat);
            for (key, value) in change.as_object().expect("an object") {
                session[key] = value.clone();
            }
            let facts = ask(json!({ "rule": "facts", "sessions": [session] })).expect("facts");
            assert_eq!(facts[0]["isProjectCandidate"], candidate, "{change}");
            assert_eq!(facts[0]["folderSource"], *folder, "{change}");
        }
    }

    /// Claude.app runs each session as a process of its own and stops it while staying open, so
    /// only a thread of Codex Desktop is vouched for by its application.
    #[test]
    fn only_a_codex_desktop_thread_lives_and_dies_with_its_app() {
        for (source, kind, held) in [
            ("codex", "desktop", true),
            ("codex", "cli", false),
            ("claude", "desktop", false),
        ] {
            let session = row(&json!({ "source": source, "clientKind": kind }));
            let facts = ask(json!({ "rule": "facts", "sessions": [session] })).expect("facts");
            assert_eq!(facts[0]["isAppsOwn"], held, "{source} {kind}");
        }
    }

    #[test]
    fn a_hidden_run_is_left_out_by_its_place_and_every_state_is_counted() {
        let run = row(&json!({ "clientKind": "headless", "phase": "executing" }));
        let sessions = json!([
            row(&json!({})),
            run,
            row(&json!({ "phase": "sessionClosed" }))
        ]);
        for (including, places) in [(false, json!([0, 2])), (true, json!([0, 1, 2]))] {
            assert_eq!(
                ask(json!({ "rule": "shown", "sessions": sessions,
                    "includingHeadlessRuns": including })),
                Some(places)
            );
        }
        assert_eq!(
            ask(json!({ "rule": "counts", "sessions": sessions })),
            Some(json!({ "needsPerson": 0, "working": 1, "done": 0, "quiet": 1 }))
        );
    }

    #[test]
    fn a_phase_nobody_knows_is_refused() {
        let odd = row(&json!({ "phase": "napping" }));
        assert_eq!(ask(json!({ "rule": "facts", "sessions": [odd] })), None);
    }
}
