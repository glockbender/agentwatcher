//! Which of a machine's processes are Claude sessions (`ClaudeProcessRules::live_sessions`). The
//! rules one by one are in `agent_process_rules` and `claude_record_recognition`; how an app that
//! holds the machine's list asks for the choice is in `process_search_bridge`.

use std::collections::BTreeMap;

use agent_watch_core::process::{
    ClaudeProcessRules, ClaudeSessionRecord, LiveProcesses, PathSpelling, ProcessSnapshot,
};
use agent_watch_core::{Moment, SessionClientKind};

const VERSION: &str = "/opt/claude/versions/2.1.334";
const APP: i32 = 42;

/// A machine of `(process, parent, path, arguments)`.
struct Machine(BTreeMap<i32, (i32, &'static str, &'static [&'static str])>);

impl Machine {
    fn new(processes: &[(i32, i32, &'static str, &'static [&'static str])]) -> Self {
        Self(
            processes
                .iter()
                .map(|&(id, parent, path, arguments)| (id, (parent, path, arguments)))
                .collect(),
        )
    }

    /// The sessions found, as process number and kind, with `gone` ended since the listing.
    fn sessions(&self, gone: &[i32]) -> Vec<(i32, Option<SessionClientKind>)> {
        let snapshot_of = |id: i32| {
            self.0
                .get(&id)
                .map(|(_, path, _)| ProcessSnapshot::new(id, "claude", Some(path)))
        };
        let parent_of = |id: i32| self.0.get(&id).map(|(parent, ..)| *parent);
        let arguments_of = |id: i32| {
            self.0
                .get(&id)
                .map(|(.., words)| words.iter().map(|word| (*word).to_owned()).collect())
        };
        let started_at =
            |id: i32| (!gone.contains(&id)).then(|| Moment::from_unix_seconds(i64::from(id)));
        let project_name = |id: i32| Some(format!("folder-{id}"));
        let listed: Vec<i32> = self.0.keys().rev().copied().collect();
        ClaudeProcessRules::by_path_alone()
            .live_sessions(
                &listed,
                &LiveProcesses {
                    snapshot_of: &snapshot_of,
                    parent_of: &parent_of,
                    arguments_of: &arguments_of,
                    started_at: &started_at,
                    project_name: &project_name,
                    own_process_id: APP,
                },
            )
            .into_iter()
            .map(|process| {
                assert_eq!(
                    process.project_name,
                    Some(format!("folder-{}", process.process_id))
                );
                (process.process_id, process.client_kind)
            })
            .collect()
    }
}

#[test]
fn one_claude_a_person_started_is_one_session_and_other_programs_are_none() {
    let machine = Machine::new(&[
        (10, 1, "/bin/zsh", &["zsh"]),
        (30, 10, VERSION, &["claude"]),
        (20, 10, VERSION, &["claude", "-p", "say ok"]),
        (40, 10, "/usr/bin/vim", &["vim"]),
    ]);
    assert_eq!(
        machine.sessions(&[]),
        [
            (20, Some(SessionClientKind::Headless)),
            (30, Some(SessionClientKind::Cli)),
        ],
        "in the order of their numbers, whatever order the system lists them in"
    );
    assert_eq!(
        machine.sessions(&[30]),
        [(20, Some(SessionClientKind::Headless))],
        "a process that ended after it was listed has no start"
    );
}

#[test]
fn an_agents_helper_is_no_session_and_does_not_hide_the_one_under_it() {
    let machine = Machine::new(&[
        (20, 1, VERSION, &["claude", "bg-pty-host", "3345bfdf"]),
        (21, 20, VERSION, &["claude", "--session-id", "b95a16c1"]),
        (30, 1, VERSION, &["claude", "attach", "3345bfdf"]),
    ]);
    assert_eq!(
        machine.sessions(&[]),
        [(21, Some(SessionClientKind::Background))]
    );

    let through_a_shell = Machine::new(&[
        (20, 1, VERSION, &["claude", "bg-spare"]),
        (21, 20, "/bin/zsh", &["zsh"]),
        (22, 21, VERSION, &["claude"]),
    ]);
    assert_eq!(
        through_a_shell.sessions(&[]),
        [(22, Some(SessionClientKind::Background))]
    );
}

#[test]
fn a_claude_under_another_session_or_started_by_the_app_is_none() {
    let machine = Machine::new(&[
        (20, 1, VERSION, &["claude"]),
        (21, 20, "/bin/sh", &["sh"]),
        (22, 21, VERSION, &["claude"]),
        (APP, 1, "/opt/AgentWatch", &["AgentWatch"]),
        (50, APP, "/usr/bin/node", &["node"]),
        (51, 50, VERSION, &["claude"]),
    ]);
    assert_eq!(machine.sessions(&[]), [(20, Some(SessionClientKind::Cli))]);
}

/// Windows cannot ask the system for another process's folder (ADR-0040), so it takes the name from
/// Claude Code's record; Swift asks the system. Only the name, never the path (ADR-0001).
#[test]
fn a_record_names_the_folder_its_session_works_in_and_not_the_path() {
    let windows = PathSpelling {
        backslash_separates: true,
        program_suffix: ".exe",
    };
    let name = |folder: &str| {
        let record = format!(r#"{{"pid":7,"entrypoint":"cli","cwd":"{folder}"}}"#);
        ClaudeSessionRecord::from_bytes(record.as_bytes())
            .expect("a record")
            .project_name(windows)
    };
    assert_eq!(name(r"C:\\Work\\orchard").as_deref(), Some("orchard"));
    assert_eq!(name(r"C:\\Work\\orchard\\").as_deref(), Some("orchard"));
    for no_name in ["", r"C:\\", "/", r"\\"] {
        assert_eq!(name(no_name), None, "{no_name}");
    }
    let without = ClaudeSessionRecord::from_bytes(br#"{"pid":7}"#).expect("a record");
    assert_eq!(without.project_name(windows), None);
}

/// A press on a background session's row looks for the terminal that shows it already.
#[test]
fn a_claude_is_found_by_the_words_it_was_started_with() {
    let machine = Machine::new(&[
        (10, 1, "/bin/zsh", &["zsh", "attach", "3345bfdf"]),
        (20, 10, VERSION, &["claude"]),
        (30, 10, VERSION, &["claude", "attach", "3345bfdf"]),
    ]);
    let running = |words: &[&str]| {
        ClaudeProcessRules::by_path_alone().is_running(
            &[10, 20, 30],
            &words
                .iter()
                .map(|word| (*word).to_owned())
                .collect::<Vec<_>>(),
            &|id| {
                let (_, path, _) = machine.0.get(&id)?;
                Some(ProcessSnapshot::new(id, "claude", Some(path)))
            },
            &|id| {
                let (.., words) = machine.0.get(&id)?;
                Some(words.iter().map(|word| (*word).to_owned()).collect())
            },
        )
    };
    assert!(running(&["attach", "3345bfdf"]));
    assert!(!running(&["attach", "77777777"]), "another job's viewer");
    assert!(!running(&["attach"]), "every word counts");
}
