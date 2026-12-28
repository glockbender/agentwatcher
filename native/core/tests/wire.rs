//! The request as it crosses to the app, and the JSON it carries.
//!
//! The app that reads it is still the Swift one, so "works" means "the Swift decoder reads the
//! same request out of it". That cannot be run from here, so this file pins every name the
//! Swift types spell and writes the messages down (`Fixtures/Wire/requests.jsonl`), and
//! `WireFixtureTests` in the Swift package decodes them. Both sides also read
//! `Fixtures/Wire/readings.jsonl`, the requests written in an unusual way, and must agree on it.

use std::collections::BTreeSet;
use std::fs;

use agent_watch_core::project_catalog::WatchDestination;
use agent_watch_core::wire::control;
use agent_watch_core::{
    AgentSource, BackgroundWorkKind, HookCaptureError, HookIngressRequest, JsonValue,
    SessionClientKind, SessionDescription, redact,
};

fn keys(value: &serde_json::Value) -> BTreeSet<&str> {
    value
        .as_object()
        .expect("an object")
        .keys()
        .map(String::as_str)
        .collect()
}

fn written(request: &HookIngressRequest) -> serde_json::Value {
    serde_json::from_slice(&request.to_message().unwrap()).unwrap()
}

/// One request with every field said, built the way a sender builds it: the payload through
/// the redaction, the rest beside it.
fn a_full_request() -> HookIngressRequest {
    let payload = serde_json::from_str::<JsonValue>(
        r#"{"session_id": "5c1e0b7a-2d4f-4e8a-9b36-7f0a1c2d3e4f", "hook_event_name": "PreToolUse",
            "tool_name": "Bash", "tool_use_id": "toolu_01CePmLevgH5XrWyBCgawVe9",
            "tool_input": {"command": "cargo test", "run_in_background": true},
            "cwd": "C:\\Users\\someone\\project", "permission_mode": "plan"}"#,
    )
    .unwrap();
    HookIngressRequest {
        agent_process_id: Some(4242),
        shared_host_process_id: Some(4243),
        client_kind: Some(SessionClientKind::Cli),
        description: Some(SessionDescription {
            title: Some("Port the core".to_owned()),
            project_name: Some("agentwatcher".to_owned()),
            git_branch: Some("claude/rust-core".to_owned()),
        }),
        tool_runs_in_background: Some(true),
        background_work: Some(vec![BackgroundWorkKind::Shell]),
        agent_folder_label: Some("id_0123456789abcdef".to_owned()),
        ..HookIngressRequest::new(
            AgentSource::Claude,
            "PreToolUse",
            redact("PreToolUse", &payload).unwrap().payload,
        )
    }
}

/// The names are the Swift properties' own. One letter off and the Swift decoder reads an
/// absent optional instead of failing — `agentProcessId` would cost every row its process.
#[test]
fn every_field_is_spelled_as_the_swift_app_reads_it() {
    let request = written(&a_full_request());

    assert_eq!(
        keys(&request),
        BTreeSet::from([
            "schemaVersion",
            "source",
            "declaredEvent",
            "payload",
            "agentProcessID",
            "sharedHostProcessID",
            "clientKind",
            "description",
            "toolRunsInBackground",
            "backgroundWork",
            "agentFolderLabel",
        ])
    );
    assert_eq!(
        keys(&request["description"]),
        BTreeSet::from(["title", "projectName", "gitBranch"])
    );
    assert_eq!(request["schemaVersion"], 1);
    assert_eq!(request["source"], "claude");
    assert_eq!(request["clientKind"], "cli");
    assert_eq!(request["agentProcessID"], 4242);
    assert_eq!(request["sharedHostProcessID"], 4243);
    assert_eq!(request["backgroundWork"], serde_json::json!(["shell"]));
}

