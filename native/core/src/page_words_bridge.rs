//! The words of three settings and widget surfaces as the Swift app asks for them over the bridge
//! (ADR-0032): the Resources page and its lines, the Usage by profile page and what each folder
//! shows, and the question a click puts before it ends an agent. The rules are
//! `resources_page`'s, `usage_profiles`' and `end_agent_question`'s; this module only spells them
//! for the app.
//!
//! What never changes comes back in one answer per surface, for the app to keep. The Resources
//! page's lines are counted from the report the app already holds: its `basis`, the whole report
//! as the core wrote it (`resource_bridge`), so no figure is read twice.

use serde::Deserialize;
use serde_json::{Value, json};

use crate::end_agent_question::{CANCEL, END, explanation, heading, short_question};
use crate::resource_bridge::kept_report;
use crate::resources_page::{
    self, CARD_SWITCH, MACHINE_HEADER, MACHINE_NOTE, MENU_SWITCH, SHOW_HEADER, TITLES, WATCH_NOTE,
    WATCH_SWITCH, show_note,
};
use crate::session_reach::EndAgentReason;
use crate::usage_profiles::{
    CodexStatus, FIVE_HOURS, PROFILE_NOTE, REFRESH, SEVEN_DAYS, TITLE, claude_note, codex_note,
    codex_status, observed_text, remaining_text, renewal_text, tokens_text,
};

