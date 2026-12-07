//! Which remembered Codex questions are still open after a restart, read from the end of the
//! transcript.
//!
//! The recovery half of two `TranscriptWatcherTests` cases on the Swift side, under their names,
//! and the rules they leave open; which case has no pair there is listed in
//! `docs/rust-core-reads.md`. The file is bytes in memory, read through the same function the
//! app hands in.

use std::collections::BTreeSet;

use agent_watch_core::codex_recovery::{BLOCK_BYTE_COUNT, RecoveryError, read};
use agent_watch_core::label_for_raw_identifier;
use agent_watch_core::transcript_reader::MAXIMUM_INCREMENT_BYTE_COUNT;
use serde_json::json;

const OPENING: &str = r#"{"type":"session_meta","timestamp":"2026-09-05T00:00:00.000Z","payload":{"session_id":"s","thread_source":"subagent","agent_nickname":"Darwin","git":{"branch":"survey-foundation"}}}"#;

fn label(call: &str, index: u32) -> String {
    label_for_raw_identifier(&format!("request_user_input_async:{call}:{index}"))
}

fn asked(call: &str) -> String {
    json!({"type": "event_msg", "payload": {"type": "item_completed", "item": {
        "type": "AgentMessage", "id": call, "delivery": "async",
        "questions": [{"title": "First"}, {"title": "Second"}],
    }}})
    .to_string()
}

fn reply(call: &str, index: u32) -> String {
    let id = json!(["request_user_input_async", call, index]).to_string();
    let answers = json!([{"questionItemId": id, "answer": "ok"}]).to_string();
    let text = format!(
        "<send_user_message_question_reply>\n{answers}\n</send_user_message_question_reply>\n"
    );
    json!({"type": "event_msg", "payload": {"type": "item_completed", "item": {
        "type": "UserMessage", "id": "item_reply", "content": [{"type": "text", "text": text}],
    }}})
    .to_string()
}

const TEXT: &str = r#"{"type":"event_msg","payload":{"type":"item_completed","item":{"type":"UserMessage","id":"item_reply","content":[{"type":"text","text":"Continue."}]}}}"#;

/// One record of `count` bytes the reader ignores, its newline included.
fn padding(count: usize) -> String {
    let frame = r#"{"type":"padding","body":""}"#.len() + 1;
    format!(
        r#"{{"type":"padding","body":"{}"}}"#,
        "x".repeat(count - frame)
    )
}

fn file(lines: &[String]) -> Vec<u8> {
    lines
        .iter()
        .flat_map(|line| format!("{line}\n").into_bytes())
        .collect()
}

fn set(ids: &[&str]) -> BTreeSet<String> {
    ids.iter().map(|&id| id.to_owned()).collect()
}

/// The file's bytes as the app reads them, and every read asked for.
struct Reads<'a> {
    file: &'a [u8],
    asked: Vec<(u64, usize)>,
}

impl<'a> Reads<'a> {
    fn of(file: &'a [u8]) -> Self {
        Self {
            file,
            asked: Vec::new(),
        }
    }

    fn bytes(&mut self, start: u64, count: usize) -> Result<Vec<u8>, String> {
        self.asked.push((start, count));
        let start = usize::try_from(start).map_err(|error| error.to_string())?;
        self.file
            .get(start..start + count)
            .map(<[u8]>::to_vec)
            .ok_or_else(|| "past the end".to_owned())
    }
}

fn length(file: &[u8]) -> u64 {
    u64::try_from(file.len()).expect("a test file fits")
}

#[test]
fn restart_recovers_questions_beyond_the_tail_and_resumes_at_the_last_complete_line() {
    let first = label("call_saved", 0);
    let second = label("call_saved", 1);
    let mut bytes = file(&[
        OPENING.to_owned(),
        asked("call_saved"),
        reply("call_saved", 1),
        padding(330_000),
    ]);
    let complete = length(&bytes);
    bytes.extend(reply("call_saved", 0).bytes().take(15));
    let mut reads = Reads::of(&bytes);

    let recovered = read(
        length(&bytes),
        &set(&[&first, &second, "absent"]),
        |start, count| reads.bytes(start, count),
    )
    .expect("a file read whole");

    assert_eq!(recovered.open, set(&[&first]));
    assert_eq!(
        recovered.offset, complete,
        "the line still being written is left for the first live read"
    );
}

#[test]
fn restart_keeps_only_questions_asked_after_an_ordinary_text_message() {
    let cleared = label("call_old", 0);
    let pending = label("call_new", 0);
    let bytes = file(&[
        OPENING.to_owned(),
        asked("call_old"),
        TEXT.to_owned(),
        asked("call_new"),
    ]);
    let mut reads = Reads::of(&bytes);

    let recovered = read(
        length(&bytes),
        &set(&[&cleared, &pending]),
        |start, count| reads.bytes(start, count),
    )
    .expect("a file read whole");

    assert_eq!(recovered.open, set(&[&pending]));
    assert_eq!(recovered.offset, length(&bytes));
}

/// A reply newer than its question closes it, though the question is read last.
#[test]
fn the_newest_record_decides_a_question() {
    let answered = label("call_saved", 1);
    let open = label("call_saved", 0);
    let bytes = file(&[asked("call_saved"), reply("call_saved", 1)]);
    let mut reads = Reads::of(&bytes);

    let recovered = read(length(&bytes), &set(&[&answered, &open]), |start, count| {
        reads.bytes(start, count)
    })
    .expect("a file read whole");

    assert_eq!(recovered.open, set(&[&open]));
}

