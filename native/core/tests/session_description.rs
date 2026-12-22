//! What a session says about itself in its own files: the cases `SessionDescriptionResolverTests`
//! held, under the same names. Swift keeps only those about the end of a Claude transcript; the
//! rest are the Rust sender's and live here alone. The shapes pinned here are
//! undocumented internals of Claude Code and Codex, so a change to them fails here rather than
//! silently dropping a session's name.

use std::cell::{Cell, RefCell};

use agent_watch_core::JsonValue;
use agent_watch_core::capture::label_for_raw_identifier;
use agent_watch_core::process::PathSpelling;
use agent_watch_core::session_description::{
    CODEX_INDEX_BYTE_COUNT, CodexSessionResolution, TRANSCRIPT_TAIL_BYTE_COUNT, TitleFiles,
    claude_description_in_transcript_tail, codex_thread_name, project_name, resolve,
    resolve_codex_session,
};
use agent_watch_core::wire::{AgentSource, SessionDescription};

const INDEX: &str = "/tmp/session_index.jsonl";

fn json(text: &str) -> JsonValue {
    serde_json::from_str(text).unwrap()
}

fn lines(values: &[&str]) -> Vec<u8> {
    format!("{}\n", values.join("\n")).into_bytes()
}

fn nothing(_: &str, _: usize) -> Option<Vec<u8>> {
    None
}

fn claude_title(tail: &[u8]) -> Option<String> {
    claude_description_in_transcript_tail(tail).title
}

fn posix(path: &str) -> Option<String> {
    project_name(path, PathSpelling::default())
}

