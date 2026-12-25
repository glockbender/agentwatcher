//! The hover card and the line of limits, for a shell that asks through the bridge.
//!
//! The card is asked about one session at a time — it is open over one row and restated every
//! second — with what only the shell can know handed in ready: where a click leads and how the
//! system spells ending the agent by hand, and the latest reading of memory and processor. The
//! line of limits leaves its clocks to the shell: a time of day or a weekday is written in the
//! person's own language and time zone, which only the shell has.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::engine_bridge::{Limits, moment};
use crate::memory_files::{SessionRecord, file_seconds};
use crate::menu::usage_line;
use crate::resource_bridge::SessionCost;
use crate::row_bridge::{Figure, Template};
use crate::session_reach::{AgentEnding, SessionReach};
use crate::time::Moment;
use crate::widget_card::{HoverCardAction, HoverCardState, focus_hint, hover_card_text};
use crate::widget_row::{CardResources, card_resources};
use crate::widget_text::{ClockText, short_usage_changes_at, usage_text};
use crate::wire::{AgentSource, SessionClientKind};

/// What just happened to the pointer or to the list.
#[derive(Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub(crate) enum HoverEvent {
    PointerEntered { session_id: String },
    PointerLeft { session_id: String },
    PointerLeftWidget,
    CountdownFinished { session_id: String },
    SessionsChanged { live: Vec<String> },
}

/// `hoverCardStep`: what to do with the card, and the session the pointer is on from now on.
pub(crate) fn hover_step(hovered: Option<String>, event: HoverEvent) -> Value {
    let mut state = HoverCardState::on(hovered);
    let action = match event {
        HoverEvent::PointerEntered { session_id } => state.pointer_entered(&session_id),
        HoverEvent::PointerLeft { session_id } => state.pointer_left(&session_id),
        HoverEvent::PointerLeftWidget => state.pointer_left_widget(),
        HoverEvent::CountdownFinished { session_id } => state.countdown_finished(&session_id),
        HoverEvent::SessionsChanged { live } => {
            state.sessions_changed(live.iter().map(String::as_str))
        }
    };
    let (kind, session_id) = match action {
        HoverCardAction::None => ("none", None),
        HoverCardAction::Arm { session_id } => ("arm", Some(session_id)),
        HoverCardAction::Present { session_id } => ("present", Some(session_id)),
        HoverCardAction::Reattach { session_id } => ("reattach", Some(session_id)),
        HoverCardAction::Dismiss => ("dismiss", None),
    };
    json!({ "action": kind, "sessionID": session_id, "hovered": state.hovered_session_id() })
}

/// What the card over one session's row is asked from.
#[derive(Deserialize)]
pub(crate) struct CardQuestion {
    /// The session as the app keeps it.
    session: Value,
    template: Template,
    /// Seconds since 2001.
    now: f64,
    /// `None` when nobody asked where the session is: then the card says nothing of a click.
    #[serde(default)]
    reach: Option<Reach>,
    /// What the card says of memory and processor, as `cardResources` decided it; `None` for
    /// nothing.
    #[serde(default)]
    resources: Option<Card>,
}

/// `CardResources`.
#[derive(Serialize, Deserialize)]
#[serde(tag = "kind")]
enum Card {
    #[serde(rename = "notRead")]
    NotRead,
    #[serde(rename = "measured")]
    Measured {
        session: SessionCost,
        source: AgentSource,
        /// Only for a thread in Codex's app, and left out otherwise.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        application: Option<Figure>,
    },
    #[serde(rename = "application")]
    Application { figure: Figure },
}

impl Card {
    fn of(resources: &CardResources) -> Self {
        match resources {
            CardResources::NotRead => Self::NotRead,
            CardResources::Measured {
                session,
                source,
                application,
            } => Self::Measured {
                session: SessionCost::of(session),
                source: *source,
                application: application.map(Figure::of),
            },
            CardResources::Application(figure) => Self::Application {
                figure: Figure::of(*figure),
            },
        }
    }

