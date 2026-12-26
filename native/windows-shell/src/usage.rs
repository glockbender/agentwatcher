//! The account's limits: when Claude's are read and asked for, and the lines they are shown as.
//!
//! Claude's come from Claude Code's own snapshot, `.claude.json` in the home folder, and from a
//! rare run of Claude Code when that is old (ADR-0026), as Swift's `ClaudeUsageFeed` takes them.
//! The feed is offered every refresh and takes one sweep in fifteen seconds, only while the
//! core's `has_maintenance_work_in` holds, so nothing here runs while the app is at rest. The file
//! is read only when it changed; both the read and the run happen on a thread of their own, and
//! what they bring comes back through the event loop.
//!
//! Codex's are read from its transcripts by the watcher (`src/transcripts.rs`).

use std::path::{Path, PathBuf};
use std::time::{Instant, SystemTime};

use agent_watch_core::claude_usage::{
    ClaudeUsageProbePolicy, ClaudeUsageReply, PROBE_TIMEOUT, read_config_file,
};
use agent_watch_core::menu;
use agent_watch_core::session_reach::MAINTENANCE_INTERVAL;
use agent_watch_core::usage::AgentUsageLimits;
use agent_watch_core::widget_card::widget_usage_places;
use agent_watch_core::widget_text::{ClockText, usage_text};
use agent_watch_core::{AgentSource, Moment};
use agent_watch_windows::agent_programs::{self, Places};
use agent_watch_windows::claude_usage_probe;

pub struct UsageFeed {
    /// `None` when there is no home to find the snapshot in: nothing is read or asked then.
    home: Option<PathBuf>,
    policy: ClaudeUsageProbePolicy,
    /// When the file last read whole was written.
    read_modified: Option<SystemTime>,
    next_sweep: Option<Instant>,
    is_reading: bool,
    is_probing: bool,
    /// The program whose answer stopped the runs.
    refused: Option<Program>,
}

/// A Claude Code to start. One that was updated in place is another one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Program {
    path: PathBuf,
    written: Option<SystemTime>,
}

impl Program {
    /// The one to start now, from the one a person chose, as the settings hold it (ADR-0074).
    /// Looked for before each run, so a Claude Code installed after the app is found.
    fn find(home: &Path, chosen: Option<&str>) -> Option<Self> {
        let places = Places::of_this_account(Some(home.to_owned()));
        let path = agent_programs::find(AgentSource::Claude, &places, chosen)?;
        let written = modified(&path);
        Some(Self { path, written })
    }
}

/// One read of the snapshot, for a thread to run.
pub struct ReadJob {
    home: PathBuf,
    file: PathBuf,
    /// The program a person chose, and the one that refused when one did.
    chosen: Option<String>,
    refused: Option<Program>,
    last_read: Option<SystemTime>,
    now: Moment,
}

/// What a read brought: the limits, and the file's date when it need not be read again until it
/// changes.
#[derive(Debug, Clone, PartialEq)]
pub struct ReadOutcome {
    limits: Option<AgentUsageLimits>,
    modified: Option<SystemTime>,
    /// The program that refused, when another one would be started now.
    no_longer_refused: Option<Program>,
}

/// One run of Claude Code, for a thread to run.
pub struct ProbeJob {
    home: PathBuf,
    chosen: Option<String>,
}

/// What a run brought: the program asked, when there was one, and what it said, or nothing usable
/// in time.
#[derive(Debug, Default, PartialEq)]
pub struct ProbeOutcome {
    program: Option<Program>,
    reply: Option<ClaudeUsageReply>,
}

impl UsageFeed {
    pub fn new(home: Option<PathBuf>) -> Self {
        Self {
            home,
            policy: ClaudeUsageProbePolicy::new(),
            read_modified: None,
            next_sweep: None,
            is_reading: false,
            is_probing: false,
            refused: None,
        }
    }

    /// The sweep's read, when one is due at `at` and none is under way. `chosen` is the program a
    /// person chose, as the settings hold it.
    pub fn due_read(&mut self, at: Instant, now: Moment, chosen: Option<&str>) -> Option<ReadJob> {
        let home = self.home.clone()?;
        if self.is_reading || self.next_sweep.is_some_and(|next| at < next) {
            return None;
        }
        self.next_sweep = at.checked_add(MAINTENANCE_INTERVAL);
        self.is_reading = true;
        Some(ReadJob {
            file: home.join(".claude.json"),
            home,
            chosen: chosen.map(str::to_owned),
            refused: self.refused.clone(),
            last_read: self.read_modified,
            now,
        })
    }