#[derive(Deserialize)]
#[serde(tag = "rule", rename_all = "camelCase")]
pub(crate) enum Rule {
    /// Everything the Resources page says that is not a figure.
    ResourcesWords,
    /// The page's lines of what the machine reads now. `basis` is the report's, `None` before
    /// the first reading.
    #[serde(rename_all = "camelCase")]
    ResourcesLines {
        #[serde(default)]
        basis: Option<String>,
        is_on: bool,
        is_reading: bool,
    },
    /// Everything the Usage by profile page says that is not a reading.
    UsageWords,
    /// What a Codex folder shows: `transcriptsOff`, `reading`, `found` or `none`.
    #[serde(rename_all = "camelCase")]
    CodexStatus {
        reads_transcripts: bool,
        has_usage: bool,
        loading: bool,
    },
    /// The note a Claude folder shows in place of a reading, or `null`.
    #[serde(rename_all = "camelCase")]
    ClaudeNote {
        is_default_folder: bool,
        has_reading: bool,
    },
    /// A folder's reading in words. Dates come as the person's locale writes them.
    #[serde(rename_all = "camelCase")]
    UsageReading {
        observed: String,
        #[serde(default)]
        five_hours: Option<Window>,
        #[serde(default)]
        seven_days: Option<Window>,
    },
    /// A Codex chat's own total beside its name.
    TokensInChat {
        #[serde(default)]
        title: Option<String>,
        count: i64,
    },
    /// The question before an agent is ended: `closedTerminal` or `headlessRun`.
    EndAgent {
        reason: String,
        #[serde(default)]
        name: Option<String>,
    },
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Window {
    used_percentage: f64,
    #[serde(default)]
    renewal: Option<String>,
}

pub(crate) fn answer(rule: Rule) -> Option<Value> {
    Some(match rule {
        Rule::ResourcesWords => json!({
            "watchSwitch": WATCH_SWITCH,
            "watchNote": WATCH_NOTE,
            "showHeader": SHOW_HEADER,
            "menuSwitch": MENU_SWITCH,
            "cardSwitch": CARD_SWITCH,
            "showNoteOn": show_note(true),
            "showNoteOff": show_note(false),
            "machineHeader": MACHINE_HEADER,
            "machineNote": MACHINE_NOTE,
            "titles": TITLES,
        }),
        Rule::ResourcesLines {
            basis,
            is_on,
            is_reading,
        } => {
            let report = match basis {
                Some(text) => Some(kept_report(&text)?),
                None => None,
            };
            json!(
                resources_page::lines(report.as_ref(), is_on, is_reading)
                    .into_iter()
                    .map(|line| json!({ "title": line.title, "value": line.value }))
                    .collect::<Vec<_>>()
            )
        }
        Rule::UsageWords => json!({
            "title": TITLE,
            "refresh": REFRESH,
            "profileNote": PROFILE_NOTE,
            "codexNotes": {
                "transcriptsOff": codex_note::<()>(&CodexStatus::TranscriptsOff),
                "reading": codex_note::<()>(&CodexStatus::Reading),
                "none": codex_note::<()>(&CodexStatus::None),
            },
        }),
        Rule::CodexStatus {
            reads_transcripts,
            has_usage,
            loading,
        } => json!(
            match codex_status(reads_transcripts, has_usage.then_some(()), loading) {
                CodexStatus::TranscriptsOff => "transcriptsOff",
                CodexStatus::Reading => "reading",
                CodexStatus::Found(()) => "found",
                CodexStatus::None => "none",
            }
        ),
        Rule::ClaudeNote {
            is_default_folder,
            has_reading,
        } => json!(claude_note(is_default_folder, has_reading)),
        Rule::UsageReading {
            observed,
            five_hours,
            seven_days,
        } => {
            let windows = [(FIVE_HOURS, five_hours), (SEVEN_DAYS, seven_days)]
                .into_iter()
                .filter_map(|(name, window)| {
                    let window = window?;
                    Some(json!([
                        name,
                        remaining_text(window.used_percentage),
                        renewal_text(window.renewal.as_deref()),
                    ]))
                })
                .collect::<Vec<_>>();
            json!({ "observed": observed_text(&observed), "windows": windows })
        }
        Rule::TokensInChat { title, count } => json!(tokens_text(title.as_deref(), count)),
        Rule::EndAgent { reason, name } => {
            let reason = match reason.as_str() {
                "closedTerminal" => EndAgentReason::ClosedTerminal,
                "headlessRun" => EndAgentReason::HeadlessRun,
                _ => return None,
            };
            json!({
                "heading": heading(reason),
                "explanation": explanation(name.as_deref(), reason),
                "shortQuestion": short_question(reason),
                "cancel": CANCEL,
                "end": END,
            })
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine_bridge::query;

    fn ask(rule: &Value) -> Option<Value> {
        let answer = query(
            serde_json::to_vec(&json!({ "op": "pageWordsRule", "rule": rule }))
                .unwrap()
                .as_slice(),
        )?;
        serde_json::from_slice::<Value>(&answer)
            .ok()?
            .get("result")
            .cloned()
    }

    #[test]
    fn the_resources_page_reads_off_until_watching_and_waits_for_a_reading() {
        let off =
            ask(&json!({ "rule": "resourcesLines", "isOn": false, "isReading": true })).unwrap();
        assert_eq!(off.as_array().unwrap().len(), 7);
        assert_eq!(off[0], json!({ "title": "Memory in use", "value": "Off" }));
        let waiting =
            ask(&json!({ "rule": "resourcesLines", "isOn": true, "isReading": false })).unwrap();
        assert_eq!(waiting[6]["value"], "No session open");
        assert_eq!(
            ask(
                &json!({ "rule": "resourcesLines", "basis": "not a report", "isOn": true, "isReading": true })
            ),
            None
        );
        let words = ask(&json!({ "rule": "resourcesWords" })).unwrap();
        assert_eq!(words["titles"][4], "Agent Watch");
        assert_eq!(
            words["showNoteOff"],
            "Turn on watching above to show the figures."
        );
    }

    #[test]
    fn a_folder_keeps_its_reading_while_a_newer_one_is_read() {
        let status = |reads: bool, has: bool, loading: bool| {
            ask(&json!({ "rule": "codexStatus", "readsTranscripts": reads, "hasUsage": has, "loading": loading }))
                .unwrap()
        };
        assert_eq!(status(false, true, true), "transcriptsOff");
        assert_eq!(status(true, true, true), "found");
        assert_eq!(status(true, false, true), "reading");
        assert_eq!(status(true, false, false), "none");
        assert_eq!(
            ask(&json!({ "rule": "claudeNote", "isDefaultFolder": true, "hasReading": true })),
            Some(Value::Null)
        );
        let words = ask(&json!({ "rule": "usageWords" })).unwrap();
        assert_eq!(
            words["codexNotes"]["reading"],
            "Reading this profile’s transcripts…"
        );
    }

    #[test]
    fn a_reading_names_each_window_it_has_and_what_is_left() {
        assert_eq!(
            ask(&json!({ "rule": "usageReading", "observed": "3 May, 10:00",
                "fiveHours": { "usedPercentage": 37.75, "renewal": "3 May, 12:00" },
                "sevenDays": { "usedPercentage": 4.0 } })),
            Some(json!({ "observed": "Observed 3 May, 10:00", "windows": [
                ["5 hours", "62.2% remaining at reading", "Renewal 3 May, 12:00"],
                ["7 days", "96% remaining at reading", "Renewal unknown"],
            ]}))
        );
        assert_eq!(
            ask(&json!({ "rule": "tokensInChat", "count": 1_234_567 })),
            Some(json!(
                "Tokens in the observed chat at this reading: 1,234,567"
            ))
        );
        assert_eq!(
            ask(&json!({ "rule": "tokensInChat", "title": "Fix", "count": 999 })),
            Some(json!("Tokens in Fix at this reading: 999"))
        );
    }

    #[test]
    fn the_question_names_the_session_and_what_is_kept() {
        let question =
            ask(&json!({ "rule": "endAgent", "reason": "headlessRun", "name": "Nightly" }))
                .unwrap();
        assert_eq!(question["heading"], "Headless run");
        assert_eq!(question["shortQuestion"], "Headless run. End it?");
        assert_eq!(
            (&question["cancel"], &question["end"]),
            (&json!("Cancel"), &json!("End"))
        );
        assert!(
            question["explanation"]
                .as_str()
                .unwrap()
                .starts_with("\u{201C}Nightly\u{201D}: a program")
        );
        assert_eq!(ask(&json!({ "rule": "endAgent", "reason": "other" })), None);
    }
}