    fn resources(self) -> CardResources {
        match self {
            Self::NotRead => CardResources::NotRead,
            Self::Measured {
                session,
                source,
                application,
            } => CardResources::Measured {
                session: session.resources(),
                source,
                application: application.map(Figure::figure),
            },
            Self::Application { figure } => CardResources::Application(figure.figure()),
        }
    }
}

/// `SessionReach`, with the command that ends the agent by hand as the system spells it.
#[derive(Deserialize)]
#[serde(tag = "kind")]
enum Reach {
    #[serde(rename = "anApplication")]
    AnApplication,
    #[serde(rename = "nowhere")]
    Nowhere,
    #[serde(rename = "closedTerminal")]
    ClosedTerminal {
        #[serde(default)]
        ending: Option<Ending>,
    },
    #[serde(rename = "headlessRun")]
    HeadlessRun {
        #[serde(default)]
        ending: Option<Ending>,
    },
}

/// `AgentEnding`, and how to do it from a terminal.
#[derive(Deserialize)]
struct Ending {
    #[serde(flatten)]
    way: Way,
    #[serde(rename = "byHand")]
    by_hand: String,
}

#[derive(Deserialize)]
#[serde(tag = "kind")]
enum Way {
    #[serde(rename = "discardOutput")]
    DiscardOutput {
        #[serde(rename = "devicePath")]
        device_path: String,
    },
    #[serde(rename = "hangUp")]
    HangUp {
        #[serde(rename = "processIDs")]
        process_ids: Vec<i32>,
    },
    #[serde(rename = "terminate")]
    Terminate {
        #[serde(rename = "processID")]
        process_id: i32,
    },
}

impl Ending {
    fn ending(&self) -> AgentEnding {
        match &self.way {
            Way::DiscardOutput { device_path } => AgentEnding::DiscardOutput {
                device_path: device_path.clone(),
            },
            Way::HangUp { process_ids } => AgentEnding::HangUp {
                process_ids: process_ids.clone(),
            },
            Way::Terminate { process_id } => AgentEnding::Terminate {
                process_id: *process_id,
            },
        }
    }
}

impl Reach {
    /// The reach, and the command the card prints for its ending.
    fn reach(&self) -> (SessionReach, Option<&str>) {
        match self {
            Self::AnApplication => (SessionReach::AnApplication, None),
            Self::Nowhere => (SessionReach::Nowhere, None),
            Self::ClosedTerminal { ending } => (
                SessionReach::ClosedTerminal(ending.as_ref().map(Ending::ending)),
                ending.as_ref().map(|ending| ending.by_hand.as_str()),
            ),
            Self::HeadlessRun { ending } => (
                SessionReach::HeadlessRun(ending.as_ref().map(Ending::ending)),
                ending.as_ref().map(|ending| ending.by_hand.as_str()),
            ),
        }
    }
}

/// What the app holds of memory and processor, for `cardResources`.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Reading {
    /// The session as the app keeps it.
    #[serde(rename = "session")]
    snapshot: Value,
    is_watching: bool,
    shows_in_card: bool,
    /// Whether a reading has been taken since watching began.
    has_report: bool,
    /// The session's part of the latest reading, when it holds the session.
    #[serde(default)]
    held: Option<SessionCost>,
    /// What Codex's desktop application uses whole (`ResourceReport::codex_application`), when
    /// the latest reading holds any of it.
    #[serde(default)]
    application: Option<Figure>,
}

/// What the card over the session says of memory and processor (`WidgetResources::card`):
/// `null` for nothing. `None` when the session cannot be read.
pub(crate) fn card_resources_of(reading: Reading) -> Option<Value> {
    let snapshot = SessionRecord::snapshot_of(&reading.snapshot)?;
    let held = reading.held.map(SessionCost::resources);
    let card = card_resources(
        &snapshot,
        reading.is_watching,
        reading.shows_in_card,
        reading.has_report.then_some(held.as_ref()),
        reading.application.map(Figure::figure),
    );
    serde_json::to_value(card.as_ref().map(Card::of)).ok()
}