    /// The read is over: the limits it found, for the engine.
    pub fn finish_read(&mut self, outcome: &ReadOutcome) -> Option<AgentUsageLimits> {
        self.is_reading = false;
        self.read_modified = outcome.modified;
        // The refusal was one program's: another one chosen, or an update, is asked in its turn.
        if self.refused.is_some() && self.refused == outcome.no_longer_refused {
            self.refused = None;
            self.policy.resume();
        }
        outcome.limits
    }

    /// The run to start now, if the core's policy wants one. Asked after the read has landed: a
    /// snapshot two minutes old is fresher than anything a run would bring, and on the first
    /// sweep the app knows of no limits at all until it has read one.
    pub fn due_probe(
        &mut self,
        now: Moment,
        known_observed_at: Option<Moment>,
        claude_is_working: bool,
        chosen: Option<&str>,
    ) -> Option<ProbeJob> {
        let home = self.home.clone()?;
        if self.is_probing
            || !self
                .policy
                .should_probe(now, known_observed_at, claude_is_working)
        {
            return None;
        }
        self.policy.record_attempt(now);
        self.is_probing = true;
        Some(ProbeJob {
            home,
            chosen: chosen.map(str::to_owned),
        })
    }

    /// The run is over: the limits it brought, for the engine. After an answer that will not
    /// change — no plan limits, or a Claude Code that does not know the request or words its reply
    /// in a way the core cannot read — that program is not asked again.
    pub fn finish_probe(&mut self, outcome: ProbeOutcome) -> Option<AgentUsageLimits> {
        self.is_probing = false;
        match outcome.reply? {
            ClaudeUsageReply::Limits(limits) => return Some(limits),
            reply if reply.ends_asking() => {
                self.policy.stop();
                self.refused = outcome.program;
            }
            _ => {}
        }
        None
    }
}

impl ReadJob {
    /// What a read that could not be started brought: nothing, and the file is read next time.
    pub const fn not_run(&self) -> ReadOutcome {
        ReadOutcome {
            limits: None,
            modified: self.last_read,
            no_longer_refused: None,
        }
    }

    pub fn run(&self) -> ReadOutcome {
        let no_longer_refused = self.refused.clone().filter(|refused| {
            Program::find(&self.home, self.chosen.as_deref()).as_ref() != Some(refused)
        });
        let modified = modified(&self.file);
        if modified.is_none() || modified == self.last_read {
            return ReadOutcome {
                limits: None,
                modified,
                no_longer_refused,
            };
        }
        let bytes = std::fs::read(&self.file).unwrap_or_default();
        // A file caught in the middle of a write is read again on the next sweep; a whole one
        // that holds nothing usable is not, until it changes.
        let read = read_config_file(&bytes, self.now);
        ReadOutcome {
            limits: read.limits,
            modified: if read.is_whole {
                modified
            } else {
                self.last_read
            },
            no_longer_refused,
        }
    }
}

fn modified(file: &Path) -> Option<SystemTime> {
    std::fs::metadata(file).ok()?.modified().ok()
}

impl ProbeJob {
    /// Blocks for as long as the run takes: about a second, and at most twelve.
    pub fn run(&self, now: fn() -> Moment) -> ProbeOutcome {
        let program = Program::find(&self.home, self.chosen.as_deref());
        let reply = program.as_ref().and_then(|program| {
            claude_usage_probe::ask(
                &program.path,
                &self.home,
                &std::env::temp_dir(),
                PROBE_TIMEOUT,
                now,
            )
        });
        ProbeOutcome { program, reply }
    }
}

/// The lines under the widget's rows, one for an account, in the order of the agents' names:
/// each in full and in the menu's short form as of `now`, for a widget too narrow for the first.
pub fn widget_lines(
    limits: &[AgentUsageLimits],
    now: Moment,
    clock: &dyn Fn(Moment, ClockText) -> String,
) -> Vec<(String, String)> {
    let sources: Vec<AgentSource> = limits.iter().map(|limits| limits.source).collect();
    widget_usage_places(&sources)
        .into_iter()
        .filter_map(|place| limits.get(place))
        .map(|limits| {
            (
                usage_text(limits, None, clock),
                usage_text(limits, Some(now), clock),
            )
        })
        .collect()
}