/// With nothing to recover only the offset is found: one block from the end.
#[test]
fn no_question_reads_only_where_the_live_read_starts() {
    let bytes = file(&[asked("call_saved"), padding(BLOCK_BYTE_COUNT * 2)]);
    let mut reads = Reads::of(&bytes);

    let recovered = read(length(&bytes), &BTreeSet::new(), |start, count| {
        reads.bytes(start, count)
    })
    .expect("a file read whole");

    assert_eq!(recovered.open, BTreeSet::new());
    assert_eq!(recovered.offset, length(&bytes));
    let block = u64::try_from(BLOCK_BYTE_COUNT).expect("a block fits");
    assert_eq!(reads.asked, [(length(&bytes) - block, BLOCK_BYTE_COUNT)]);
}

/// A file without one complete line leaves everything to the live read, and has nothing to
/// recover from.
#[test]
fn a_file_without_a_complete_line_starts_the_live_read_at_its_beginning() {
    let question = label("call_saved", 0);
    let mut bytes = asked("call_saved").into_bytes();
    bytes.extend(padding(BLOCK_BYTE_COUNT).bytes());
    let mut reads = Reads::of(&bytes);

    let recovered = read(length(&bytes), &set(&[&question]), |start, count| {
        reads.bytes(start, count)
    })
    .expect("a file read whole");

    assert_eq!(recovered.open, BTreeSet::new());
    assert_eq!(recovered.offset, 0);
    assert_eq!(reads.asked.len(), 2, "two blocks back to the beginning");
}

/// A block that starts inside a record reads from the line after it; the record is read whole
/// with the next block.
#[test]
fn a_block_that_starts_inside_a_record_reads_from_its_next_line() {
    let question = label("call_saved", 0);
    let bytes = file(&[asked("call_saved"), padding(BLOCK_BYTE_COUNT - 50)]);
    let mut reads = Reads::of(&bytes);

    let recovered = read(length(&bytes), &set(&[&question]), |start, count| {
        reads.bytes(start, count)
    })
    .expect("a file read whole");

    assert_eq!(recovered.open, set(&[&question]));
}

/// A record longer than a block is read by doubling the block until it holds the record whole;
/// the next block is an ordinary one again.
#[test]
fn a_long_record_doubles_the_block_until_it_fits() {
    let question = label("call_saved", 0);
    let bytes = file(&[
        asked("call_saved"),
        padding(BLOCK_BYTE_COUNT * 2),
        padding(BLOCK_BYTE_COUNT * 3),
    ]);
    let mut reads = Reads::of(&bytes);

    let recovered = read(length(&bytes), &set(&[&question]), |start, count| {
        reads.bytes(start, count)
    })
    .expect("a file read whole");

    assert_eq!(recovered.open, set(&[&question]));
    let counts: Vec<usize> = reads.asked.iter().map(|&(_, count)| count).collect();
    assert_eq!(
        counts.get(1..5),
        Some(
            [
                BLOCK_BYTE_COUNT,
                BLOCK_BYTE_COUNT * 2,
                BLOCK_BYTE_COUNT * 4,
                BLOCK_BYTE_COUNT,
            ]
            .as_slice()
        ),
        "the block grows for the long record and falls back once it is read"
    );
}

/// A record past the live reader's limit might hold a reply: the question before it is not
/// taken as open.
#[test]
fn a_record_past_the_reader_limit_ends_the_recovery() {
    let question = label("call_saved", 0);
    let bytes = file(&[
        asked("call_saved"),
        padding(MAXIMUM_INCREMENT_BYTE_COUNT + BLOCK_BYTE_COUNT),
    ]);
    let mut reads = Reads::of(&bytes);

    let recovered = read(length(&bytes), &set(&[&question]), |start, count| {
        reads.bytes(start, count)
    })
    .expect("a file read whole");

    assert_eq!(recovered.open, BTreeSet::new());
    assert_eq!(
        reads.asked.last().map(|&(_, count)| count),
        Some(MAXIMUM_INCREMENT_BYTE_COUNT + 1),
        "the last block is one byte past the limit"
    );
}

/// A block that reaches the beginning of the file but is one byte past the reader's limit is
/// read from its first newline, never handed to the reader whole.
#[test]
fn a_block_from_the_beginning_past_the_reader_limit_is_read_after_its_first_line() {
    let mut bytes = vec![b'\n'];
    bytes.extend(file(&[padding(MAXIMUM_INCREMENT_BYTE_COUNT)]));
    assert_eq!(bytes.len(), MAXIMUM_INCREMENT_BYTE_COUNT + 1);
    let mut reads = Reads::of(&bytes);

    let recovered = read(length(&bytes), &set(&["a"]), |start, count| {
        reads.bytes(start, count)
    });

    assert_eq!(recovered.map(|found| found.open), Ok(BTreeSet::new()));
    assert_eq!(
        reads.asked.get(6),
        Some(&(0, MAXIMUM_INCREMENT_BYTE_COUNT + 1)),
        "the whole file in one block"
    );
}

#[test]
fn a_short_read_fails() {
    let bytes = file(&[asked("call_saved")]);

    let recovered = read(length(&bytes), &set(&["a"]), |_, count| {
        Ok::<_, String>(vec![b'\n'; count - 1])
    });

    assert_eq!(
        recovered,
        Err(RecoveryError::ShortRead {
            expected: bytes.len(),
            actual: bytes.len() - 1,
        })
    );
}

#[test]
fn a_failed_read_is_passed_on() {
    let recovered = read(10, &set(&["a"]), |_, _| Err::<Vec<u8>, _>("gone"));

    assert_eq!(recovered, Err(RecoveryError::Read("gone")));
}
