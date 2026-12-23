//! The texts of the widget against what the Swift app wrote about the same sessions:
//! `Fixtures/WidgetText`, recorded by `WidgetTextFixtureTests` on macOS 27.2 before the texts
//! moved to the core (step 3.1 of the Windows plan).
//!
//! The sessions come in through the session memory file, which is the form both sides already
//! read and write; the usage line's clock is written here as Swift wrote it in `en_GB` at UTC.

mod support;

use std::collections::BTreeMap;

use agent_watch_core::memory_files::read_session_memory;
use agent_watch_core::presence::{RowDismissal, dismissal};
use agent_watch_core::widget_card::{
    dismiss_hint, hover_card_text, lamp_word, monitoring_fault_summary, monitoring_fault_text,
    no_name_text, resource_card_lines, transcript_interval_title, transcript_reading_summary,
};
use agent_watch_core::widget_row::{
    CardResources, ContextStyle, ModelStyle, NameStyle, RowLayout, RowLayoutChange, RowPart,
    can_measure_resources, is_app_thread,
};
use agent_watch_core::widget_text::{
    ClockText, activities_text, activity_counts, background_work_text, compact_elapsed,
    counter_text, row_name, row_part_text, thread_text, usage_text, widget_context_text,
};
use agent_watch_core::{
    ActivityKind, AgentSource, AgentUsageLimits, JsonValue, Moment, ResourcePart, ResourceUsage,
    SessionResources, SessionSnapshot, UsageWindow,
};

/// The moment the sessions were last heard: `Date(timeIntervalSinceReferenceDate: 800_000_000)`.
const BASE_UNIX_SECONDS: i64 = 978_307_200 + 800_000_000;

fn base() -> Moment {
    Moment::from_unix_seconds(BASE_UNIX_SECONDS)
}

fn now() -> Moment {
    Moment::from_unix_seconds(BASE_UNIX_SECONDS + 400)
}

fn at(offset_seconds: f64) -> Moment {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "the offsets are whole seconds"
    )]
    Moment::from_unix_seconds(BASE_UNIX_SECONDS + offset_seconds as i64)
}

fn recorded(name: &str) -> Vec<u8> {
    let path = support::fixture("WidgetText").join(name);
    std::fs::read(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

fn recorded_json(name: &str) -> JsonValue {
    serde_json::from_slice(&recorded(name)).expect("JSON")
}

fn sessions() -> Vec<SessionSnapshot> {
    read_session_memory(&recorded("sessions.json")).sessions
}

fn field<'a>(value: &'a JsonValue, key: &str) -> &'a JsonValue {
    value
        .as_object()
        .and_then(|object| object.get(key))
        .unwrap_or_else(|| panic!("no {key} in {value:?}"))
}

fn text(value: &JsonValue) -> Option<String> {
    match value {
        JsonValue::Null => None,
        JsonValue::String(text) => Some(text.clone()),
        other => panic!("not a text: {other:?}"),
    }
}

fn number(value: &JsonValue) -> Option<f64> {
    match value {
        JsonValue::Null => None,
        JsonValue::Number(number) => Some(*number),
        other => panic!("not a number: {other:?}"),
    }
}

fn items(value: &JsonValue) -> &[JsonValue] {
    match value {
        JsonValue::Array(items) => items,
        other => panic!("not a list: {other:?}"),
    }
}

fn layout(name: NameStyle, model: ModelStyle, context: ContextStyle) -> RowLayout {
    RowLayout::new(&RowPart::ALL).changing(RowLayoutChange {
        flexible: Some(RowPart::Name),
        name_style: Some(name),
        model_style: Some(model),
        context_style: Some(context),
        ..RowLayoutChange::default()
    })
}

fn named_style<T>(name: &str, named: impl Fn(&str) -> Option<T>) -> T {
    named(name).unwrap_or_else(|| panic!("no style named {name}"))
}