/// The card's text, or `None` when the session, the template or the moment cannot be read.
pub(crate) fn hover_card(question: CardQuestion) -> Option<Value> {
    let snapshot = SessionRecord::snapshot_of(&question.session)?;
    let layout = question.template.layout()?;
    let now = moment(question.now)?;
    let reach = question.reach.as_ref().map(Reach::reach);
    let by_hand = reach
        .as_ref()
        .and_then(|(_, by_hand)| *by_hand)
        .unwrap_or("");
    // The same question the core's own card asks: a background session has no window, and a
    // click opens one.
    let runs_without_a_window = snapshot.host_kind() == Some(SessionClientKind::Background);
    let focus = focus_hint(
        reach.as_ref().map(|(reach, _)| reach),
        runs_without_a_window,
        |_| by_hand.to_owned(),
    );
    let resources = question.resources.map(Card::resources);
    Some(json!(hover_card_text(
        &snapshot,
        now,
        &layout,
        focus.as_deref(),
        resources.as_ref()
    )))
}

/// Each account's line, in the order given, as pieces: text, and clocks for the app to write.
/// A clock is `{"clock": seconds since 2001, "style": "timeOfDay" | "weekday"}`. Limits this
/// core cannot read are `null` in their own place.
pub(crate) fn usage_lines(limits: Vec<Value>, compact_at: Option<Moment>) -> Value {
    Value::Array(
        limits
            .into_iter()
            .map(|limits| {
                Limits::deserialize(&limits)
                    .ok()
                    .and_then(Limits::limits)
                    .map_or(Value::Null, |limits| {
                        pieces(&usage_text(&limits, compact_at, &clock_mark))
                    })
            })
            .collect(),
    )
}

/// The menu's line for every account's limits (`menu::usage_line`), its two texts as pieces, or
/// `null` when there is none. Limits this core cannot read are left out.
pub(crate) fn menu_usage_line(limits: Vec<Value>, now: Moment) -> Value {
    let limits: Vec<_> = limits
        .into_iter()
        .filter_map(|limits| Limits::deserialize(&limits).ok().and_then(Limits::limits))
        .collect();
    usage_line(&limits, now, &clock_mark).map_or(
        Value::Null,
        |line| json!({ "title": pieces(&line.title), "tooltip": pieces(&line.tooltip) }),
    )
}

/// When the short form of any of these lines next says something else, in seconds since 2001, or
/// `null` when none ever will. Limits this core cannot read have no line that could change.
pub(crate) fn short_usage_change(limits: Vec<Value>, now: Moment) -> Value {
    let limits: Vec<_> = limits
        .into_iter()
        .filter_map(|limits| Limits::deserialize(&limits).ok().and_then(Limits::limits))
        .collect();
    json!({ "at": short_usage_changes_at(&limits, now).and_then(file_seconds) })
}

/// Marks a clock inside the text: a character the line never holds, the moment and the style.
/// The line is split on it afterwards, since the closure the text is written with keeps nothing.
const MARK: char = '\u{0}';

fn clock_mark(at: Moment, style: ClockText) -> String {
    let style = match style {
        ClockText::TimeOfDay => "timeOfDay",
        ClockText::Weekday => "weekday",
    };
    format!("{MARK}{}|{style}{MARK}", at.unix_nanoseconds())
}