/// The icon's menu's line, or an empty text for none. Windows' menu has no tooltips, so what
/// Swift's says there is left to the widget.
pub fn menu_text(
    limits: &[AgentUsageLimits],
    is_shown: bool,
    now: Moment,
    clock: &dyn Fn(Moment, ClockText) -> String,
) -> String {
    if !is_shown {
        return String::new();
    }
    menu::usage_line(limits, now, clock)
        .map(|line| line.title)
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use agent_watch_core::usage::UsageWindow;

    use super::*;

    fn at(seconds: i64) -> Moment {
        Moment::from_unix_seconds(1_800_000_000 + seconds)
    }

    fn limits(source: AgentSource, observed_at: Moment) -> AgentUsageLimits {
        AgentUsageLimits {
            source,
            five_hour: Some(UsageWindow {
                used_percentage: 21.0,
                resets_at: None,
            }),
            seven_day: None,
            observed_at,
        }
    }

    fn feed() -> UsageFeed {
        UsageFeed::new(Some(PathBuf::from(r"C:\no such home")))
    }

    fn program(name: &str) -> Program {
        Program {
            path: PathBuf::from(name),
            written: None,
        }
    }

    fn said(reply: ClaudeUsageReply) -> ProbeOutcome {
        ProbeOutcome {
            program: Some(program("one")),
            reply: Some(reply),
        }
    }

    fn clock(_: Moment, _: ClockText) -> String {
        "14:05".to_owned()
    }

    #[test]
    fn one_read_runs_at_a_time_and_the_next_waits_for_the_sweep() {
        let mut feed = feed();
        let start = Instant::now();
        let job = feed.due_read(start, at(0), None).expect("the first read");
        assert!(
            feed.due_read(start + MAINTENANCE_INTERVAL, at(15), None)
                .is_none()
        );
        assert_eq!(feed.finish_read(&job.run()), None);
        assert!(
            feed.due_read(start + Duration::from_secs(1), at(1), None)
                .is_none()
        );
        assert!(
            feed.due_read(start + MAINTENANCE_INTERVAL, at(15), None)
                .is_some()
        );
        assert!(UsageFeed::new(None).due_read(start, at(0), None).is_none());
    }

    /// The file is read when it changed, read again when it was caught half written, and left
    /// alone when it is whole and holds nothing.
    #[test]
    fn the_snapshot_is_read_when_it_changed() {
        let home = std::env::temp_dir().join(format!("aw-usage-{}", std::process::id()));
        std::fs::create_dir_all(&home).unwrap();
        let file = home.join(".claude.json");
        let job = |last_read| ReadJob {
            home: home.clone(),
            file: file.clone(),
            chosen: None,
            refused: None,
            last_read,
            now: at(0),
        };
        std::fs::write(&file, br#"{"cachedUsageUtil"#).unwrap();
        assert_eq!(job(None).run().modified, None);
        std::fs::write(
            &file,
            format!(
                r#"{{"cachedUsageUtilization":{{"fetchedAtMs":{},"utilization":{{"five_hour":{{"utilization":21,"resets_at":null}}}}}}}}"#,
                at(-60).unix_nanoseconds() / 1_000_000
            ),
        )
        .unwrap();
        let read = job(None).run();
        assert_eq!(read.limits.map(|found| found.observed_at), Some(at(-60)));
        assert!(read.modified.is_some());
        assert_eq!(job(read.modified).run().limits, None);
        std::fs::write(&file, b"{}").unwrap();
        let empty = job(None).run();
        assert!(empty.limits.is_none() && empty.modified.is_some());
        std::fs::remove_file(&file).unwrap();
        std::fs::remove_dir(&home).unwrap();
    }

    #[test]
    fn a_run_is_started_while_claude_works_and_nothing_fresh_is_known() {
        let mut feed = feed();
        assert!(feed.due_probe(at(0), None, false, None).is_none());
        assert!(feed.due_probe(at(0), Some(at(-60)), true, None).is_none());
        assert!(feed.due_probe(at(0), None, true, None).is_some());
        assert!(
            feed.due_probe(at(3_600), None, true, None).is_none(),
            "one runs"
        );
        let found = limits(AgentSource::Claude, at(1));
        let brought = said(ClaudeUsageReply::Limits(found));
        assert_eq!(feed.finish_probe(brought), Some(found));
        // An attempt counts whether or not it brought anything.
        assert!(feed.due_probe(at(60), None, true, None).is_none());
        assert!(feed.due_probe(at(3_600), None, true, None).is_some());
    }

    #[test]
    fn an_answer_that_will_not_change_ends_the_runs() {
        for (reply, goes_on) in [
            (Some(ClaudeUsageReply::NoPlanLimits), false),
            (Some(ClaudeUsageReply::Refused), false),
            (Some(ClaudeUsageReply::UnknownShape), false),
            (Some(ClaudeUsageReply::UnavailableNow), true),
            (None, true),
        ] {
            let mut feed = feed();
            assert!(feed.due_probe(at(0), None, true, None).is_some());
            let words = format!("{reply:?}");
            let outcome = ProbeOutcome {
                program: Some(program("one")),
                reply,
            };
            assert_eq!(feed.finish_probe(outcome), None);
            assert_eq!(
                feed.due_probe(at(3_600), None, true, None).is_some(),
                goes_on,
                "{words}"
            );
        }
    }

    /// Without a Claude Code the app looks again in its turn: one may have been installed.
    #[test]
    fn no_claude_code_is_not_a_refusal() {
        let mut feed = feed();
        assert!(feed.due_probe(at(0), None, true, None).is_some());
        assert_eq!(feed.finish_probe(ProbeOutcome::default()), None);
        assert!(feed.due_probe(at(60), None, true, None).is_none());
        assert!(feed.due_probe(at(3_600), None, true, None).is_some());
    }

    /// The refusal is one program's. Another is asked when the half hour is up, and what a read
    /// learnt of an earlier refusal does not lift a later one.
    #[test]
    fn a_refusal_ends_with_the_program_that_gave_it() {
        let mut feed = feed();
        let refuse = |feed: &mut UsageFeed, name: &str| {
            feed.finish_probe(ProbeOutcome {
                program: Some(program(name)),
                reply: Some(ClaudeUsageReply::Refused),
            })
        };
        let learnt = |name: &str| ReadOutcome {
            limits: None,
            modified: None,
            no_longer_refused: Some(program(name)),
        };
        assert!(feed.due_probe(at(0), None, true, None).is_some());
        assert_eq!(refuse(&mut feed, "one"), None);
        feed.finish_read(&learnt("another"));
        assert!(feed.due_probe(at(3_600), None, true, None).is_none());
        feed.finish_read(&learnt("one"));
        assert!(
            feed.due_probe(at(60), None, true, None).is_none(),
            "too early"
        );
        assert!(feed.due_probe(at(3_600), None, true, None).is_some());
    }

    /// Whatever Claude Code this machine has, it is not the one that refused.
    #[test]
    fn a_read_says_that_another_program_would_be_started() {
        let mut feed = feed();
        let start = Instant::now();
        assert_eq!(
            feed.due_read(start, at(0), None)
                .unwrap()
                .run()
                .no_longer_refused,
            None
        );
        feed.is_reading = false;
        feed.refused = Some(program("one"));
        let job = feed
            .due_read(start + MAINTENANCE_INTERVAL, at(15), None)
            .unwrap();
        assert_eq!(job.run().no_longer_refused, Some(program("one")));
    }

    #[test]
    fn the_lines_go_by_the_agents_names_and_the_menu_only_when_switched_on() {
        let both = [
            limits(AgentSource::Codex, at(0)),
            limits(AgentSource::Claude, at(0)),
        ];
        assert_eq!(
            widget_lines(&both, at(0), &clock),
            [
                ("Claude  ·  5h 21%  ·  upd 14:05", "Claude 5h 21%"),
                ("Codex  ·  5h 21%  ·  upd 14:05", "Codex 5h 21%")
            ]
            .map(|(full, short)| (full.to_owned(), short.to_owned()))
        );
        assert_eq!(menu_text(&both, false, at(0), &clock), "");
        assert_eq!(
            menu_text(&both, true, at(0), &clock),
            "Claude 5h 21%  |  Codex 5h 21%"
        );
        assert_eq!(menu_text(&[], true, at(0), &clock), "");
    }
}