/// Every session Swift wrote is read back, and none is lost on the way: a session memory that
/// does not read gives no sessions at all, and every loop below would pass over nothing.
#[test]
fn every_session_swift_wrote_is_read_here() {
    let sessions = sessions();
    let texts = recorded_json("texts.json");
    let ids: Vec<String> = items(&texts)
        .iter()
        .map(|entry| text(field(entry, "id")).unwrap())
        .collect();
    assert_eq!(sessions.len(), 39);
    assert_eq!(
        sessions
            .iter()
            .map(|s| s.id().to_owned())
            .collect::<Vec<_>>(),
        ids
    );
}

/// Each text of a row, its counters and its hover card is the one Swift wrote.
#[test]
#[expect(
    clippy::too_many_lines,
    reason = "one check per text Swift wrote, read top to bottom"
)]
fn the_texts_of_each_session_are_the_ones_swift_wrote() {
    let sessions = sessions();
    let texts = recorded_json("texts.json");
    let mut differences = Vec::new();
    let mut check = |id: &str, what: &str, expected: Option<String>, actual: Option<String>| {
        if expected != actual {
            differences.push(format!(
                "{id} {what}:\n  swift: {expected:?}\n  core:  {actual:?}"
            ));
        }
    };
    for (snapshot, entry) in sessions.iter().zip(items(&texts)) {
        let id = snapshot.id();
        for style in NameStyle::ALL {
            let layout = RowLayout::standard().changing(RowLayoutChange {
                name_style: Some(style),
                ..RowLayoutChange::default()
            });
            let names = field(entry, "names");
            for (key, marked) in [
                (style.name().to_owned(), true),
                (format!("{},unmarked", style.name()), false),
            ] {
                check(
                    id,
                    &format!("rowName {key}"),
                    text(field(names, &key)),
                    row_name(snapshot, &layout, marked),
                );
            }
        }
        for (key, parts) in field(entry, "parts").as_object().unwrap() {
            let styles: Vec<&str> = key.split(',').collect();
            let layout = layout(
                named_style(styles[0], NameStyle::named),
                named_style(styles[1], ModelStyle::named),
                named_style(styles[2], ContextStyle::named),
            );
            for (part, expected) in parts.as_object().unwrap() {
                let part = RowPart::named(part).unwrap_or_else(|| panic!("no part {part}"));
                check(
                    id,
                    &format!("rowPartText {} {key}", part.name()),
                    text(expected),
                    row_part_text(part, snapshot, &layout),
                );
            }
        }
        let counts: Vec<String> = activity_counts(snapshot)
            .into_iter()
            .map(|(kind, count)| format!("{} {count} {:?}", kind.name(), counter_text(kind, count)))
            .collect();
        let recorded_counts: Vec<String> = items(field(entry, "activityCounts"))
            .iter()
            .map(|counted| {
                format!(
                    "{} {} {:?}",
                    text(field(counted, "kind")).unwrap(),
                    number(field(counted, "count")).unwrap(),
                    text(field(counted, "text"))
                )
            })
            .collect();
        check(
            id,
            "activityCounts",
            Some(recorded_counts.join(" | ")),
            Some(counts.join(" | ")),
        );
        check(
            id,
            "activitiesText",
            text(field(entry, "activitiesText")),
            Some(activities_text(snapshot)),
        );
        check(
            id,
            "backgroundWorkText",
            text(field(entry, "backgroundWorkText")),
            Some(background_work_text(snapshot)),
        );
        for style in ContextStyle::ALL {
            check(
                id,
                &format!("widgetContextText {}", style.name()),
                text(field(field(entry, "context"), style.name())),
                widget_context_text(snapshot, style),
            );
        }
        check(
            id,
            "threadText",
            text(field(entry, "threadText")),
            thread_text(snapshot),
        );
        check(
            id,
            "noNameText",
            text(field(entry, "noNameText")),
            Some(no_name_text(snapshot).to_owned()),
        );
        let titled = RowLayout::standard().changing(RowLayoutChange {
            name_style: Some(NameStyle::Title),
            ..RowLayoutChange::default()
        });
        check(
            id,
            "hoverCardText",
            text(field(entry, "card")),
            Some(hover_card_text(
                snapshot,
                now(),
                &RowLayout::standard(),
                None,
                None,
            )),
        );
        check(
            id,
            "hoverCardText titled",
            text(field(entry, "cardTitled")),
            Some(hover_card_text(snapshot, now(), &titled, None, None)),
        );
        check(
            id,
            "hoverCardText not read",
            text(field(entry, "cardNotRead")),
            Some(hover_card_text(
                snapshot,
                now(),
                &RowLayout::standard(),
                None,
                Some(&CardResources::NotRead),
            )),
        );
        let measured = CardResources::Measured {
            application: None,
            session: resources(field(
                &items(field(&recorded_json("shared.json"), "resourceLines"))[0],
                "input",
            )),
            source: snapshot.source(),
        };
        check(
            id,
            "hoverCardText measured",
            text(field(entry, "cardMeasured")),
            Some(hover_card_text(
                snapshot,
                now(),
                &RowLayout::standard(),
                None,
                Some(&measured),
            )),
        );
        check(
            id,
            "dismissHint",
            text(field(entry, "dismissHint")),
            dismiss_hint(dismissal(snapshot, now()), now()),
        );
        check(
            id,
            "lamp word",
            text(field(entry, "lampName")),
            Some(lamp_word(snapshot).to_owned()),
        );
    }
    assert!(differences.is_empty(), "{}", differences.join("\n"));
}

