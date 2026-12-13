//! Which remembered Codex questions are still open after a restart (`codex_recovery`), for the
//! Swift app (ADR-0032).
//!
//! The read back takes a function that reads the file, and no function crosses the bridge: the
//! app drives the read one block at a time instead (`Recovery`). It starts one, reads the bytes
//! each answer asks for and hands them in with the state the answer gave, until an answer says
//! what was found.

use std::collections::BTreeSet;

use serde::Deserialize;
use serde_json::{Value, json};

use crate::codex_recovery::{Recovery, Step};

/// One rule, under `rule`.
#[derive(Deserialize)]
#[serde(tag = "rule", rename_all = "camelCase")]
pub(crate) enum Rule {
    /// A read back from `end`, the file's length, deciding `questions`.
    Start {
        end: u64,
        questions: BTreeSet<String>,
    },
}

pub(crate) fn answer(rule: Rule) -> Option<Value> {
    match rule {
        Rule::Start { end, questions } => step(&Recovery::new(end, questions)),
    }
}

/// The bytes the last answer asked for, taken by the read back in `state`; `None` when they are
/// not as many as asked for.
pub(crate) fn take(mut state: Recovery, bytes: &[u8]) -> Option<Value> {
    state.take(bytes).ok()?;
    step(&state)
}

/// `{"state": …, "read": {"start", "count"}}` while bytes are needed, `{"done": {"open",
/// "offset"}}` once they are not.
fn step(recovery: &Recovery) -> Option<Value> {
    Some(match recovery.next() {
        Step::Read { start, count } => json!({
            "state": serde_json::to_value(recovery).ok()?,
            "read": { "start": start, "count": count },
        }),
        Step::Done(found) => json!({ "done": { "open": found.open, "offset": found.offset } }),
    })
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use crate::engine_bridge::{query, query_about};

    #[test]
    fn a_read_back_is_driven_to_its_end_block_by_block() {
        let file = b"{\"type\":\"padding\"}\n{\"half";
        let started = query(
            json!({ "op": "codexRecoveryRule",
                "rule": { "rule": "start", "end": file.len(), "questions": ["q"] } })
            .to_string()
            .as_bytes(),
        );
        let mut step: Value = serde_json::from_slice::<Value>(&started.unwrap_or_default())
            .unwrap_or_default()["result"]
            .clone();
        let mut steps = 0;
        while let Some(read) = step.get("read").cloned() {
            steps += 1;
            assert!(steps < 10, "{step}");
            let start =
                usize::try_from(read["start"].as_u64().unwrap_or_default()).unwrap_or_default();
            let count =
                usize::try_from(read["count"].as_u64().unwrap_or_default()).unwrap_or_default();
            let answer = query_about(
                json!({ "op": "codexRecoveryStep", "state": step["state"] })
                    .to_string()
                    .as_bytes(),
                &file[start..start + count],
            );
            step = serde_json::from_slice::<Value>(&answer.unwrap_or_default()).unwrap_or_default()
                ["result"]
                .clone();
        }
        assert_eq!(step["done"], json!({ "open": [], "offset": 19 }));
        assert_eq!(
            steps, 2,
            "where the live read starts, then the one complete line"
        );
    }
}