/// The opening record as Codex 0.162.0-alpha.2 writes it, trimmed to the fields read here, with
/// the next record after it as in a real file.
fn session_meta(source: &str, thread_source: Option<&str>) -> Vec<u8> {
    let source = if source.starts_with('{') {
        source.to_owned()
    } else {
        format!("\"{source}\"")
    };
    let thread_source = thread_source.map_or(String::new(), |value| {
        format!(r#","thread_source":"{value}""#)
    });
    format!(
        "{}\n{}\n",
        format_args!(
            r#"{{"type":"session_meta","payload":{{"id":"t","originator":"codex_work_desktop","source":{source}{thread_source}}}}}"#
        ),
        r#"{"type":"event_msg","payload":{"type":"task_started"}}"#
    )
    .into_bytes()
}

fn codex_payload(session_id: &str) -> JsonValue {
    json(&format!(
        r#"{{"session_id":"{session_id}","cwd":"/Users/ilya/Projects/agent-watch","transcript_path":"/tmp/rollout-{session_id}.jsonl"}}"#
    ))
}

/// Through the one entry point production uses: reading the index for a title and reading it
/// to decide whether the session is one of ours is the same read.
fn codex_resolution(session_id: &str, index: &[u8]) -> CodexSessionResolution {
    let read_tail = |_: &str, _: usize| Some(index.to_vec());
    resolve_codex_session(
        &json(&format!(r#"{{"session_id":"{session_id}"}}"#)),
        INDEX,
        &TitleFiles {
            read_tail: &read_tail,
            read_head: &nothing,
        },
        PathSpelling::default(),
    )
}

#[test]
fn reads_the_current_claude_title_from_a_transcript_tail() {
    let tail = lines(&[
        r#"{"type":"user","message":{"role":"user"}}"#,
        r#"{"type":"ai-title","aiTitle":"Первый заголовок","sessionId":"abc"}"#,
        r#"{"type":"assistant","message":{"role":"assistant"}}"#,
        r#"{"type":"ai-title","aiTitle":"AGENTS.md интеграция в CLAUDE.md","sessionId":"abc"}"#,
    ]);
    assert_eq!(
        claude_title(&tail).as_deref(),
        Some("AGENTS.md интеграция в CLAUDE.md"),
        "Claude rewrites the title as the topic evolves, so the last one wins"
    );
}

#[test]
fn a_truncated_first_line_does_not_abort_the_scan() {
    let tail = format!(
        "{}\n{}\n",
        r#"aiTitle":"обрезанный мусор"}"#,
        r#"{"type":"ai-title","aiTitle":"Целый заголовок","sessionId":"abc"}"#
    );
    assert_eq!(
        claude_title(tail.as_bytes()).as_deref(),
        Some("Целый заголовок")
    );
}

/// Rust only: a tail that starts inside a character, as a read of the last bytes of a file
/// does, still yields the lines after it.
#[test]
fn a_tail_that_begins_inside_a_character_is_still_read() {
    let mut tail = "й".as_bytes()[1..].to_vec();
    tail.extend(lines(&[
        r#"ный мусор"}"#,
        r#"{"type":"ai-title","aiTitle":"Целый заголовок"}"#,
    ]));
    assert_eq!(claude_title(&tail).as_deref(), Some("Целый заголовок"));
}

#[test]
fn a_transcript_without_a_title_yields_nothing() {
    assert_eq!(
        claude_title(&lines(&[r#"{"type":"user","message":{"role":"user"}}"#])),
        None
    );
}

#[test]
fn a_name_the_person_gave_outranks_claudes_own() {
    // The order Claude Code 2.1.284 re-appends its metadata in: the name a person gave comes
    // before its own title, so the newer record is not the one that wins.
    let tail = lines(&[
        r#"{"type":"ai-title","aiTitle":"Сгенерированный заголовок","sessionId":"abc"}"#,
        r#"{"type":"last-prompt","lastPrompt":"продолжай","sessionId":"abc"}"#,
        r#"{"type":"custom-title","customTitle":"Релиз 0.3","sessionId":"abc"}"#,
        r#"{"type":"ai-title","aiTitle":"Сгенерированный заголовок","sessionId":"abc"}"#,
    ]);
    assert_eq!(claude_title(&tail).as_deref(), Some("Релиз 0.3"));
}

#[test]
fn a_session_named_at_launch_has_a_name_without_an_ai_title() {
    // What `claude -p --name aw-name-probe` wrote, measured on Claude Code 2.1.284.
    let tail = lines(&[
        r#"{"type":"custom-title","customTitle":"aw-name-probe","sessionId":"abc"}"#,
        r#"{"type":"agent-name","agentName":"aw-name-probe","sessionId":"abc"}"#,
        r#"{"type":"user","message":{"role":"user"}}"#,
        r#"{"type":"assistant","message":{"role":"assistant"}}"#,
        r#"{"type":"custom-title","customTitle":"aw-name-probe","sessionId":"abc"}"#,
        r#"{"type":"agent-name","agentName":"aw-name-probe","sessionId":"abc"}"#,
    ]);
    assert_eq!(claude_title(&tail).as_deref(), Some("aw-name-probe"));
}

#[test]
fn a_name_taken_back_leaves_claudes_own_title() {
    for cleared in [r#""""#, r#""   ""#] {
        let taken_back =
            format!(r#"{{"type":"custom-title","customTitle":{cleared},"sessionId":"abc"}}"#);
        let tail = lines(&[
            r#"{"type":"custom-title","customTitle":"Старое имя","sessionId":"abc"}"#,
            &taken_back,
            r#"{"type":"ai-title","aiTitle":"Сгенерированный заголовок","sessionId":"abc"}"#,
        ]);
        assert_eq!(
            claude_title(&tail).as_deref(),
            Some("Сгенерированный заголовок"),
            "the newest name decides, and an empty one means there is none: {cleared}"
        );
    }
}

#[test]
fn a_prompt_that_reads_like_the_record_does_not_hide_the_name() {
    let tail = lines(&[
        r#"{"type":"custom-title","customTitle":"Релиз 0.3","sessionId":"abc"}"#,
        r#"{"type":"ai-title","aiTitle":"Сгенерированный заголовок","sessionId":"abc"}"#,
        r#"{"type":"user","message":{"role":"user","content":"custom-title"}}"#,
    ]);
    assert_eq!(claude_title(&tail).as_deref(), Some("Релиз 0.3"));
}

#[test]
fn reads_the_codex_thread_name_for_the_matching_session() {
    let index = lines(&[
        r#"{"id":"other","thread_name":"Чужая ветка","updated_at":"2026-09-01T18:57:29Z"}"#,
        r#"{"id":"mine","thread_name":"Спроектировать мониторинг AI-сессий","updated_at":"2026-09-02T21:59:36Z"}"#,
    ]);
    assert_eq!(
        codex_resolution("mine", &index)
            .description
            .and_then(|description| description.title)
            .as_deref(),
        Some("Спроектировать мониторинг AI-сессий")
    );
    let absent = codex_resolution("absent", &index);
    assert_eq!(absent.description, None);
    assert!(
        !absent.is_admitted,
        "a session the index does not name, with no transcript, is not reported"
    );
}

#[test]
fn codex_session_without_a_name_is_still_indexed() {
    let mut index = lines(&[r#"{"id":"new-thread"}"#]);
    index.extend(std::iter::repeat_n(b' ', TRANSCRIPT_TAIL_BYTE_COUNT + 1));
    // An admission check covers the whole index: a bounded read finds nothing here.
    let read_tail =
        |_: &str, byte_count: usize| (byte_count == CODEX_INDEX_BYTE_COUNT).then(|| index.clone());

    let resolution = resolve_codex_session(
        &json(r#"{"session_id":"new-thread","cwd":"/Users/ilya/Projects/agent-watch"}"#),
        INDEX,
        &TitleFiles {
            read_tail: &read_tail,
            read_head: &nothing,
        },
        PathSpelling::default(),
    );

    assert!(resolution.is_admitted);
    let description = resolution.description.unwrap();
    assert_eq!(description.title, None);
    assert_eq!(description.project_name.as_deref(), Some("agent-watch"));
}

/// The session ChatGPT.app runs to name a new thread has no transcript at all.
#[test]
fn the_session_that_names_a_thread_is_not_admitted() {
    let index = lines(&[r#"{"id":"user-thread","thread_name":"Visible"}"#]);
    let read_tail = |_: &str, _: usize| Some(index.clone());
    let read_head = |_: &str, _: usize| Some(session_meta("vscode", Some("user")));

    let resolution = resolve_codex_session(
        &json(r#"{"session_id":"title-session","transcript_path":null}"#),
        INDEX,
        &TitleFiles {
            read_tail: &read_tail,
            read_head: &read_head,
        },
        PathSpelling::default(),
    );

    assert!(!resolution.is_admitted);
    assert_eq!(resolution.description, None);
}

/// A new thread enters the index only once it is named; its transcript is already there and
/// says a person started it.
#[test]
fn a_thread_not_yet_in_the_index_is_admitted_by_its_transcript() {
    let index = lines(&[r#"{"id":"older-thread","thread_name":"Older"}"#]);
    for index_read in [Some(index), None] {
        let read_path = RefCell::new(None);
        let read_tail = |_: &str, _: usize| index_read.clone();
        let read_head = |path: &str, _: usize| {
            read_path.replace(Some(path.to_owned()));
            Some(session_meta("vscode", Some("user")))
        };

        let resolution = resolve_codex_session(
            &codex_payload("new-thread"),
            INDEX,
            &TitleFiles {
                read_tail: &read_tail,
                read_head: &read_head,
            },
            PathSpelling::default(),
        );

        assert!(resolution.is_admitted);
        let description = resolution.description.unwrap();
        assert_eq!(description.title, None, "named only once the index has it");
        assert_eq!(description.project_name.as_deref(), Some("agent-watch"));
        assert_eq!(
            read_path.into_inner().as_deref(),
            Some("/tmp/rollout-new-thread.jsonl")
        );
    }
}

#[test]
fn transcripts_of_threads_a_person_did_not_start_are_not_enough() {
    let guardian = r#"{"subagent":{"other":"guardian"}}"#;
    let spawned = r#"{"subagent":{"thread_spawn":{}}}"#;
    let refused: [(&str, Option<Vec<u8>>); 6] = [
        (
            "approval reviewer",
            Some(session_meta(guardian, Some("guardian_review"))),
        ),
        ("subagent", Some(session_meta(spawned, Some("subagent")))),
        ("an older Codex", Some(session_meta("vscode", None))),
        ("no transcript yet", None),
        (
            "first record still being written",
            Some(br#"{"type":"session_meta","payload":{"thread_sou"#.to_vec()),
        ),
        (
            "a first record of another kind",
            Some(b"{\"type\":\"event_msg\",\"payload\":{\"thread_source\":\"user\"}}\n".to_vec()),
        ),
    ];
    for (name, head) in refused {
        let read_tail = |_: &str, _: usize| Some(Vec::new());
        let read_head = |_: &str, _: usize| head.clone();
        let resolution = resolve_codex_session(
            &codex_payload("not-indexed"),
            INDEX,
            &TitleFiles {
                read_tail: &read_tail,
                read_head: &read_head,
            },
            PathSpelling::default(),
        );
        assert!(!resolution.is_admitted, "{name}");
    }
}

#[test]
fn a_codex_exec_run_is_admitted_as_a_headless_run() {
    let read_tail = |_: &str, _: usize| Some(Vec::new());
    let read_head = |_: &str, _: usize| Some(session_meta("exec", Some("user")));

    let resolution = resolve_codex_session(
        &codex_payload("exec-run"),
        INDEX,
        &TitleFiles {
            read_tail: &read_tail,
            read_head: &read_head,
        },
        PathSpelling::default(),
    );

    assert!(resolution.is_admitted);
    assert!(resolution.is_headless_run);
    assert_eq!(
        resolution
            .description
            .and_then(|description| description.project_name)
            .as_deref(),
        Some("agent-watch")
    );
}

#[test]
fn a_thread_typed_into_a_window_is_no_headless_run() {
    for source in ["vscode", "cli"] {
        let read_tail = |_: &str, _: usize| Some(Vec::new());
        let read_head = |_: &str, _: usize| Some(session_meta(source, Some("user")));

        let resolution = resolve_codex_session(
            &codex_payload("typed"),
            INDEX,
            &TitleFiles {
                read_tail: &read_tail,
                read_head: &read_head,
            },
            PathSpelling::default(),
        );

        assert!(resolution.is_admitted, "{source}");
        assert!(!resolution.is_headless_run, "{source}");
    }
}

#[test]
fn a_later_codex_entry_supersedes_an_earlier_one() {
    let index = lines(&[
        r#"{"id":"mine","thread_name":"Старое имя"}"#,
        r#"{"id":"mine","thread_name":"Новое имя"}"#,
    ]);
    assert_eq!(
        codex_resolution("mine", &index)
            .description
            .and_then(|description| description.title)
            .as_deref(),
        Some("Новое имя")
    );
}

/// The resolver takes no event name at all, so nothing about the event can change what it
/// answers, and the file is read on every call.
#[test]
fn nothing_about_the_event_can_change_what_is_resolved() {
    let reads = Cell::new(0);
    let read_tail = |_: &str, _: usize| {
        reads.set(reads.get() + 1);
        Some(r#"{"type":"ai-title","aiTitle":"Из транскрипта"}"#.as_bytes().to_vec())
    };
    let files = TitleFiles {
        read_tail: &read_tail,
        read_head: &nothing,
    };
    let payload = json(
        r#"{"session_id":"raw-uuid","transcript_path":"/tmp/transcript.jsonl","cwd":"/Users/x/CommonProjects/agent-watch","hook_event_name":"PreToolUse"}"#,
    );

    let first = resolve(
        AgentSource::Claude,
        &payload,
        INDEX,
        &files,
        PathSpelling::default(),
    );
    let second = resolve(
        AgentSource::Claude,
        &payload,
        INDEX,
        &files,
        PathSpelling::default(),
    );

    assert_eq!(
        first
            .as_ref()
            .and_then(|description| description.title.as_deref()),
        Some("Из транскрипта")
    );
    assert_eq!(
        first, second,
        "the same inputs answer the same, whatever event carried them"
    );
    assert_eq!(
        reads.get(),
        2,
        "and the file is read every time, not once per turn"
    );
}

#[test]
fn reads_the_title_and_branch_from_the_same_tail() {
    let tail = lines(&[
        r#"{"type":"user","cwd":"/Users/x/CommonProjects/agent-watch","gitBranch":"main"}"#,
        r#"{"type":"ai-title","aiTitle":"Заголовок"}"#,
    ]);
    let description = claude_description_in_transcript_tail(&tail);
    assert_eq!(description.title.as_deref(), Some("Заголовок"));
    assert_eq!(description.git_branch.as_deref(), Some("main"));
}

/// Only the directory's own name travels. See ADR-0001.
#[test]
fn only_the_last_component_of_the_working_directory_travels() {
    assert_eq!(
        posix("/Users/x/CommonProjects/agent-watch").as_deref(),
        Some("agent-watch")
    );
    assert_eq!(posix("/Users/x/repo/").as_deref(), Some("repo"));
    assert_eq!(posix("/"), None);
    assert_eq!(posix(""), None);
}

/// Rust only: a working directory as Windows writes it, by the caller's spelling.
#[test]
fn a_windows_working_directory_gives_its_own_name() {
    let windows = PathSpelling {
        backslash_separates: true,
        program_suffix: ".exe",
    };
    assert_eq!(
        project_name(r"C:\Users\someone\Projects\agent-watch\", windows).as_deref(),
        Some("agent-watch")
    );
    assert_eq!(project_name(r"C:\", windows).as_deref(), Some("C:"));
    assert_eq!(
        posix(r"C:\Users\someone\repo").as_deref(),
        Some(r"C:\Users\someone\repo")
    );
}

#[test]
fn the_project_name_comes_from_the_payload_for_both_agents() {
    let files = TitleFiles {
        read_tail: &nothing,
        read_head: &nothing,
    };
    for source in [AgentSource::Claude, AgentSource::Codex] {
        assert_eq!(
            resolve(
                source,
                &json(r#"{"cwd":"/Users/x/CommonProjects/agent-watch"}"#),
                INDEX,
                &files,
                PathSpelling::default(),
            )
            .and_then(|description| description.project_name)
            .as_deref(),
            Some("agent-watch"),
            "{source:?} reports its working directory in the hook payload"
        );
    }
}

#[test]
fn resolve_reads_the_transcript_path_claude_supplied_in_the_raw_payload() {
    let requested = RefCell::new(None);
    let read_tail = |path: &str, _: usize| {
        requested.replace(Some(path.to_owned()));
        Some(r#"{"type":"ai-title","aiTitle":"Из транскрипта"}"#.as_bytes().to_vec())
    };
    let description = resolve(
        AgentSource::Claude,
        &json(r#"{"session_id":"raw-uuid","transcript_path":"/tmp/transcript.jsonl"}"#),
        INDEX,
        &TitleFiles {
            read_tail: &read_tail,
            read_head: &nothing,
        },
        PathSpelling::default(),
    );
    assert_eq!(
        description,
        Some(SessionDescription {
            title: Some("Из транскрипта".to_owned()),
            ..SessionDescription::default()
        })
    );
    assert_eq!(
        requested.into_inner().as_deref(),
        Some("/tmp/transcript.jsonl")
    );
}

#[test]
fn an_unreadable_file_resolves_to_no_title_rather_than_an_error() {
    let files = TitleFiles {
        read_tail: &nothing,
        read_head: &nothing,
    };
    assert_eq!(
        resolve(
            AgentSource::Claude,
            &json(r#"{"transcript_path":"/nope"}"#),
            INDEX,
            &files,
            PathSpelling::default(),
        ),
        None
    );
}

#[test]
fn a_claude_payload_without_a_transcript_path_resolves_to_no_title() {
    let reads = RefCell::new(None);
    let read_tail = |path: &str, _: usize| {
        reads.replace(Some(path.to_owned()));
        None
    };
    let files = TitleFiles {
        read_tail: &read_tail,
        read_head: &nothing,
    };
    assert_eq!(
        resolve(
            AgentSource::Claude,
            &json(r#"{"session_id":"raw-uuid"}"#),
            INDEX,
            &files,
            PathSpelling::default(),
        ),
        None
    );
    assert_eq!(
        reads.into_inner(),
        None,
        "without a path there is nothing to read"
    );
}

#[test]
fn resolve_reads_the_codex_index_at_the_given_path() {
    let requested = RefCell::new(None);
    let read_tail = |path: &str, _: usize| {
        requested.replace(Some(path.to_owned()));
        Some(
            r#"{"id":"raw-uuid","thread_name":"Из индекса тредов"}"#
                .as_bytes()
                .to_vec(),
        )
    };
    let description = resolve(
        AgentSource::Codex,
        &json(r#"{"session_id":"raw-uuid"}"#),
        INDEX,
        &TitleFiles {
            read_tail: &read_tail,
            read_head: &nothing,
        },
        PathSpelling::default(),
    );
    assert_eq!(
        description
            .and_then(|description| description.title)
            .as_deref(),
        Some("Из индекса тредов")
    );
    assert_eq!(requested.into_inner().as_deref(), Some(INDEX));
}

#[test]
fn a_codex_payload_without_a_session_id_resolves_to_no_title() {
    let reads = RefCell::new(None);
    let read_tail = |path: &str, _: usize| {
        reads.replace(Some(path.to_owned()));
        None
    };
    let files = TitleFiles {
        read_tail: &read_tail,
        read_head: &nothing,
    };
    assert_eq!(
        resolve(
            AgentSource::Codex,
            &json("{}"),
            INDEX,
            &files,
            PathSpelling::default()
        ),
        None
    );
    assert_eq!(reads.into_inner(), None);
}

// The cases of `CodexThreadIndexTests`: the name found by the session's label.

const THREAD: &str = "01a05e55-adab-7881-abc6-b9fe09056a27";
const OTHER: &str = "019dcf8f-dbab-7573-8b4e-00720b3d58c3";

fn named(id: &str, name: &str) -> String {
    format!(r#"{{"id":"{id}","thread_name":"{name}"}}"#)
}

fn name_of_the_thread(index: &[&str]) -> Option<String> {
    codex_thread_name(&label_for_raw_identifier(THREAD), &lines(index))
}

#[test]
fn a_thread_is_found_by_hashing_the_identifiers_in_the_index() {
    let index = [
        &named(OTHER, "someone else's thread")[..],
        &named(THREAD, "Разобрать тред и задачи"),
    ];
    assert_eq!(
        name_of_the_thread(&index).as_deref(),
        Some("Разобрать тред и задачи")
    );
}

#[test]
fn the_last_name_a_thread_was_given_is_the_one_it_goes_by() {
    let index = [
        &named(THREAD, "New voice chat")[..],
        &named(OTHER, "someone else's thread"),
        &named(THREAD, "Realtime Voice Chat"),
        // Swift keeps the name it has when a later line gives none.
        &format!(r#"{{"id":"{THREAD}"}}"#),
    ];
    assert_eq!(
        name_of_the_thread(&index).as_deref(),
        Some("Realtime Voice Chat")
    );
}

#[test]
fn an_unreadable_line_does_not_hide_the_threads_below_it() {
    let index = [
        &format!(r#"{{"id":"{THREAD}","thread_name"#)[..],
        &named(THREAD, "Разобрать тред и задачи"),
        r#"{"id":"01a05e55-adab"#,
    ];
    assert_eq!(
        name_of_the_thread(&index).as_deref(),
        Some("Разобрать тред и задачи")
    );
}

#[test]
fn a_thread_the_index_does_not_name_has_no_name() {
    let index = [
        &named(OTHER, "someone else's thread")[..],
        &format!(r#"{{"id":"{THREAD}"}}"#),
    ];
    assert_eq!(name_of_the_thread(&index), None);
}