fn whole(value: &JsonValue) -> u64 {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "whole bytes"
    )]
    let whole = number(value).unwrap() as u64;
    whole
}

/// The figures `WidgetTextFixtureTests` spelled out for one session.
fn resources(input: &JsonValue) -> SessionResources {
    let usage = |value: &JsonValue| ResourceUsage {
        footprint: whole(field(value, "footprint")),
        resident: whole(field(value, "resident")),
        ..ResourceUsage::ZERO
    };
    let parts = items(field(input, "parts"))
        .iter()
        .map(|part| {
            let name = text(field(part, "part")).unwrap();
            let name = match name.as_str() {
                "agent" => ResourcePart::Agent,
                "commands" => ResourcePart::Commands,
                "finishedCommands" => ResourcePart::FinishedCommands,
                "orphans" => ResourcePart::Orphans,
                helper => ResourcePart::Helper(helper.strip_prefix("helper:").unwrap().to_owned()),
            };
            (name, usage(part))
        })
        .collect();
    SessionResources {
        session_id: "claude:busy".to_owned(),
        parts,
        total: usage(input),
        cpu_load: number(field(input, "cpuLoad")),
        in_shared_server: false,
    }
}

/// The usage line's clock as Swift wrote it for the fixture: `jmm` and `EEE` in `en_GB` at UTC.
fn clock(moment: Moment, text: ClockText) -> String {
    let seconds = moment.unix_nanoseconds().div_euclid(1_000_000_000);
    let day = seconds.div_euclid(86_400);
    let time = seconds.rem_euclid(86_400);
    match text {
        ClockText::TimeOfDay => format!("{:02}:{:02}", time / 3_600, time % 3_600 / 60),
        // 1 January 1970 was a Thursday.
        ClockText::Weekday => ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"]
            [usize::try_from(day.rem_euclid(7)).unwrap()]
        .to_owned(),
    }
}

/// The limits `WidgetTextFixtureTests` wrote the usage line for, in its order.
fn usage_limits() -> Vec<AgentUsageLimits> {
    let window = |used: f64, reset: Option<f64>| UsageWindow {
        used_percentage: used,
        resets_at: reset.map(at),
    };
    vec![
        AgentUsageLimits {
            source: AgentSource::Claude,
            five_hour: Some(window(21.4, Some(3.0 * 3_600.0))),
            seven_day: Some(window(3.5, Some(4.0 * 86_400.0))),
            observed_at: base(),
        },
        AgentUsageLimits {
            source: AgentSource::Codex,
            five_hour: Some(window(99.6, None)),
            seven_day: None,
            observed_at: base(),
        },
        AgentUsageLimits {
            source: AgentSource::Claude,
            five_hour: Some(window(50.0, Some(-60.0))),
            seven_day: Some(window(2.5, Some(86_400.0))),
            observed_at: base(),
        },
        AgentUsageLimits {
            source: AgentSource::Codex,
            five_hour: None,
            seven_day: None,
            observed_at: base(),
        },
    ]
}

