//! Facts and signals read out of the bytes of a transcript.
//!
//! The cases of `TranscriptReaderTests` on the Swift side, under the same names. After them
//! come nine the Swift side does not have, each for a rule no case there tells apart, and the
//! lines of `Fixtures/Transcript/lines.jsonl`, which both sides date alike.
//!
//! The record shapes here are copied from real transcripts, reduced to the fields the reader
//! looks at. Inventing them would prove only that the reader agrees with the test's author.

mod support;

use agent_watch_core::transcript_reader::{self, MAXIMUM_INCREMENT_BYTE_COUNT};
use agent_watch_core::{
    ActivityKind, AgentSource, Moment, SessionThreadKind, TranscriptFact, TranscriptIncrement,
    TranscriptReadError, TranscriptSignals, label_for_raw_identifier,
};
use serde_json::{Value, json};
use std::fs;
use support::moment;

const RAW_TOOL_USE_ID: &str = "toolu_01CePmLevgH5XrWyBCgawVe9";
/// The `srvtoolu_` prefix is the whole reason advisor is here: it marks a tool that runs on
/// Anthropic's side rather than in the client, so no hook fires for it.
const RAW_ADVISOR_ID: &str = "srvtoolu_01JUmUTCNnZSEzFXFAkQQASJ";

/// When every read here happens: the date of a record that carries none of its own.
fn now() -> Moment {
    moment(100_000)
}

/// What the reader makes of `lines`, each one ended by a newline, in a transcript of `source`.
fn read(lines: &[&str], source: AgentSource) -> TranscriptIncrement {
    let text = lines.join("\n") + "\n";
    transcript_reader::read(text.as_bytes(), source, now())
        .expect("an increment far below the largest one read")
}

/// The same for a Claude transcript, which is what most cases here read.
fn read_claude(lines: &[&str]) -> TranscriptIncrement {
    read(lines, AgentSource::Claude)
}

/// The activity a fact ends, for tests that care which one rather than which case.
fn ended_activity_id(fact: &TranscriptFact) -> Option<&str> {
    match fact {
        TranscriptFact::CallReturned { activity_id, .. }
        | TranscriptFact::CallFailed { activity_id, .. }
        | TranscriptFact::WorkEnded { activity_id, .. } => Some(activity_id),
        TranscriptFact::CallStarted { .. }
        | TranscriptFact::TurnInterrupted { .. }
        | TranscriptFact::TurnRateLimited { .. }
        | TranscriptFact::TurnFailed { .. }
        | TranscriptFact::CodexQuestionAsked { .. }
        | TranscriptFact::CodexQuestionAnswered { .. }
        | TranscriptFact::CodexTextSubmitted { .. } => None,
    }
}

/// A tool result with no timestamp and no error: the plainest record that ends a call.
fn plain_tool_result() -> String {
    [
        r#"{"type":"user","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":""#,
        RAW_TOOL_USE_ID,
        r#""}]}}"#,
    ]
    .concat()
}

// MARK: - What the reader is for

/// The ending that `PostToolUse` reports only when the call succeeded. In the case this record
/// was taken from the call was refused, the hook stayed silent, and this line was the only
/// record.
#[test]
fn a_tool_result_ends_the_call() {
    let line = [
        r#"{"type":"user","timestamp":"2026-09-05T02:09:56.557Z","message":{"role":"user","content":"#,
        r#"[{"type":"tool_result","tool_use_id":""#,
        RAW_TOOL_USE_ID,
        r#"","is_error":true}]}}"#,
    ]
    .concat();
    let increment = read_claude(&[&line]);

    assert_eq!(
        increment.facts,
        [TranscriptFact::CallFailed {
            activity_id: label_for_raw_identifier(RAW_TOOL_USE_ID),
            at: Moment::from_unix_nanoseconds(1_788_574_196_557_000_000),
        }]
    );
}

/// The only observation anywhere of a background command's real end. `status` is read as
/// nothing more than "it is over": `killed` and `completed` both end the work.
#[test]
fn a_task_notification_ends_work_that_outlived_its_call() {
    let line = [
        r#"{"type":"user","promptSource":"system","origin":{"kind":"task-notification"},"#,
        r#""timestamp":"2026-09-05T02:09:56Z","message":{"role":"user","content":"#,
        r#""<task-notification>\n<task-id>b9qwjr452</task-id>\n"#,
        "<tool-use-id>",
        RAW_TOOL_USE_ID,
        r#"</tool-use-id>\n<status>killed</status>\n</task-notification>"}}"#,
    ]
    .concat();
    let increment = read_claude(&[&line]);

    assert_eq!(
        increment.facts,
        [RAW_TOOL_USE_ID, "b9qwjr452"].map(|raw| TranscriptFact::WorkEnded {
            activity_id: label_for_raw_identifier(raw),
            at: moment(1_788_574_196),
        })
    );
}