#[test]
fn every_word_of_an_enumerated_field_is_the_swift_raw_value() {
    let word = |value: &dyn erased::Word| value.word();
    assert_eq!(
        [word(&AgentSource::Claude), word(&AgentSource::Codex)],
        ["claude", "codex"]
    );
    assert_eq!(
        [
            word(&SessionClientKind::Desktop),
            word(&SessionClientKind::Cli),
            word(&SessionClientKind::Background),
            word(&SessionClientKind::Headless)
        ],
        ["desktop", "cli", "background", "headless"]
    );
    assert_eq!(
        [
            word(&BackgroundWorkKind::Shell),
            word(&BackgroundWorkKind::Subagent),
            word(&BackgroundWorkKind::Monitor),
            word(&BackgroundWorkKind::Workflow),
            word(&BackgroundWorkKind::Other)
        ],
        ["shell", "subagent", "monitor", "workflow", "other"]
    );
}

/// A source and a kind of background work are spelled twice in the code: once for the wire and
/// once for whoever reads a word — a session's identifier, the sender's command line, a
/// record of what a session left running. The two spellings are one.
#[test]
fn a_value_is_named_by_the_word_it_is_written_as() {
    let word = |value: &dyn erased::Word| value.word();
    for source in AgentSource::ALL {
        assert_eq!(source.name(), word(&source));
        assert_eq!(AgentSource::named(source.name()), Some(source));
    }
    for kind in BackgroundWorkKind::ALL {
        assert_eq!(kind.name(), word(&kind));
        assert_eq!(BackgroundWorkKind::named(kind.name()), Some(kind));
    }
    assert_eq!(AgentSource::named("Claude"), None);
    assert_eq!(BackgroundWorkKind::named("daemon"), None);
}

mod erased {
    /// The word a value is written as, whatever its type.
    pub trait Word {
        fn word(&self) -> String;
    }

    impl<T: serde::Serialize> Word for T {
        fn word(&self) -> String {
            serde_json::to_value(self)
                .unwrap()
                .as_str()
                .expect("written as a word")
                .to_owned()
        }
    }
}

/// An optional the sender has nothing to say about is left out, as Swift's encoder leaves it
/// out, rather than written as `null`.
#[test]
fn what_was_not_said_is_not_written() {
    let request = written(&HookIngressRequest::new(
        AgentSource::Codex,
        "Stop",
        JsonValue::object([]),
    ));

    assert_eq!(
        keys(&request),
        BTreeSet::from(["schemaVersion", "source", "declaredEvent", "payload"])
    );

    let described = HookIngressRequest {
        description: Some(SessionDescription {
            title: Some("Only a title".to_owned()),
            ..SessionDescription::default()
        }),
        ..HookIngressRequest::new(AgentSource::Codex, "Stop", JsonValue::object([]))
    };
    assert_eq!(
        keys(&written(&described)["description"]),
        BTreeSet::from(["title"])
    );
}

#[test]
fn a_message_is_one_line_and_reads_back_as_the_request_it_was() {
    let request = a_full_request();
    let message = request.to_message().unwrap();

    assert_eq!(message.last(), Some(&b'\n'));
    assert!(!message[..message.len() - 1].contains(&b'\n'));
    assert_eq!(HookIngressRequest::from_message(&message).unwrap(), request);
    assert_eq!(
        HookIngressRequest::from_message(&message[..message.len() - 1]).unwrap(),
        request
    );
}

/// What a newer or an older sender may send: a field this version has never heard of, and an
/// optional written as `null` or not at all.
#[test]
fn reads_a_request_from_a_sender_of_another_version() {
    let request = HookIngressRequest::from_message(
        br#"{"schemaVersion": 1, "source": "claude", "declaredEvent": "Stop", "payload": {},
             "clientKind": null, "description": {"title": null}, "inputByteCount": 326, "somethingNew": [1, 2]}"#,
    )
    .unwrap();

    assert_eq!(
        request,
        HookIngressRequest {
            description: Some(SessionDescription::default()),
            ..HookIngressRequest::new(AgentSource::Claude, "Stop", JsonValue::object([]))
        }
    );
    assert!(request.description.unwrap().is_empty());
}