/// The texts that are not about one session: elapsed times, counters, the usage line, the
/// monitoring faults and the transcript-reading menu.
#[test]
#[expect(
    clippy::too_many_lines,
    reason = "one check per text Swift wrote, read top to bottom"
)]
fn the_shared_texts_are_the_ones_swift_wrote() {
    let shared = recorded_json("shared.json");
    let mut differences = Vec::new();
    let mut check = |what: String, expected: Option<String>, actual: Option<String>| {
        if expected != actual {
            differences.push(format!(
                "{what}:\n  swift: {expected:?}\n  core:  {actual:?}"
            ));
        }
    };
    for entry in items(field(&shared, "elapsed")) {
        let seconds = number(field(entry, "seconds")).unwrap();
        check(
            format!("compactElapsed {seconds}"),
            text(field(entry, "text")),
            Some(compact_elapsed(seconds)),
        );
    }
    for entry in items(field(&shared, "counters")) {
        let kind = ActivityKind::named(&text(field(entry, "kind")).unwrap()).unwrap();
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "small counts"
        )]
        let count = number(field(entry, "count")).unwrap() as usize;
        check(
            format!("counterText {} {count}", kind.name()),
            text(field(entry, "text")),
            counter_text(kind, count),
        );
    }
    let limits = usage_limits();
    for entry in items(field(&shared, "usage")) {
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "an index"
        )]
        let index = number(field(entry, "limits")).unwrap() as usize;
        let offset = number(field(entry, "compactAtOffset"));
        check(
            format!("widgetUsageText {index} {offset:?}"),
            text(field(entry, "text")),
            Some(usage_text(&limits[index], offset.map(at), &clock)),
        );
    }
    // A fault has no spelling of its own here; the session named after it says which it is.
    let faults: BTreeMap<String, _> = sessions()
        .into_iter()
        .filter_map(|session| {
            let label = session.id().strip_prefix("claude:fault-")?.to_owned();
            Some((label, session.monitoring_fault.expect("a fault")))
        })
        .collect();
    assert_eq!(faults.len(), items(field(&shared, "faults")).len());
    for entry in items(field(&shared, "faults")) {
        let name = text(field(entry, "fault")).unwrap();
        let fault = faults[&name];
        check(
            format!("monitoringFaultText {name}"),
            text(field(entry, "text")),
            Some(monitoring_fault_text(fault).to_owned()),
        );
        check(
            format!("monitoringFaultSummary {name}"),
            text(field(entry, "summary")),
            Some(monitoring_fault_summary(fault).to_owned()),
        );
    }
    for entry in items(field(&shared, "transcriptIntervals")) {
        let interval = number(field(entry, "interval"));
        check(
            format!("transcriptIntervalTitle {interval:?}"),
            text(field(entry, "title")),
            Some(transcript_interval_title(interval)),
        );
    }
    for entry in items(field(&shared, "resourceLines")) {
        let input = field(entry, "input");
        for (source, key) in [
            (AgentSource::Claude, "claude"),
            (AgentSource::Codex, "codex"),
        ] {
            let card = match input {
                JsonValue::Null => CardResources::NotRead,
                input => CardResources::Measured {
                    application: None,
                    session: resources(input),
                    source,
                },
            };
            let recorded: Vec<String> = items(field(entry, key))
                .iter()
                .map(|line| text(line).unwrap())
                .collect();
            check(
                format!("resourceCardLines {key} {input:?}"),
                Some(recorded.join("\n")),
                Some(resource_card_lines(&card).join("\n")),
            );
        }
    }
    for entry in items(field(&shared, "transcriptSummaries")) {
        let interval = number(field(entry, "interval"));
        let reading = matches!(field(entry, "isReading"), JsonValue::Bool(true));
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a count"
        )]
        let faulted = number(field(entry, "faulted")).unwrap() as usize;
        check(
            format!("transcriptReadingSummary {interval:?} {reading} {faulted}"),
            text(field(entry, "text")),
            Some(transcript_reading_summary(interval, reading, faulted)),
        );
    }
    assert!(differences.is_empty(), "{}", differences.join("\n"));
}

