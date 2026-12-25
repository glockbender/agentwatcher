//! Which file is a session's transcript, as the Swift app asks over the bridge (ADR-0032). The
//! rules are `transcript_locator`'s; this module only spells them for the app.
//!
//! The app walks the folders itself — the system lists them, resolves links and stops when the
//! search is no longer wanted — so it asks about names, one root's at a time, and resolves only
//! a file whose name already matched before asking which root it belongs to.

use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;
use serde_json::{Value, json};

use crate::transcript_locator::{root_containing, transcript_label, unique_matches};
use crate::wire::AgentSource;

#[derive(Deserialize)]
#[serde(tag = "rule", rename_all = "camelCase")]
pub(crate) enum Rule {
    /// Which of these file names, by their place in the list, are the transcript of one of these
    /// sessions: the answer is a few numbers, whatever the size of the folder.
    Matching {
        source: AgentSource,
        labels: BTreeSet<String>,
        names: Vec<String>,
    },
    /// The one transcript of each session among the files under these roots, as the places of its
    /// root and of the file under it. A session whose transcript was found twice has none.
    UniqueMatches {
        source: AgentSource,
        labels: BTreeSet<String>,
        searched: Vec<Searched>,
    },
    /// Which of these roots holds the file, each as the components of its canonical path, the
    /// system's root first.
    RootContaining {
        source: AgentSource,
        file: Vec<String>,
        roots: Vec<Vec<String>>,
    },
}

/// One root and the files under it, each as the components of its canonical path.
#[derive(Deserialize)]
pub(crate) struct Searched {
    root: Vec<String>,
    files: Vec<Vec<String>>,
}

/// A file's path with its place among the ones asked about.
struct Placed<'a> {
    path: &'a [String],
    place: [usize; 2],
}

impl AsRef<[String]> for Placed<'_> {
    fn as_ref(&self) -> &[String] {
        self.path
    }
}

pub(crate) fn answer(rule: Rule) -> Value {
    match rule {
        Rule::Matching {
            source,
            labels,
            names,
        } => json!(
            names
                .iter()
                .enumerate()
                .filter(|(_, name)| {
                    transcript_label(name, source).is_some_and(|label| labels.contains(&label))
                })
                .map(|(place, _)| place)
                .collect::<Vec<_>>()
        ),
        Rule::UniqueMatches {
            source,
            labels,
            searched,
        } => {
            let listed = searched.iter().enumerate().map(|(root_place, root)| {
                let files = root.files.iter().enumerate();
                (
                    &root.root,
                    files.map(move |(file_place, path)| Placed {
                        path,
                        place: [root_place, file_place],
                    }),
                )
            });
            json!(
                unique_matches(&labels, source, listed)
                    .into_iter()
                    .map(|(label, found)| (label, found.place))
                    .collect::<BTreeMap<_, _>>()
            )
        }
        Rule::RootContaining {
            source,
            file,
            roots,
        } => json!(root_containing(&file, source, &roots)),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use crate::engine_bridge::query;

    fn ask(rule: &Value) -> Option<Value> {
        let question = json!({ "op": "transcriptLocatorRule", "rule": rule });
        let answer = query(question.to_string().as_bytes())?;
        Some(serde_json::from_slice::<Value>(&answer).unwrap()["result"].clone())
    }

    #[test]
    fn only_a_transcript_named_for_the_session_matches() {
        let session = "bfe119e1-b5de-45e1-9035-d58c671803d0";
        let answer = ask(&json!({ "rule": "matching", "source": "claude",
            "labels": [crate::capture::label_for_raw_identifier(session)], "names": [
            "agent-1234.jsonl",
            format!("{session}.jsonl"),
            format!("{session}.json"),
            "8e341560-0990-4ff5-89d9-02ad3ae9e315.jsonl",
            format!("{session}.jsonl"),
        ] }));

        assert_eq!(answer, Some(json!([1, 4])));
    }

    #[test]
    fn a_file_belongs_to_the_root_its_layout_names() {
        let ask_root = |roots: Value| {
            ask(&json!({ "rule": "rootContaining", "source": "claude",
                "file": ["/", "h", ".claude", "projects", "p", "x.jsonl"], "roots": roots }))
            .unwrap()
        };

        assert_eq!(
            ask_root(json!([
                ["/", "o", "projects"],
                ["/", "h", ".claude", "projects"]
            ])),
            json!(1)
        );
        assert_eq!(ask_root(json!([["/", "o", "projects"]])), Value::Null);
    }

    #[test]
    fn a_session_with_two_transcripts_has_none() {
        let names = [
            "bfe119e1-b5de-45e1-9035-d58c671803d0",
            "8e341560-0990-4ff5-89d9-02ad3ae9e315",
        ];
        let labels = names.map(crate::capture::label_for_raw_identifier);
        let file =
            |root: &str, name: &str| json!(["/", root, "projects", "p", format!("{name}.jsonl")]);

        assert_eq!(
            ask(
                &json!({ "rule": "matching", "source": "claude", "labels": [labels[1]],
                "names": [format!("{}.jsonl", names[0]), format!("{}.jsonl", names[1]), "x.jsonl"] })
            ),
            Some(json!([1]))
        );
        assert_eq!(
            ask(
                &json!({ "rule": "uniqueMatches", "source": "claude", "labels": labels, "searched": [
                { "root": ["/", "a", "projects"], "files": [file("a", names[0])] },
                { "root": ["/", "b", "projects"], "files": [file("b", names[0]), file("b", names[1])] },
            ] })
            ),
            Some(json!({ labels[1].clone(): [1, 1] }))
        );
    }
}