// MARK: - Advisor

/// The start of an advisor call, and the one fact this reader produces that opens an activity
/// rather than closing one. Nothing else has to: everything the widget shows as running was
/// announced by a hook first.
#[test]
fn an_advisor_call_starts_an_activity_no_hook_announced() {
    let line = [
        r#"{"type":"assistant","timestamp":"2026-09-03T23:22:49.253Z","message":{"role":"assistant","#,
        r#""content":[{"type":"server_tool_use","id":""#,
        RAW_ADVISOR_ID,
        r#"","name":"advisor","input":{}}]}}"#,
    ]
    .concat();
    let increment = read_claude(&[&line]);

    assert_eq!(
        increment.facts,
        [TranscriptFact::CallStarted {
            activity_id: label_for_raw_identifier(RAW_ADVISOR_ID),
            kind: ActivityKind::Advisor,
            at: Moment::from_unix_nanoseconds(1_788_477_769_253_000_000),
        }]
    );
}

/// `advisor` is not the only tool that runs on Anthropic's side — a web search is written the
/// same way. Counting those as advisor would put a lamp on work the widget has nothing to say
/// about, and would name it wrongly besides.
#[test]
fn another_server_tool_is_not_an_advisor_call() {
    let increment = read_claude(&[concat!(
        r#"{"type":"assistant","timestamp":"2026-09-03T23:22:49.253Z","message":{"role":"assistant","#,
        r#""content":[{"type":"server_tool_use","id":"srvtoolu_websearch","name":"web_search","input":{}}]}}"#,
    )]);

    assert_eq!(increment.facts, []);
}

/// The end of an advisor call. Its record sits in `message.content` beside the `tool_result`
/// above and names the call the same way, so this reader is the only place that can ever see
/// it.
#[test]
fn an_advisor_result_ends_the_call() {
    let line = [
        r#"{"type":"assistant","timestamp":"2026-09-03T23:24:17.096Z","message":{"role":"assistant","#,
        r#""content":[{"type":"advisor_tool_result","tool_use_id":""#,
        RAW_ADVISOR_ID,
        r#"","content":{}}]}}"#,
    ]
    .concat();
    let increment = read_claude(&[&line]);

    assert_eq!(
        increment.facts,
        [TranscriptFact::CallReturned {
            activity_id: label_for_raw_identifier(RAW_ADVISOR_ID),
            at: Moment::from_unix_nanoseconds(1_788_477_857_096_000_000),
        }]
    );
}

/// Checked with a control: an interrupted turn delivers no hook at all, while the same session
/// delivered `Stop` twice for turns that ended normally.
#[test]
fn the_interruption_marker_ends_the_turn() {
    let increment = read_claude(&[
        concat!(
            r#"{"type":"user","interruptedMessageId":"message-1","timestamp":"2026-09-05T02:05:53Z","message":{"role":"user","content":"#,
            r#"[{"type":"text","text":"[Request interrupted by user]"}]}}"#,
        ),
        concat!(
            r#"{"type":"user","interruptedMessageId":"message-2","timestamp":"2026-09-05T02:05:53Z","message":{"role":"user","content":"#,
            r#"[{"type":"text","text":"[Request interrupted by user for tool use]"}]}}"#,
        ),
    ]);

    assert_eq!(
        increment.facts.len(),
        2,
        "both wordings mean the turn is over"
    );
    assert_eq!(
        increment.facts.first(),
        Some(&TranscriptFact::TurnInterrupted {
            at: moment(1_788_573_953),
        })
    );
}

/// Codex pairs a call with its output by `call_id`, in two shapes. Seen in a live rollout
/// file: 11 calls and 11 outputs, 3 and 3.
#[test]
fn codex_outputs_end_their_calls() {
    let increment = read(
        &[
            concat!(
                r#"{"type":"response_item","timestamp":"2026-09-05T02:09:56Z","#,
                r#""payload":{"type":"custom_tool_call_output","call_id":"call_abc"}}"#,
            ),
            concat!(
                r#"{"type":"response_item","timestamp":"2026-09-05T02:09:57Z","#,
                r#""payload":{"type":"function_call_output","call_id":"call_def"}}"#,
            ),
            concat!(
                r#"{"type":"response_item","timestamp":"2026-09-05T02:09:58Z","#,
                r#""payload":{"type":"custom_tool_call","call_id":"call_ghi"}}"#,
            ),
        ],
        AgentSource::Codex,
    );

    assert_eq!(
        increment
            .facts
            .iter()
            .map(ended_activity_id)
            .collect::<Vec<_>>(),
        [
            Some(label_for_raw_identifier("call_abc").as_str()),
            Some(label_for_raw_identifier("call_def").as_str()),
        ],
        "a call opening is the hook's job; only its output ends anything here"
    );
}

