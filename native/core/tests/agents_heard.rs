//! `agents-heard.json` — the `AgentHeardStoreTests` cases, with the file played by bytes the
//! test keeps, and what the Swift app does with such a file that those cases do not pin.
//!
//! The whole point of the file is a fact that outlives the process, so a "restart" here is a
//! store read again from the bytes the last one said were worth writing.

use agent_watch_core::Moment;
use agent_watch_core::agent_install::HookDelivery;
use agent_watch_core::agents_heard::{AgentsHeard, HeardFolder};
use agent_watch_core::wire::AgentSource;

const CLAUDE: AgentSource = AgentSource::Claude;
const CODEX: AgentSource = AgentSource::Codex;
const DEFAULT: HeardFolder = HeardFolder::Default;

/// The file as the shell keeps it: written whenever a change says it is worth a write.
#[derive(Default)]
struct Disk {
    bytes: Option<Vec<u8>>,
    writes: usize,
}

impl Disk {
    fn with(text: &str) -> Self {
        Self {
            bytes: Some(text.as_bytes().to_vec()),
            writes: 0,
        }
    }

    /// The store a launch starts with.
    fn load(&self) -> AgentsHeard {
        self.bytes
            .as_deref()
            .map_or_else(AgentsHeard::default, AgentsHeard::read)
    }

    fn keep(&mut self, store: &AgentsHeard, worth_writing: bool) {
        if worth_writing && let Some(bytes) = store.file() {
            self.bytes = Some(bytes);
            self.writes += 1;
        }
    }

    fn record(
        &mut self,
        store: &mut AgentsHeard,
        source: AgentSource,
        folder: &HeardFolder,
        at: Moment,
    ) {
        let worth = store.record(source, folder, at);
        self.keep(store, worth);
    }

    fn record_install(
        &mut self,
        store: &mut AgentsHeard,
        source: AgentSource,
        folder: &HeardFolder,
    ) {
        let worth = store.record_install(source, folder);
        self.keep(store, worth);
    }

    fn forget_install(
        &mut self,
        store: &mut AgentsHeard,
        source: AgentSource,
        folder: &HeardFolder,
    ) {
        let worth = store.forget_install(source, folder);
        self.keep(store, worth);
    }

    /// Read out of the bytes rather than off the store, because what is under test is whether
    /// the file was rewritten.
    fn stored_seconds(&self, key: &str) -> Option<f64> {
        let value: serde_json::Value = serde_json::from_slice(self.bytes.as_deref()?).ok()?;
        value.get("heard")?.get(key)?.as_f64()
    }
}

fn at(seconds: i64) -> Moment {
    Moment::from_unix_seconds(seconds)
}

fn work() -> HeardFolder {
    HeardFolder::Listed {
        label: "id_0123456789abcdef".to_owned(),
    }
}

#[test]
fn what_was_heard_once_is_still_known_after_a_restart() {
    let mut disk = Disk::default();
    let mut store = disk.load();
    assert_ne!(store.delivery(CODEX, &DEFAULT), HookDelivery::Arrived);

    disk.record(&mut store, CODEX, &DEFAULT, at(1_000));

    assert_eq!(store.delivery(CODEX, &DEFAULT), HookDelivery::Arrived);
    assert_ne!(
        store.delivery(CLAUDE, &DEFAULT),
        HookDelivery::Arrived,
        "one agent reporting says nothing about the other"
    );
    assert_eq!(
        disk.load().delivery(CODEX, &DEFAULT),
        HookDelivery::Arrived,
        "a fact about whether an installation ever worked cannot start over with the app"
    );
}

/// Records it did not install are none of its business: they may have worked for months before
/// it started keeping track. Records it installed itself and has heard nothing from are.
#[test]
fn silence_is_only_claimed_about_records_this_app_installed() {
    let mut disk = Disk::default();
    let mut store = disk.load();

    assert_eq!(store.delivery(CODEX, &DEFAULT), HookDelivery::Unknown);

    disk.record_install(&mut store, CODEX, &DEFAULT);
    assert_eq!(
        store.delivery(CODEX, &DEFAULT),
        HookDelivery::NothingSinceInstall
    );
    assert_eq!(
        store.delivery(CLAUDE, &DEFAULT),
        HookDelivery::Unknown,
        "and it is per agent"
    );

    disk.record(&mut store, CODEX, &DEFAULT, at(3_000));
    assert_eq!(store.delivery(CODEX, &DEFAULT), HookDelivery::Arrived);

    assert_eq!(
        disk.load().delivery(CODEX, &DEFAULT),
        HookDelivery::Arrived,
        "both halves outlive the process, or the answer changes on every restart"
    );
}