/// Refused whole, as the Swift decoder refuses it: a request is not read around the part of it
/// that makes no sense.
#[test]
fn refuses_a_request_it_cannot_read_in_full() {
    for (what, message) in [
        (
            "a source it does not know",
            r#"{"schemaVersion":1,"source":"gemini","declaredEvent":"Stop","payload":{}}"#,
        ),
        (
            "a client kind it does not know",
            r#"{"schemaVersion":1,"source":"claude","declaredEvent":"Stop","payload":{},"clientKind":"browser"}"#,
        ),
        (
            "a kind of background work it does not know",
            r#"{"schemaVersion":1,"source":"claude","declaredEvent":"Stop","payload":{},"backgroundWork":["dream"]}"#,
        ),
        (
            "no payload",
            r#"{"schemaVersion":1,"source":"claude","declaredEvent":"Stop"}"#,
        ),
        (
            "no schema version",
            r#"{"source":"claude","declaredEvent":"Stop","payload":{}}"#,
        ),
        (
            "a process number that is not one",
            r#"{"schemaVersion":1,"source":"claude","declaredEvent":"Stop","payload":{},"agentProcessID":"42"}"#,
        ),
        ("not JSON", "Stop"),
        ("nothing", ""),
    ] {
        assert!(
            HookIngressRequest::from_message(message.as_bytes()).is_err(),
            "read a request with {what}"
        );
    }
}

#[test]
fn the_reveal_request_is_recognised_and_nothing_else_is_taken_for_it() {
    let reveal = control::reveal_existing_instance_request();

    assert!(control::is_reveal_existing_instance(&reveal));
    assert!(control::is_reveal_existing_instance(
        &HookIngressRequest::from_message(&reveal.to_message().unwrap()).unwrap()
    ));
    assert!(!control::is_reveal_existing_instance(&HookIngressRequest {
        agent_process_id: Some(1),
        ..reveal.clone()
    }));
    assert!(!control::is_reveal_existing_instance(&HookIngressRequest {
        source: AgentSource::Claude,
        ..reveal.clone()
    }));
    assert!(!control::is_reveal_existing_instance(&HookIngressRequest {
        payload: JsonValue::object([("session_id", JsonValue::string("x"))]),
        ..reveal.clone()
    }));
    assert!(!control::is_reveal_existing_instance(&HookIngressRequest {
        schema_version: 0,
        ..reveal
    }));
}

#[test]
fn a_page_request_names_one_page_of_the_app_and_nothing_else_is_taken_for_it() {
    for page in WatchDestination::ALL {
        let request = control::open_page_request(page);
        let sent = HookIngressRequest::from_message(&request.to_message().unwrap()).unwrap();
        assert_eq!(control::page_to_open(&sent), Some(page));
        assert!(!control::is_reveal_existing_instance(&sent));
    }
    let request = control::open_page_request(WatchDestination::Projects);
    let page = |name: &str| ("page", JsonValue::string(name));
    for other in [
        control::reveal_existing_instance_request(),
        HookIngressRequest {
            agent_process_id: Some(1),
            ..request.clone()
        },
        HookIngressRequest {
            source: AgentSource::Claude,
            ..request.clone()
        },
        HookIngressRequest {
            schema_version: 0,
            ..request.clone()
        },
        HookIngressRequest {
            payload: JsonValue::object([page("elsewhere")]),
            ..request.clone()
        },
        HookIngressRequest {
            payload: JsonValue::object([page("projects"), ("more", JsonValue::string("x"))]),
            ..request
        },
    ] {
        assert_eq!(control::page_to_open(&other), None);
    }
}

/// An installation older than the status line's removal still sends it. The request itself
/// reads; what refuses it is the redaction, which knows no such event.
#[test]
fn a_status_line_request_from_an_older_sender_reads_and_is_then_refused() {
    let request = HookIngressRequest::from_message(
        br#"{"schemaVersion":1,"source":"claude","declaredEvent":"StatusLine","payload":{"session_id":"id_session","context_total_input_tokens":85000,"context_used_percentage":42.5}}"#,
    )
    .unwrap();

    assert_eq!(
        redact(&request.declared_event, &request.payload),
        Err(HookCaptureError::UnsupportedDeclaredEvent)
    );
}