/// A Codex shell command is not a tool call: it is an item inside `item_completed` with its
/// own identifier. Compared with the app's event log, the `call_id` rule alone matched none of
/// 56 shell calls, which is what sent me looking for this record.
#[test]
fn a_codex_shell_command_ends_through_its_completed_item() {
    let increment = read(
        &[
            r#"{"type":"event_msg","timestamp":"2026-09-05T02:09:56Z","payload":{"type":"item_completed",                "item":{"type":"CommandExecution","id":"item_abc","client_id":"c"}}}"#,
        ],
        AgentSource::Codex,
    );

    assert_eq!(
        increment.facts,
        [TranscriptFact::CallReturned {
            activity_id: label_for_raw_identifier("item_abc"),
            at: moment(1_788_574_196),
        }]
    );
}

#[test]
fn codex_questions_are_addressed_by_index_including_free_form_questions() {
    let asked = completed_codex_item(&json!({
        "type": "AgentMessage", "id": "call_fixture", "phase": "final_answer", "delivery": "async",
        "content": [{"type": "Text", "text": "This text need not contain a question."}],
        "questions": [
            {"title": "First", "options": ["One", "Two"]},
            {"title": "Second", "options": null},
        ],
    }));
    let first = label_for_raw_identifier("request_user_input_async:call_fixture:0");
    let second = label_for_raw_identifier("request_user_input_async:call_fixture:1");
    assert_eq!(
        read(&[&asked], AgentSource::Codex).facts,
        [
            TranscriptFact::CodexQuestionAsked {
                activity_id: first.clone(),
                at: now(),
            },
            TranscriptFact::CodexQuestionAsked {
                activity_id: second.clone(),
                at: now(),
            },
        ]
    );

    let reply = codex_reply(&[
        json!({"questionItemId": r#"["request_user_input_async","call_fixture",1]"#, "question": "Second", "answer": "A"}),
        json!({"questionItemId": r#"["request_user_input_async","call_fixture",0]"#, "question": "First", "answer": "B"}),
    ]);
    let answered = completed_codex_item(&json!({
        "type": "UserMessage", "id": "item_reply", "client_id": "client",
        "content": [{"type": "text", "text": reply, "text_elements": []}],
    }));
    assert_eq!(
        read(&[&answered], AgentSource::Codex).facts,
        [
            TranscriptFact::CodexQuestionAnswered {
                activity_id: second,
                at: now(),
            },
            TranscriptFact::CodexQuestionAnswered {
                activity_id: first,
                at: now(),
            },
        ]
    );
}

#[test]
fn only_each_answered_index_is_returned_once_even_with_malformed_neighbours() {
    let invalid = [
        r#"["request_user_input","call_fixture",0]"#,
        r#"["request_user_input_async","",0]"#,
        r#"["request_user_input_async","call_",0]"#,
        r#"["request_user_input_async","call_fixture",-1]"#,
        r#"["request_user_input_async","call_fixture",true]"#,
        r#"["request_user_input_async","call_fixture",0.5]"#,
        r#"["request_user_input_async","call_fixture","0"]"#,
        r#"["request_user_input_async","call_fixture"]"#,
        r#"["request_user_input_async","call_fixture",0,1]"#,
        "bad JSON",
    ];
    let valid = json!({"questionItemId": r#"["request_user_input_async","call_fixture",2]"#, "answer": "A"});
    let mut entries: Vec<Value> = invalid
        .iter()
        .map(|reference| json!({"questionItemId": reference, "answer": "ignored"}))
        .collect();
    entries.push(json!({"questionItemId": r#"["request_user_input_async","call_fixture",1]"#}));
    entries.extend([valid.clone(), valid]);
    let envelope = codex_reply(&entries);
    let reply = completed_codex_item(&json!({
        "type": "UserMessage", "id": "item_reply", "content": [{"type": "text", "text": envelope}],
    }));
    let third = label_for_raw_identifier("request_user_input_async:call_fixture:2");
    assert_eq!(
        read(&[&reply], AgentSource::Codex).facts,
        [TranscriptFact::CodexQuestionAnswered {
            activity_id: third,
            at: now(),
        }]
    );
}

#[test]
fn only_user_text_can_reset_the_question_beacon_without_an_exact_answer() {
    let envelope = codex_reply(&[
        json!({"questionItemId": r#"["request_user_input_async","call_fixture",0]"#, "answer": "A"}),
    ]);
    let content = vec![json!({"type": "text", "text": envelope})];
    let questions = json!([{"title": "Answer this?"}]);
    let non_replies = [
        json!({"type": "AgentMessage", "id": "call_fixture", "delivery": "async", "content": content}),
        json!({"type": "AgentMessage", "id": "call_fixture", "questions": questions, "content": content}),
        json!({"type": "AgentMessage", "id": "call_fixture", "delivery": "async", "questions": [], "content": content}),
        json!({"type": "UserMessage", "id": "item_empty", "content": [{"type": "text", "text": " \n"}]}),
        json!({"type": "UserMessage", "id": "item_image", "content": [{"type": "image", "url": "example"}]}),
    ];
    for item in &non_replies {
        let id = item["id"].as_str().expect("an item with an identifier");
        assert_eq!(
            read(&[&completed_codex_item(item)], AgentSource::Codex).facts,
            [TranscriptFact::CallReturned {
                activity_id: label_for_raw_identifier(id),
                at: now(),
            }]
        );
    }
    let mut quoted = content.clone();
    quoted.push(json!({"type": "text", "text": "quoted above"}));
    let text_items = [
        json!({
            "type": "UserMessage", "id": "item_reply", "client_id": "client",
            "content": [{"type": "text", "text": "Continue. ".repeat(10)}],
        }),
        json!({
            "type": "UserMessage", "id": "item_reply",
            "content": [{"type": "text", "text": format!("Example:\n{envelope}")}],
        }),
        json!({
            "type": "UserMessage", "id": "item_reply",
            "content": [{"type": "text", "text": format!("    {envelope}")}],
        }),
        json!({
            "type": "UserMessage", "id": "item_reply",
            "content": quoted,
        }),
    ];
    for item in &text_items {
        assert_eq!(
            read(&[&completed_codex_item(item)], AgentSource::Codex).facts,
            [TranscriptFact::CodexTextSubmitted { at: now() }]
        );
    }
    let ack = r#"{"type":"response_item","payload":{"type":"function_call_output","call_id":"call_fixture","output":"Questions submitted"}}"#;
    assert_eq!(
        read(&[ack], AgentSource::Codex).facts,
        [TranscriptFact::CallReturned {
            activity_id: label_for_raw_identifier("call_fixture"),
            at: now(),
        }]
    );
}

/// The line Codex writes when `item` is completed, with no timestamp of its own.
fn completed_codex_item(item: &Value) -> String {
    json!({"type": "event_msg", "payload": {"type": "item_completed", "item": item}}).to_string()
}

/// The message Codex writes for a person's answers: `entries` as JSON between the two tags.
fn codex_reply(entries: &[Value]) -> String {
    let json = serde_json::to_string(entries).expect("entries that are JSON already");
    format!("<send_user_message_question_reply>\n{json}\n</send_user_message_question_reply>\n")
}

// MARK: - Reading a file that is being written

#[test]
fn a_half_written_last_line_is_left_for_the_next_read() {
    let complete = plain_tool_result() + "\n";
    let fragment = r#"{"type":"user","mess"#;
    let data = [complete.as_str(), fragment].concat();

    let increment = transcript_reader::read(data.as_bytes(), AgentSource::Claude, now())
        .expect("an increment far below the largest one read");

    assert_eq!(increment.facts.len(), 1);
    assert_eq!(
        increment.consumed_byte_count,
        complete.len(),
        "the fragment is the same line arriving later, not a line to skip"
    );
}

/// The format is undocumented and has changed before. One unfamiliar line must not take the
/// whole session's monitoring down, and it must not be read again forever either.
#[test]
fn an_unreadable_line_is_skipped_but_still_consumed() {
    let increment = read_claude(&["not json at all", &plain_tool_result()]);

    assert_eq!(increment.facts.len(), 1);
    assert!(increment.consumed_byte_count > 0);
}

#[test]
fn an_empty_line_still_moves_the_offset() {
    let increment = transcript_reader::read(b"\n\n\n", AgentSource::Claude, now())
        .expect("an increment far below the largest one read");

    assert_eq!(increment.facts, []);
    assert_eq!(
        increment.consumed_byte_count, 3,
        "or the same bytes are re-read on every tick"
    );
}

/// Normal growth between reads is 25–50 KB. Anything at this scale means the offset is wrong,
/// and parsing megabytes to discover that would block the main thread for nothing.
#[test]
fn an_implausibly_large_increment_is_refused_rather_than_parsed() {
    let data = vec![b'\n'; MAXIMUM_INCREMENT_BYTE_COUNT + 1];

    assert_eq!(
        transcript_reader::read(&data, AgentSource::Claude, now()),
        Err(TranscriptReadError::IncrementTooLarge {
            actual_byte_count: MAXIMUM_INCREMENT_BYTE_COUNT + 1,
        })
    );
}

#[test]
fn a_record_with_no_timestamp_is_dated_by_the_read() {
    let increment = read_claude(&[&plain_tool_result()]);

    let activity_id = increment
        .facts
        .first()
        .and_then(ended_activity_id)
        .expect("a first fact that ends an activity")
        .to_owned();
    assert_eq!(
        increment.facts.first(),
        Some(&TranscriptFact::CallReturned {
            activity_id,
            at: now(),
        })
    );
}

/// Most of a transcript is prompts, command output and file contents. The reader walks past
/// all of it by shape, and this is the check that it keeps doing so.
#[test]
fn records_the_reader_has_no_business_with_produce_nothing() {
    let increment = read_claude(&[
        r#"{"type":"assistant","message":{"role":"assistant","content":[{"type":"text","text":"a long answer"}]}}"#,
        r#"{"type":"ai-title","aiTitle":"Something the model named the session","sessionId":"s"}"#,
        r#"{"type":"file-history-snapshot","messageId":"m"}"#,
        r#"{"type":"system","subtype":"turn_duration","stopReason":""}"#,
    ]);

    assert_eq!(increment.facts, []);
    assert!(increment.consumed_byte_count > 0);
}

// MARK: - What a session says about itself

/// The one signal both agents write, which is what lets it be the same line in either row.
#[test]
fn claude_names_its_model_on_every_assistant_record() {
    let increment = read_claude(&[concat!(
        r#"{"type":"assistant","timestamp":"2026-09-05T02:09:56.557Z","message":{"role":"assistant","#,
        r#""model":"claude-opus-5","content":[{"type":"text","text":"an answer"}]}}"#,
    )]);

    assert_eq!(
        increment.signals.model_name.as_deref(),
        Some("claude-opus-5")
    );
    assert_eq!(
        increment.facts,
        [],
        "naming a model is not something happening"
    );
}

#[test]
fn claude_uses_the_latest_main_thread_input_and_both_cache_counts() {
    let increment = read_claude(&[
        r#"{"type":"assistant","message":{"model":"claude-sonnet-4-6","usage":{"input_tokens":800000}}}"#,
        // Three lines on the Swift side, joined with nothing between them.
        concat!(
            r#"{"type":"assistant","requestedModel":"claude-sonnet-4-6[1m]","isSidechain":false,"#,
            r#""message":{"model":"claude-sonnet-4-6","usage":{"input_tokens":2,"#,
            r#""cache_read_input_tokens":332169,"cache_creation_input_tokens":640,"output_tokens":439}}}"#,
        ),
        r#"{"type":"assistant","isSidechain":true,"message":{"model":"child","usage":{"input_tokens":1}}}"#,
        r#"{"type":"assistant","message":{"model":"<synthetic>","usage":{"input_tokens":0}}}"#,
        r#"{"type":"user","message":{"usage":{"input_tokens":200000}}}"#,
    ]);

    assert_eq!(
        increment.signals.model_name.as_deref(),
        Some("claude-sonnet-4-6")
    );
    assert_eq!(increment.signals.context_input_tokens, Some(332_811));
    assert_eq!(increment.signals.context_window_tokens, None);
}

#[test]
fn claude_accepts_zero_fresh_input_with_cached_tokens() {
    let increment = read_claude(&[
        r#"{"type":"assistant","message":{"usage":{"input_tokens":0,"cache_read_input_tokens":10}}}"#,
    ]);

    assert_eq!(increment.signals.context_input_tokens, Some(10));
}

#[test]
fn claude_rejects_invalid_or_excessive_token_counts() {
    for usage in [
        r#"{"cache_read_input_tokens":100}"#,
        r#"{"input_tokens":true}"#,
        r#"{"input_tokens":-5}"#,
        r#"{"input_tokens":1.5}"#,
        r#"{"input_tokens":1e30}"#,
        r#"{"input_tokens":100,"cache_read_input_tokens":"10"}"#,
        r#"{"input_tokens":100000000,"cache_creation_input_tokens":1}"#,
    ] {
        let line = [r#"{"type":"assistant","message":{"usage":"#, usage, "}}"].concat();
        let increment = read_claude(&[&line]);
        assert_eq!(increment.signals.context_input_tokens, None, "{usage}");
    }
}

#[test]
fn codex_names_its_model_and_effort_on_every_turn() {
    let increment = read(
        &[concat!(
            r#"{"type":"turn_context","timestamp":"2026-09-05T02:09:56.557Z","payload":{"turn_id":"t","#,
            r#""cwd":"/somewhere","model":"gpt-5.6-terra","effort":"high","approval_policy":"never"}}"#,
        )],
        AgentSource::Codex,
    );

    assert_eq!(
        increment.signals.model_name.as_deref(),
        Some("gpt-5.6-terra")
    );
    assert_eq!(increment.signals.reasoning_effort.as_deref(), Some("high"));
}

/// The record carries two counts and only one of them is a context size. `total` sums every
/// turn of the session — seen at 3.6 million against a window of 258 400, which would have
/// been shown as 1398% — while `last` is what the model was actually holding.
#[test]
fn the_context_size_is_the_turns_own_count_and_not_the_running_total() {
    let increment = read(
        &[concat!(
            r#"{"type":"event_msg","timestamp":"2026-09-05T02:09:56.557Z","payload":{"type":"token_count","#,
            r#""info":{"total_token_usage":{"input_tokens":3612721,"total_tokens":3700000},"#,
            r#""last_token_usage":{"input_tokens":124247,"cached_input_tokens":120000},"#,
            r#""model_context_window":258400}}}"#,
        )],
        AgentSource::Codex,
    );

    assert_eq!(increment.signals.context_input_tokens, Some(124_247));
    assert_eq!(increment.signals.context_window_tokens, Some(258_400));
}

/// A transcript is a file on disk that anything can write to, and these numbers reach a row
/// where they decide its width.
#[test]
fn a_count_no_context_could_hold_is_not_a_count() {
    let increment = read(
        &[concat!(
            r#"{"type":"event_msg","payload":{"type":"token_count","info":{"#,
            r#""last_token_usage":{"input_tokens":1e30},"model_context_window":-5}}}"#,
        )],
        AgentSource::Codex,
    );

    assert_eq!(increment.signals.context_input_tokens, None);
    assert_eq!(increment.signals.context_window_tokens, None);
}

/// A count keeps its whole part, and a number below one has none: it is not a context of no
/// tokens, it is not a count.
#[test]
fn a_count_of_less_than_one_token_is_not_a_count() {
    let counts = |input_tokens: &str, window: &str| {
        let line = format!(
            r#"{{"type":"event_msg","payload":{{"type":"token_count","info":{{"last_token_usage":{{"input_tokens":{input_tokens}}},"model_context_window":{window}}}}}}}"#
        );
        let signals = read(&[line.as_str()], AgentSource::Codex).signals;
        (signals.context_input_tokens, signals.context_window_tokens)
    };

    assert_eq!(counts("0.5", "0.999"), (None, None));
    assert_eq!(counts("0", "1e-9"), (None, None));
    assert_eq!(counts("1", "1.999"), (Some(1), Some(1)));
    assert_eq!(counts("124247.8", "258400"), (Some(124_247), Some(258_400)));
}

// MARK: - The opening record

/// Stated once at the top of the file and never repeated, which is why no amount of tailing
/// will ever find it.
#[test]
fn the_opening_record_says_the_branch_and_whose_thread_it_is() {
    let head = opening(concat!(
        r#"{"type":"session_meta","timestamp":"2026-09-03T20:38:04.750Z","payload":{"session_id":"s","#,
        r#""cwd":"/somewhere","thread_source":"subagent","agent_nickname":"Darwin","#,
        r#""git":{"branch":"survey-foundation","commit_hash":"abc"}}}"#,
    ));

    assert_eq!(head.git_branch.as_deref(), Some("survey-foundation"));
    assert_eq!(head.thread_kind, Some(SessionThreadKind::Subagent));
    assert_eq!(head.thread_nickname.as_deref(), Some("Darwin"));
}

#[test]
fn a_persons_own_thread_says_so_and_a_review_thread_says_that() {
    assert_eq!(
        opening(r#"{"type":"session_meta","payload":{"thread_source":"user"}}"#).thread_kind,
        Some(SessionThreadKind::User)
    );
    assert_eq!(
        opening(r#"{"type":"session_meta","payload":{"thread_source":"guardian_review"}}"#)
            .thread_kind,
        Some(SessionThreadKind::Review)
    );
}

/// The vocabulary is undocumented and will grow. Rounding an unfamiliar kind to the nearest
/// one this app knows would state something nobody said.
#[test]
fn an_unfamiliar_thread_kind_is_not_guessed_at() {
    assert_eq!(
        opening(r#"{"type":"session_meta","payload":{"thread_source":"something_new"}}"#)
            .thread_kind,
        None
    );
}

/// Claude's branch reaches the app through the hook sender, which reads the same records.
/// Reading it here as well would put two writers on one field.
#[test]
fn a_claude_opening_is_left_to_the_hook_sender() {
    let head = transcript_reader::read_opening(
        br#"{"type":"session_meta","payload":{"git":{"branch":"main"}}}"#,
        AgentSource::Claude,
    );

    assert!(head.is_empty());
}

/// A head that says nothing costs these values and nothing else. The lifecycle facts come from
/// the other end of the file, and they are why the reader exists at all.
#[test]
fn an_opening_with_no_record_of_its_own_is_simply_empty() {
    assert!(opening(r#"{"type":"turn_context","payload":{"model":"gpt-5.6-terra"}}"#).is_empty());
    assert!(transcript_reader::read_opening(&[], AgentSource::Codex).is_empty());
}

/// What the opening of a Codex transcript says when `line` is its first line.
fn opening(line: &str) -> TranscriptSignals {
    transcript_reader::read_opening(format!("{line}\n").as_bytes(), AgentSource::Codex)
}

// MARK: - Rules the Swift cases leave open
//
// Each case below breaks when one rule of the reader is taken out, and no case of
// `TranscriptReaderTests` does. They belong on the Swift side as well.

/// The largest increment is still read. Only one byte more is refused.
#[test]
fn an_increment_of_exactly_the_largest_size_is_read() {
    let mut data = vec![b' '; MAXIMUM_INCREMENT_BYTE_COUNT - 1];
    data.push(b'\n');

    let increment = transcript_reader::read(&data, AgentSource::Claude, now())
        .expect("an increment of the largest size read");

    assert_eq!(increment.consumed_byte_count, MAXIMUM_INCREMENT_BYTE_COUNT);
}

/// The newest record is the latest by its own timestamp, wherever in the increment it stands.
#[test]
fn the_newest_record_is_the_latest_one_and_not_the_last() {
    let increment = read_claude(&[
        r#"{"timestamp":"2026-09-05T02:09:57Z"}"#,
        r#"{"timestamp":"2026-09-05T02:09:56Z"}"#,
        r#"{"type":"user"}"#,
    ]);

    assert_eq!(
        increment.newest_record_at,
        Some(Moment::from_unix_seconds(1_788_574_197))
    );
}

/// A result ends a call only in the record of the side that writes results: a tool's in a
/// person's, the advisor's in the assistant's. The same part in the other side's record is a
/// quotation, and so is an advisor call in a person's.
#[test]
fn a_call_or_a_result_in_the_other_sides_record_is_a_quotation() {
    let quoted_tool_result = [
        r#"{"type":"assistant","message":{"role":"assistant","content":[{"type":"tool_result","tool_use_id":""#,
        RAW_TOOL_USE_ID,
        r#""}]}}"#,
    ]
    .concat();
    let quoted_advisor_result = [
        r#"{"type":"user","message":{"role":"user","content":[{"type":"advisor_tool_result","tool_use_id":""#,
        RAW_ADVISOR_ID,
        r#"","content":{}}]}}"#,
    ]
    .concat();
    let quoted_advisor_call = [
        r#"{"type":"user","message":{"role":"user","content":[{"type":"server_tool_use","id":""#,
        RAW_ADVISOR_ID,
        r#"","name":"advisor","input":{}}]}}"#,
    ]
    .concat();

    for line in [
        &quoted_tool_result,
        &quoted_advisor_result,
        &quoted_advisor_call,
    ] {
        assert_eq!(read_claude(&[line]).facts, [], "{line}");
    }
}

/// A question with an empty title asks nothing, like one with none, and the questions beside
/// it keep their places.
#[test]
fn a_codex_question_with_an_empty_title_asks_nothing() {
    let asked = completed_codex_item(&json!({
        "type": "AgentMessage", "id": "call_fixture", "delivery": "async",
        "questions": [{"title": ""}, {"title": "Second"}, {"options": ["One"]}],
    }));

    assert_eq!(
        read(&[&asked], AgentSource::Codex).facts,
        [TranscriptFact::CodexQuestionAsked {
            activity_id: label_for_raw_identifier("request_user_input_async:call_fixture:1"),
            at: now(),
        }]
    );
}

/// A reply whose answers cannot be read answers nothing. It is still a reply: not text a
/// person typed, and not a call that returned.
#[test]
fn a_codex_reply_that_cannot_be_read_answers_nothing_and_is_not_text() {
    for answers in ["not json", r#"{"questionItemId":"x"}"#, ""] {
        let envelope = format!(
            "<send_user_message_question_reply>\n{answers}\n</send_user_message_question_reply>\n"
        );
        let reply = completed_codex_item(&json!({
            "type": "UserMessage", "id": "item_reply",
            "content": [{"type": "text", "text": envelope}],
        }));

        assert_eq!(read(&[&reply], AgentSource::Codex).facts, [], "{answers:?}");
    }
}

/// Only the first eight records of a file are looked through for the one that opens it.
#[test]
fn an_opening_record_past_the_first_eight_is_not_looked_for() {
    let opening_after = |others: usize| {
        let mut lines = vec![r#"{"type":"turn_context","payload":{}}"#; others];
        lines.push(r#"{"type":"session_meta","payload":{"git":{"branch":"main"}}}"#);
        let head = lines.join("\n") + "\n";
        transcript_reader::read_opening(head.as_bytes(), AgentSource::Codex).git_branch
    };

    assert_eq!(opening_after(7).as_deref(), Some("main"));
    assert_eq!(opening_after(8), None);
}

/// `a_claude_opening_is_left_to_the_hook_sender` hands over a record with no newline after
/// it, as the Swift case does, and a record cut short says nothing in a transcript of either
/// agent. Here the record is whole.
#[test]
fn a_claude_opening_with_a_whole_record_is_still_left_to_the_hook_sender() {
    let head = concat!(
        r#"{"type":"session_meta","payload":{"git":{"branch":"main"}}}"#,
        "\n"
    )
    .as_bytes();

    assert!(transcript_reader::read_opening(head, AgentSource::Claude).is_empty());
    assert_eq!(
        transcript_reader::read_opening(head, AgentSource::Codex)
            .git_branch
            .as_deref(),
        Some("main")
    );
}

/// A context of nothing is not a context, and `null` stands for a count only where the count
/// is one of the cache's.
#[test]
fn claude_rejects_a_context_of_nothing_and_a_null_for_fresh_input() {
    for usage in [
        r#"{"input_tokens":0}"#,
        r#"{"input_tokens":0,"cache_read_input_tokens":0,"cache_creation_input_tokens":null}"#,
        r#"{"input_tokens":null,"cache_read_input_tokens":100}"#,
    ] {
        let line = [r#"{"type":"assistant","message":{"usage":"#, usage, "}}"].concat();
        let increment = read_claude(&[&line]);
        assert_eq!(increment.signals.context_input_tokens, None, "{usage}");
    }
}

/// A name says something and is short: 64 characters at most.
#[test]
fn a_name_is_neither_empty_nor_longer_than_sixty_four_characters() {
    let named = |model: &str| {
        let line = json!({"type": "assistant", "message": {"model": model}}).to_string();
        read_claude(&[&line]).signals.model_name
    };

    assert_eq!(named(&"m".repeat(64)), Some("m".repeat(64)));
    assert_eq!(named(&"m".repeat(65)), None);
    assert_eq!(named(""), None);
}

// MARK: - Lines both readers date alike

/// A line written in an unusual way, and a timestamp above all: the Swift app reads both with
/// the system's own parsers, which forgive far more than either agent writes. Each row of
/// `Fixtures/Transcript/lines.jsonl` holds one line and the moment it is dated by, in
/// milliseconds, or `null` where it carries no timestamp a reader can read. The numbers are
/// what the Swift app answered, so a row this reader gets wrong is a difference between the
/// two and not a slip in the file.
///
/// Only lines the two date alike are there. Where they part — a moment too far from 1970, a
/// value nested deeper than 127 objects — is in this crate's own unit tests.
#[test]
fn every_line_written_in_an_unusual_way_is_dated_as_the_swift_app_dates_it() {
    #[derive(serde::Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Row {
        name: String,
        line: String,
        newest_record_at: Option<i64>,
    }

    let file = support::fixture("Transcript/lines.jsonl");
    let recorded =
        fs::read_to_string(&file).unwrap_or_else(|error| panic!("{}: {error}", file.display()));
    let rows: Vec<Row> = recorded
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();

    assert_eq!(rows.len(), 118);
    for row in rows {
        let data = format!("{}\n", row.line);
        for source in [AgentSource::Claude, AgentSource::Codex] {
            let increment = transcript_reader::read(data.as_bytes(), source, now())
                .expect("an increment far below the largest one read");

            assert_eq!(
                increment.newest_record_at.map(Moment::unix_nanoseconds),
                row.newest_record_at
                    .map(|milliseconds| milliseconds * 1_000_000),
                "{}",
                row.name
            );
            assert_eq!(increment.facts, [], "{}", row.name);
            assert_eq!(increment.consumed_byte_count, data.len(), "{}", row.name);
        }
    }
}

/// A turn the provider refused ends with no hook. The record is the one
/// `Fixtures/Recorded/codex-out-of-credits.jsonl` holds.
#[test]
fn a_codex_turn_that_ends_with_an_error_says_so() {
    let ended = |error: &Value| {
        let line = json!({
            "timestamp": "2026-12-22T20:15:00.470Z",
            "type": "event_msg",
            "payload": { "type": "task_complete", "error": error },
        });
        read(&[&line.to_string()], AgentSource::Codex).facts
    };
    let at = Moment::from_unix_milliseconds(1_797_970_500_470.0).unwrap();
    let limit = json!({ "message": "text", "codex_error_info": "usage_limit_exceeded" });
    assert_eq!(ended(&limit), [TranscriptFact::TurnRateLimited { at }]);
    let other = json!({ "message": "text", "codex_error_info": "server_overloaded" });
    assert_eq!(ended(&other), [TranscriptFact::TurnFailed { at }]);
    let unnamed = json!({ "message": "text" });
    assert_eq!(ended(&unnamed), [TranscriptFact::TurnFailed { at }]);
    assert_eq!(ended(&Value::Null), [], "a turn that ended well has a hook");
}