/// Whether and from when each row's `×` works, around each threshold, and whether its memory
/// and processor can be measured: what Swift decided (`decisions.json`).
#[test]
fn the_decisions_of_each_row_are_the_ones_swift_made() {
    let sessions = sessions();
    let decisions = recorded_json("decisions.json");
    let offsets = [
        -60.0, 0.0, 400.0, 1_799.0, 1_800.0, 1_801.0, 7_200.0, 100_000.0,
    ];
    let since_2001 = |moment: Moment| {
        #[expect(clippy::cast_precision_loss, reason = "whole seconds in the fixture")]
        let seconds = moment.unix_nanoseconds() as f64 / 1e9 - 978_307_200.0;
        seconds
    };
    let mut differences = Vec::new();
    assert_eq!(sessions.len(), items(&decisions).len());
    for (snapshot, entry) in sessions.iter().zip(items(&decisions)) {
        assert_eq!(text(field(entry, "id")).as_deref(), Some(snapshot.id()));
        let mut compare =
            |session: &SessionSnapshot, now: Moment, recorded: &JsonValue, label: String| {
                let (kind, at) = match dismissal(session, now) {
                    RowDismissal::Now => ("now", None),
                    RowDismissal::NotYet { at } => ("notYet", Some(since_2001(at))),
                    RowDismissal::NotOffered { until } => ("notOffered", Some(since_2001(until))),
                };
                let (swift_kind, swift_at) =
                    (text(field(recorded, "kind")), number(field(recorded, "at")));
                // A double holds a moment today to about a tenth of a microsecond, and the core
                // holds nanoseconds: the moment may differ by that step, never by a microsecond.
                let same_at = match (swift_at, at) {
                    (Some(swift), Some(core)) => (swift - core).abs() < 1e-6,
                    (None, None) => true,
                    _ => false,
                };
                if swift_kind.as_deref() != Some(kind) || !same_at {
                    differences.push(format!(
                    "{} dismissal {label}: swift {swift_kind:?} {swift_at:?}, core {kind} {at:?}",
                    session.id()
                ));
                }
            };
        for (offset, recorded) in offsets.iter().zip(items(field(entry, "dismissals"))) {
            compare(snapshot, at(*offset), recorded, format!("at +{offset}"));
        }
        // Heard a fraction of a second later, and asked a tenth of a millisecond either side
        // of the half hour.
        let mut later = snapshot.clone();
        later.last_observed_at = Moment::from_unix_nanoseconds(
            snapshot.last_observed_at.unix_nanoseconds() + 123_456_789,
        );
        let shifted_offsets: [i64; 2] = [1_799_999_900_000, 1_800_000_100_000];
        for (offset, recorded) in shifted_offsets.iter().zip(items(field(entry, "shifted"))) {
            let now =
                Moment::from_unix_nanoseconds(later.last_observed_at.unix_nanoseconds() + offset);
            compare(&later, now, recorded, format!("shifted, at +{offset} ns"));
        }
        let flag = |key: &str| matches!(field(entry, key), JsonValue::Bool(true));
        if flag("canMeasure") != can_measure_resources(snapshot) {
            differences.push(format!("{} canMeasure", snapshot.id()));
        }
        if flag("isAppThread") != is_app_thread(snapshot) {
            differences.push(format!("{} isAppThread", snapshot.id()));
        }
    }
    assert!(differences.is_empty(), "{}", differences.join("\n"));
}