fn pieces(line: &str) -> Value {
    Value::Array(
        line.split(MARK)
            .enumerate()
            .filter_map(|(index, piece)| {
                if index % 2 == 0 {
                    return (!piece.is_empty()).then(|| json!({ "text": piece }));
                }
                let (nanoseconds, style) = piece.split_once('|')?;
                let at = Moment::from_unix_nanoseconds(nanoseconds.parse().ok()?);
                Some(json!({ "clock": file_seconds(at)?, "style": style }))
            })
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine_bridge::query;

    fn ask(question: &Value) -> Option<Value> {
        let answer = query(question.to_string().as_bytes())?;
        serde_json::from_slice::<Value>(&answer)
            .ok()
            .map(|answer| answer["result"].clone())
    }

    fn session() -> Value {
        json!({ "id": "claude:s1", "source": "claude", "arrivalIndex": 0, "mode": "unknown",
            "phase": "idle", "lastObservedAt": 800_000_000, "title": "Ship it",
            "clientKind": "cli", "agentProcessID": 4242, "activities": [] })
    }

    fn template() -> Value {
        json!({
            "parts": ["lamp", "name", "timer"], "flexible": "name", "counterKinds": [],
            "nameStyle": "fallback", "modelStyle": "plain", "contextStyle": "percent",
            "resourceStyle": "memory", "reservesDismissColumn": true,
        })
    }

    fn card(extra: Value) -> Option<String> {
        let mut question = json!({
            "op": "hoverCard", "session": session(), "template": template(),
            "now": 800_000_030.0,
        });
        if let (Some(question), Value::Object(extra)) = (question.as_object_mut(), extra) {
            question.extend(extra);
        }
        ask(&question)?.as_str().map(str::to_owned)
    }

    #[test]
    fn the_card_speaks_of_the_session_and_of_where_a_click_leads() {
        let plain = card(json!({})).unwrap_or_default();
        assert!(plain.starts_with("Ship it\nClaude Code"), "{plain}");
        assert!(plain.contains("Last event 30s ago"), "{plain}");
        let ending = card(json!({ "reach": { "kind": "closedTerminal", "ending": {
            "kind": "hangUp", "processIDs": [4242, 4241], "byHand": "kill -HUP 4242 4241" } } }))
        .unwrap_or_default();
        assert!(
            ending.ends_with("By hand:\nkill -HUP 4242 4241"),
            "{ending}"
        );
        let headless = card(json!({ "reach": { "kind": "closedTerminal", "ending": {
            "kind": "terminate", "processID": 4242, "byHand": "kill 4242" } } }))
        .unwrap_or_default();
        assert!(
            headless.contains("a headless run has no window"),
            "{headless}"
        );
        let nowhere = card(json!({ "reach": { "kind": "nowhere" } })).unwrap_or_default();
        assert!(nowhere.ends_with("No window to bring forward"), "{nowhere}");
    }

    fn usage() -> Value {
        json!({ "footprint": 1_048_576_000, "resident": 524_288_000, "cpuTime": 1.0,
            "processCount": 1 })
    }

    fn held() -> Value {
        json!({ "sessionID": "claude:s1", "total": usage(), "cpuLoad": 0.5,
            "inSharedServer": false, "parts": [{ "part": { "kind": "agent" }, "usage": usage() }] })
    }

    #[test]
    fn the_card_says_what_it_holds_of_memory_and_processor() {
        let waiting = card(json!({ "resources": { "kind": "notRead" } })).unwrap_or_default();
        assert!(
            waiting.contains("Memory and CPU: not read yet"),
            "{waiting}"
        );
        let measured = card(
            json!({ "resources": { "kind": "measured", "session": held(),
            "source": "claude" } }),
        )
        .unwrap_or_default();
        assert!(
            measured.contains("Memory 1000 MB (500 MB in RAM)"),
            "{measured}"
        );
        let silent = card(json!({ "resources": null })).unwrap_or_default();
        assert!(!silent.contains("Memory"), "{silent}");
    }

    #[test]
    fn what_the_card_says_of_memory_is_decided_from_the_reading() {
        let decide = |reading: Value| {
            let mut question = json!({ "op": "cardResources", "session": session() });
            if let (Some(question), Value::Object(reading)) = (question.as_object_mut(), reading) {
                question.extend(reading);
            }
            ask(&question)
        };
        let on = |has_report: bool, held: Option<Value>| {
            json!({ "isWatching": true, "showsInCard": true, "hasReport": has_report,
                "held": held })
        };
        assert_eq!(decide(on(false, None)), Some(json!({ "kind": "notRead" })));
        assert_eq!(decide(on(true, None)), Some(json!({ "kind": "notRead" })));
        assert_eq!(
            decide(on(true, Some(held()))),
            Some(json!({ "kind": "measured", "session": held(), "source": "claude" }))
        );
        let off = json!({ "isWatching": true, "showsInCard": false, "hasReport": true,
            "held": held() });
        assert_eq!(decide(off), Some(Value::Null));
    }

    /// The app hands over the whole application's figure, gets it back in the decision and hands
    /// it over again for the text; a session with a process of its own never speaks of it.
    #[test]
    fn a_thread_in_the_app_keeps_the_applications_figure_through_the_bridge() {
        let whole = json!({ "footprint": 2_147_483_648_u64, "cpuLoad": 0.5 });
        let decide = |session: Value| {
            ask(
                &json!({ "op": "cardResources", "session": session, "isWatching": true,
                "showsInCard": true, "hasReport": true, "held": held(), "application": whole }),
            )
            .unwrap_or_default()
        };
        assert_eq!(decide(session()).get("application"), None);

        let mut thread = session();
        for (key, value) in [("source", "codex"), ("clientKind", "desktop")] {
            if let Some(thread) = thread.as_object_mut() {
                thread.insert(key.to_owned(), json!(value));
            }
        }
        if let Some(thread) = thread.as_object_mut() {
            thread.remove("agentProcessID");
        }
        let decided = decide(thread);
        assert_eq!(decided.get("application"), Some(&whole), "{decided}");
        let commands = json!({ "kind": "measured", "source": "codex", "application": whole,
            "session": { "sessionID": "codex:t", "total": usage(), "parts": [] } });
        let text = card(json!({ "resources": commands })).unwrap_or_default();
        assert!(
            text.contains("The app with all its chats: memory 2.0 GB · CPU 50%"),
            "{text}"
        );
        let alone = json!({ "resources": { "kind": "application", "figure": whole } });
        let text = card(alone).unwrap_or_default();
        assert!(text.contains("The app with all its chats"), "{text}");
        assert!(!text.contains("Commands only"), "{text}");
    }

    #[test]
    fn an_unreadable_card_refuses() {
        let question = json!({ "op": "hoverCard", "session": { "id": "x" },
            "template": template(), "now": 800_000_030.0 });
        assert_eq!(ask(&question), None);
    }

    #[test]
    fn the_line_of_limits_leaves_its_clocks_to_the_app() {
        let limits = json!({ "source": "claude", "observedAt": 800_000_000.0,
            "fiveHour": { "usedPercentage": 21.4, "resetsAt": 800_003_600.0 },
            "sevenDay": { "usedPercentage": 3.0, "resetsAt": 800_300_000.0 } });
        let answer =
            ask(&json!({ "op": "usageLines", "limits": [limits, { "source": "nobody" }] }));
        assert_eq!(
            answer.unwrap_or_default(),
            json!([[
                { "text": "Claude  ·  5h 21% till " },
                { "clock": 800_003_600.0, "style": "timeOfDay" },
                { "text": "  ·  7d 3% till " },
                { "clock": 800_300_000.0, "style": "weekday" },
                { "text": "  ·  upd " },
                { "clock": 800_000_000.0, "style": "timeOfDay" },
            ], null])
        );
        let compact = ask(&json!({ "op": "usageLines", "limits": [limits],
            "compactAt": 800_004_000.0 }));
        assert_eq!(
            compact.unwrap_or_default(),
            json!([[{ "text": "Claude 5h expired · 7d 3%" }]])
        );
    }

    #[test]
    fn the_short_form_says_when_to_ask_again() {
        let limits = json!([{ "source": "nobody" }, { "source": "claude", "observedAt": 800_000_000.0,
            "fiveHour": { "usedPercentage": 21.4, "resetsAt": 800_003_600.0 } }]);
        let change = |now: f64| {
            ask(&json!({ "op": "shortUsageChange", "limits": limits, "now": now }))
                .unwrap_or_default()
        };
        assert_eq!(change(800_000_000.0), json!({ "at": 800_003_600.0 }));
        assert_eq!(change(800_003_600.0), json!({ "at": null }));

        // The app wakes at the moment it was told, as a double: it must be past by then.
        let limits = json!([{ "source": "claude", "observedAt": 800_000_000.123_456_7,
            "fiveHour": { "usedPercentage": 21.4 } }]);
        let change = |now: &Value| {
            ask(&json!({ "op": "shortUsageChange", "limits": limits, "now": now }))
                .unwrap_or_default()["at"]
                .clone()
        };
        let at = change(&json!(800_000_000.5));
        assert!(at.is_f64());
        assert_eq!(change(&at), Value::Null);
    }
}