/// Records a person puts back by hand are not ours.
#[test]
fn removing_the_hooks_gives_up_the_claim() {
    let mut disk = Disk::default();
    let mut store = disk.load();

    disk.record_install(&mut store, CLAUDE, &DEFAULT);
    disk.forget_install(&mut store, CLAUDE, &DEFAULT);

    assert_eq!(store.delivery(CLAUDE, &DEFAULT), HookDelivery::Unknown);
    assert_eq!(
        disk.load().delivery(CLAUDE, &DEFAULT),
        HookDelivery::Unknown
    );
}

#[test]
fn a_second_event_in_the_same_minute_does_not_rewrite_the_file() {
    let mut disk = Disk::default();
    let mut store = disk.load();

    disk.record(&mut store, CLAUDE, &DEFAULT, at(1_000));
    let after_first = disk.stored_seconds("claude");
    disk.record(&mut store, CLAUDE, &DEFAULT, at(1_005));

    assert_eq!(disk.stored_seconds("claude"), after_first);

    disk.record(&mut store, CLAUDE, &DEFAULT, at(1_120));

    assert_eq!(disk.stored_seconds("claude"), Some(1_120.0));
}

/// Fail open: a file somebody edited must not stop the app.
#[test]
fn malformed_keys_are_skipped_without_discarding_valid_records() {
    let disk = Disk::with(
        r#"{"heard":{"":123,"@":124,"@codex":125,"codex@":126,"claude":127,"codex@@garbage":128},
            "installed":["","@","codex"]}"#,
    );

    let store = disk.load();

    assert_eq!(store.delivery(CLAUDE, &DEFAULT), HookDelivery::Arrived);
    assert_eq!(
        store.delivery(CODEX, &DEFAULT),
        HookDelivery::NothingSinceInstall
    );
    assert!(!store.has_heard(CODEX));
}

#[test]
fn a_file_that_cannot_be_understood_reads_as_having_heard_nothing() {
    let mut disk = Disk::with("not json");
    let mut store = disk.load();

    assert_eq!(store.delivery(CLAUDE, &DEFAULT), HookDelivery::Unknown);
    disk.record(&mut store, CLAUDE, &DEFAULT, at(2_000));
    assert_eq!(
        store.delivery(CLAUDE, &DEFAULT),
        HookDelivery::Arrived,
        "and the ruined file is replaced by a usable one"
    );
    assert_eq!(
        disk.load().delivery(CLAUDE, &DEFAULT),
        HookDelivery::Arrived
    );
}

/// Codex asks for its hooks to be approved in every folder separately.
#[test]
fn each_folder_of_one_agent_is_heard_on_its_own() {
    let mut disk = Disk::default();
    let mut store = disk.load();
    disk.record_install(&mut store, CODEX, &work());
    disk.record(&mut store, CODEX, &DEFAULT, at(1_000));

    assert_eq!(store.delivery(CODEX, &DEFAULT), HookDelivery::Arrived);
    assert_eq!(
        store.delivery(CODEX, &work()),
        HookDelivery::NothingSinceInstall
    );
    assert!(store.has_heard(CODEX));

    disk.record(&mut store, CODEX, &work(), at(2_000));
    assert_eq!(disk.load().delivery(CODEX, &work()), HookDelivery::Arrived);
    assert!(!store.has_heard(CLAUDE));
}