/// Every number is the double the Swift app would make of it, so `1` and `1.0` are one value
/// and a payload compares equal on both sides.
#[test]
fn a_number_is_a_double_however_it_was_written() {
    let value: JsonValue =
        serde_json::from_str(r#"{"a": 1, "b": 1.0, "c": 1e0, "d": -0, "e": 9007199254740993}"#)
            .unwrap();
    let fields = value.as_object().unwrap();

    assert_eq!(fields["a"], JsonValue::Number(1.0));
    assert_eq!(fields["a"], fields["b"]);
    assert_eq!(fields["a"], fields["c"]);
    assert_eq!(fields["d"], JsonValue::Number(0.0));
    // Past 2^53 a double has no odd numbers; the app loses the same digit.
    assert_eq!(fields["e"], JsonValue::Number(9_007_199_254_740_992.0));
    assert!(serde_json::from_str::<JsonValue>("1e999").is_err());
}

#[test]
fn a_value_is_written_the_same_way_every_time() {
    let value: JsonValue = serde_json::from_str(
        r#"{"b": [true, null, "x"], "a": {"z": 1.5, "y": 15.0, "x": -3}, "a2": 1e20}"#,
    )
    .unwrap();

    assert_eq!(
        serde_json::to_string(&value).unwrap(),
        r#"{"a":{"x":-3,"y":15,"z":1.5},"a2":1e+20,"b":[true,null,"x"]}"#
    );
    assert_eq!(
        serde_json::from_str::<JsonValue>(&serde_json::to_string(&value).unwrap()).unwrap(),
        value
    );
    assert!(serde_json::to_string(&JsonValue::Number(f64::NAN)).is_err());
}

/// As the Swift decoder reads a payload: a key written twice keeps its first value. Both
/// orders, so that "first" is not "smaller".
#[test]
fn a_key_written_twice_keeps_its_first_value() {
    for (written, kept) in [(r#"{"a": 1, "a": 2}"#, 1.0), (r#"{"a": 2, "a": 1}"#, 2.0)] {
        let value: JsonValue = serde_json::from_str(written).unwrap();

        assert_eq!(value, JsonValue::object([("a", JsonValue::Number(kept))]));
    }
}

/// A request the Swift decoder reads in its own way: a key written twice, an integer written
/// with a fraction or an exponent. Each line of `Fixtures/Wire/readings.jsonl` holds one and
/// the request it reads as, or `null` for one refused, and `WireFixtureTests` holds the Swift
/// decoder to the same file. The lines are written by hand: they say what both sides must do.
#[test]
fn every_request_written_in_an_unusual_way_reads_as_the_swift_app_reads_it() {
    #[derive(serde::Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Reading {
        name: String,
        message: String,
        reads_as: Option<HookIngressRequest>,
    }

    let file = crate::support::fixture("Wire/readings.jsonl");
    let recorded =
        fs::read_to_string(&file).unwrap_or_else(|error| panic!("{}: {error}", file.display()));
    let readings: Vec<Reading> = recorded
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();

    assert_eq!(readings.len(), 40);
    for reading in readings {
        let read = HookIngressRequest::from_message(reading.message.as_bytes());
        match reading.reads_as {
            Some(expected) => assert_eq!(read.ok(), Some(expected), "{}", reading.name),
            None => assert!(read.is_err(), "{} read as {read:?}", reading.name),
        }
    }
}

/// Where this crate cannot read as Swift does. Past 2^53 the Swift decoder reads a whole number
/// written with a fraction exactly (`9007199254740993.0` is 9007199254740993), while this
/// crate has only the double the parser made of it, which may be another number; so it refuses
/// one. Only `schemaVersion` can hold such a number, and no version that large exists: the
/// request is refused there either way.
#[test]
fn a_whole_number_past_two_to_the_fifty_third_written_with_a_fraction_is_refused() {
    for written in [
        "9007199254740992.0",
        "9007199254740993.0",
        "-9007199254740993.0",
    ] {
        let message = format!(
            r#"{{"schemaVersion":{written},"source":"claude","declaredEvent":"Stop","payload":{{}}}}"#
        );

        assert!(
            HookIngressRequest::from_message(message.as_bytes()).is_err(),
            "read {written}"
        );
    }
}

/// The messages this crate writes, kept as a file so that the other side of the socket can be
/// tested against them: a Swift test decodes each line as `HookIngressRequest` and must get a
/// request equal to the one built here — equal as values, since the two encoders do not write
/// the same bytes. That test is `WireFixtureTests` in `Tests/AgentWatchCoreTests`.
///
/// `AGENT_WATCH_RECORD_FIXTURES=wire cargo test --test all wire::` writes the file anew after a
/// deliberate change.
#[test]
fn the_messages_written_are_the_ones_recorded_for_the_swift_side() {
    let background = HookIngressRequest {
        agent_process_id: Some(77),
        client_kind: Some(SessionClientKind::Background),
        ..HookIngressRequest::new(
            AgentSource::Claude,
            "SessionStart",
            redact(
                "SessionStart",
                &JsonValue::object([
                    (
                        "session_id",
                        JsonValue::string("b95a16c1-8449-41f9-8487-5b3e0ad5e052"),
                    ),
                    (
                        "forked_from_session_id",
                        JsonValue::string("ab007d7a-9ae2-4888-8b57-2920b3cc1bb9"),
                    ),
                    ("source", JsonValue::string("fork")),
                    ("hook_event_name", JsonValue::string("SessionStart")),
                ]),
            )
            .unwrap()
            .payload,
        )
    };
    let stop = HookIngressRequest {
        client_kind: Some(SessionClientKind::Desktop),
        background_work: Some(vec![
            BackgroundWorkKind::Shell,
            BackgroundWorkKind::Subagent,
            BackgroundWorkKind::Monitor,
            BackgroundWorkKind::Workflow,
            BackgroundWorkKind::Other,
        ]),
        ..HookIngressRequest::new(
            AgentSource::Codex,
            "Stop",
            redact(
                "Stop",
                &serde_json::from_str::<JsonValue>(
                    r#"{"session_id": "019a0faa-5ddc-7903-814b-81816ff7adb8", "turn_id": "turn-7", "stop_hook_active": false,
                        "last_assistant_message": "done", "hook_event_name": "Stop", "permission_mode": "workspace-write",
                        "duration_ms": 2026, "model": "something"}"#,
                )
                .unwrap(),
            )
            .unwrap()
            .payload,
        )
    };
    let headless = HookIngressRequest {
        client_kind: Some(SessionClientKind::Headless),
        ..HookIngressRequest::new(
            AgentSource::Claude,
            "UserPromptSubmit",
            JsonValue::object([]),
        )
    };
    let requests = [
        a_full_request(),
        background,
        stop,
        headless,
        control::reveal_existing_instance_request(),
    ];

    let written: Vec<u8> = requests
        .iter()
        .flat_map(|request| request.to_message().unwrap())
        .collect();
    let file = crate::support::fixture("Wire/requests.jsonl");
    if crate::support::records("wire") {
        fs::write(&file, &written).unwrap();
    }

    // Compared line by line: a Windows checkout may hand the file back with its own line
    // endings, and a message is a line whatever ends it.
    let written = String::from_utf8(written).unwrap();
    let recorded =
        fs::read_to_string(&file).unwrap_or_else(|error| panic!("{}: {error}", file.display()));
    assert_eq!(
        written.lines().collect::<Vec<_>>(),
        recorded.lines().collect::<Vec<_>>()
    );
}

/// A request is read by one rule however it is reached: alone off the channel, or inside
/// whatever else holds one.
#[test]
fn a_request_inside_something_else_is_read_by_the_same_rule() {
    let twice = r#"{"schemaVersion":1,"schemaVersion":2,"source":"claude","source":"codex","declaredEvent":"Stop","payload":{}}"#;

    let alone = HookIngressRequest::from_message(twice.as_bytes()).unwrap();
    let listed: Vec<HookIngressRequest> = serde_json::from_str(&format!("[{twice}]")).unwrap();

    assert_eq!(alone.source, AgentSource::Claude);
    assert_eq!(alone.schema_version, 1);
    assert_eq!(listed, [alone]);
}