/// What a file from before folders were told apart says about an agent is what it says about
/// that agent's default folder.
#[test]
fn a_file_from_before_folders_reads_as_the_default_folders() {
    let disk = Disk::with(r#"{"heard":{"codex":1000},"installed":["claude"]}"#);

    let store = disk.load();

    assert_eq!(store.delivery(CODEX, &DEFAULT), HookDelivery::Arrived);
    assert_eq!(
        store.delivery(CLAUDE, &DEFAULT),
        HookDelivery::NothingSinceInstall
    );
    assert_eq!(store.delivery(CODEX, &work()), HookDelivery::Unknown);
}

// MARK: - Only here

/// The Swift app compares an event with the moment it last held, not the one it last wrote:
/// events closer together than a minute never rewrite the file, however long they go on. Its
/// own comment promises a write a minute; the code is what is ported.
#[test]
fn events_closer_together_than_a_minute_never_rewrite_the_file() {
    let mut disk = Disk::default();
    let mut store = disk.load();

    for seconds in [1_000, 1_040, 1_080, 1_120, 1_159] {
        disk.record(&mut store, CLAUDE, &DEFAULT, at(seconds));
    }

    assert_eq!(disk.writes, 1);
    assert_eq!(disk.stored_seconds("claude"), Some(1_000.0));

    disk.record(&mut store, CLAUDE, &DEFAULT, at(1_219));
    assert_eq!(
        disk.stored_seconds("claude"),
        Some(1_219.0),
        "a minute after the moment held, not after the one written"
    );
}

/// A clock that went backwards writes, because the stored moment would otherwise stay ahead of
/// every later one and never be replaced.
#[test]
fn a_clock_that_went_backwards_rewrites_the_file() {
    let mut disk = Disk::default();
    let mut store = disk.load();

    disk.record(&mut store, CLAUDE, &DEFAULT, at(5_000));
    disk.record(&mut store, CLAUDE, &DEFAULT, at(4_999));

    assert_eq!(disk.writes, 2);
    assert_eq!(disk.stored_seconds("claude"), Some(4_999.0));

    disk.record(&mut store, CLAUDE, &DEFAULT, at(5_058));
    assert_eq!(disk.writes, 2, "59 seconds after the moment held");
    disk.record(&mut store, CLAUDE, &DEFAULT, at(5_118));
    assert_eq!(
        disk.writes, 3,
        "and the minute itself, counted from the moment held now"
    );
    assert_eq!(disk.stored_seconds("claude"), Some(5_118.0));
}

/// A key this app could not have written is dropped when the file is read, so the next write
/// leaves it out: the file is rewritten from what was understood, not from what was there.
#[test]
fn keys_this_app_never_wrote_are_not_written_back() {
    let mut disk = Disk::with(
        r#"{"heard":{"claude":1000,"@codex":1,"gemini":2},"installed":["codex@","codex","x"]}"#,
    );
    let mut store = disk.load();

    disk.record(&mut store, CLAUDE, &DEFAULT, at(500));

    assert_eq!(
        disk.bytes.as_deref(),
        Some(&br#"{"heard":{"claude":500.0},"installed":["codex"]}"#[..])
    );
}

/// An agent heard from in a folder a person listed has been heard from, and only that agent.
#[test]
fn an_agent_heard_from_in_a_listed_folder_alone_has_been_heard_from() {
    let store = Disk::with(r#"{"heard":{"codex@id_0123456789abcdef":1000},"installed":[]}"#).load();

    assert!(store.has_heard(CODEX));
    assert!(!store.has_heard(CLAUDE));
    assert_eq!(store.delivery(CODEX, &DEFAULT), HookDelivery::Unknown);
}

/// Each folder keeps its own moment: an event from one does not stand for another's.
#[test]
fn a_first_event_from_another_folder_is_worth_a_write() {
    let mut disk = Disk::default();
    let mut store = disk.load();

    disk.record(&mut store, CODEX, &DEFAULT, at(1_000));
    disk.record(&mut store, CODEX, &work(), at(1_001));
    disk.record(&mut store, CLAUDE, &DEFAULT, at(1_002));

    assert_eq!(disk.writes, 3);
}

/// A change that changes nothing is not worth a write.
#[test]
fn a_claim_made_twice_or_given_up_unmade_writes_nothing() {
    let mut disk = Disk::default();
    let mut store = disk.load();

    disk.forget_install(&mut store, CODEX, &DEFAULT);
    assert_eq!(disk.writes, 0);
    disk.record_install(&mut store, CODEX, &DEFAULT);
    disk.record_install(&mut store, CODEX, &DEFAULT);
    assert_eq!(disk.writes, 1);
    disk.forget_install(&mut store, CODEX, &DEFAULT);
    disk.forget_install(&mut store, CODEX, &DEFAULT);
    assert_eq!(disk.writes, 2);
}

/// The Swift decoder needs both keys and their types, and reads nothing otherwise: one bad
/// value is not skipped like a bad key, it takes the whole file with it.
#[test]
fn a_file_missing_a_half_or_holding_a_word_for_a_number_reads_as_nothing() {
    for text in [
        r#"{"heard":{"claude":1000}}"#,
        r#"{"installed":["claude"]}"#,
        r#"{"heard":{"claude":1000,"codex":"yesterday"},"installed":["claude"]}"#,
        r#"{"heard":{"claude":null},"installed":[]}"#,
        r#"{"heard":{"claude":1000},"installed":["claude",7]}"#,
        r#"{"heard":[],"installed":[]}"#,
        r#"{"heard":{"claude":1e400},"installed":[]}"#,
        "[]",
        "",
    ] {
        let store = Disk::with(text).load();
        assert_eq!(store, AgentsHeard::default(), "{text}");
    }
    let extra = Disk::with(r#"{"heard":{"claude":1000},"installed":[],"later":true}"#).load();
    assert_eq!(
        extra.delivery(CLAUDE, &DEFAULT),
        HookDelivery::Arrived,
        "a key the file does not name is no reason to drop it"
    );
}

/// Heard is whether a key is there. A number no moment here can hold — written by hand, or by
/// a clock that was very wrong — is still a moment something was heard at.
#[test]
fn a_number_no_moment_can_hold_is_still_a_moment_something_was_heard() {
    let mut disk = Disk::with(r#"{"heard":{"claude":1e300,"codex":-1e300},"installed":[]}"#);
    let mut store = disk.load();

    assert_eq!(store.delivery(CLAUDE, &DEFAULT), HookDelivery::Arrived);
    assert_eq!(store.delivery(CODEX, &DEFAULT), HookDelivery::Arrived);
    assert!(store.has_heard(CLAUDE));

    disk.record(&mut store, CLAUDE, &DEFAULT, at(1_000));
    assert_eq!(
        disk.stored_seconds("claude"),
        Some(1_000.0),
        "a moment from the far future is a clock gone backwards from here"
    );
    assert_eq!(
        disk.stored_seconds("codex"),
        Some(-1e300),
        "and the other one is written back as it was read"
    );
}

/// A key written twice keeps its first value, as the Swift decoder reads every JSON it is
/// handed: the probe that found it is the request's, in `json`.
#[test]
fn a_key_written_twice_keeps_its_first_value() {
    let disk = Disk::with(r#"{"heard":{"claude":1000,"claude":2000},"installed":[]}"#);
    let mut disk = Disk {
        bytes: disk.load().file(),
        writes: 0,
    };
    assert_eq!(disk.stored_seconds("claude"), Some(1_000.0));

    let mut store = disk.load();
    disk.record(&mut store, CLAUDE, &DEFAULT, at(1_059));
    assert_eq!(
        disk.writes, 0,
        "59 seconds after the first value, not the second"
    );
}

/// The file is the Swift app's form: two keys, seconds since 1970, and the claims in order.
#[test]
fn the_file_holds_seconds_since_1970_and_the_claims_in_order() {
    let mut store = AgentsHeard::default();
    store.record(
        CLAUDE,
        &DEFAULT,
        Moment::from_unix_nanoseconds(1_000_500_000_000),
    );
    store.record_install(CODEX, &work());
    store.record_install(CLAUDE, &DEFAULT);

    let bytes = store.file().expect("finite moments can be written");

    assert_eq!(
        String::from_utf8(bytes).expect("JSON is text"),
        r#"{"heard":{"claude":1000.5},"installed":["claude","codex@id_0123456789abcdef"]}"#
    );
    assert_eq!(
        AgentsHeard::default().file().as_deref(),
        Some(&br#"{"heard":{},"installed":[]}"#[..])
    );
}

/// A moment before 1970 is seconds below zero, its part of a second included.
#[test]
fn a_moment_before_1970_is_written_below_zero() {
    let mut disk = Disk::default();
    let mut store = disk.load();

    disk.record(
        &mut store,
        CLAUDE,
        &DEFAULT,
        Moment::from_unix_nanoseconds(-1_500_000_000),
    );

    assert_eq!(disk.stored_seconds("claude"), Some(-1.5));
}

/// The key an agent's folder is kept under, and what a key names: the agent's own word, then
/// `@` and a label of the shape a sender sends — anything else this app never wrote.
#[test]
fn a_key_names_an_agent_and_one_of_its_folders() {
    assert_eq!(DEFAULT.key(CLAUDE), "claude");
    assert_eq!(work().key(CODEX), "codex@id_0123456789abcdef");

    assert_eq!(HeardFolder::parse("codex"), Some((CODEX, DEFAULT)));
    assert_eq!(
        HeardFolder::parse("claude@id_0123456789abcdef"),
        Some((CLAUDE, work()))
    );
    for key in [
        "",
        "@",
        "Claude",
        "gemini",
        "codex@",
        "codex@@id_0123456789abcdef",
        "codex@id_0123456789ABCDEF",
        "codex@id_0123456789abcde",
        "codex@id_0123456789abcdef@",
        "@id_0123456789abcdef",
    ] {
        assert_eq!(HeardFolder::parse(key), None, "{key}");
    }
}
