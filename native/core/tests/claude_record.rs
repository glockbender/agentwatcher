//! Claude Code's own record of one of its processes, `~/.claude/sessions/<pid>.json`, as the
//! answer to "which process is this, and what kind of session does it run". The
//! Windows spelling of the start is `docs/agent-processes-windows.md`'s.

use agent_watch_core::Moment;
use agent_watch_core::process::ClaudeSessionRecord;

fn start(text: &str) -> Option<Moment> {
    ClaudeSessionRecord::from_bytes(text.as_bytes())
        .expect("a record")
        .started_at
}

/// The record carries two readings of the start: `procStart`, the kernel's own, as a UTC date
/// in `ctime` spelling — a single-digit day padded with a space, `Wed Sep  2` — and `startedAt`,
/// Claude Code's clock a few seconds later. The kernel's is the one used when it is there.
#[test]
fn the_kernels_own_reading_of_the_start_is_preferred() {
    let parked = start(
        r#"{"pid":81685,"kind":"interactive","parkedJobId":"b95a16c1",
            "procStart":"Sat Sep 12 09:53:31 2026","startedAt":1789206871829}"#,
    );
    let early_in_the_month = start(
        r#"{"pid":81686,"kind":"interactive","parkedJobId":"b95a16c1","procStart":"Wed Sep  2 09:53:31 2026"}"#,
    );
    let older = start(
        r#"{"pid":4242,"kind":"interactive","parkedJobId":"b95a16c1","startedAt":1789206871829}"#,
    );

    assert_eq!(parked, Some(Moment::from_unix_seconds(1_789_206_811)));
    assert_eq!(
        early_in_the_month,
        Some(Moment::from_unix_seconds(1_788_342_811))
    );
    assert_eq!(older, Moment::from_unix_milliseconds(1_789_206_871_829.0));
}

/// On Windows `procStart` is the process's creation time in hundreds of nanoseconds since
/// 1601, in quotes, as Claude Code 2.1.335 wrote it for a Claude Desktop session; `startedAt` in
/// the same record is 68 seconds later, past the tolerance.
#[test]
fn a_windows_record_names_its_start_in_hundreds_of_nanoseconds() {
    let record = ClaudeSessionRecord::from_bytes(
        br#"{"pid":26940,"startedAt":1796564667478,"procStart":"134410381991809794",
            "kind":"interactive","entrypoint":"claude-desktop"}"#,
    )
    .expect("a record");
    // 2026-12-06T13:43:19.1809794Z, as the system answered for the process.
    let created = Moment::from_unix_nanoseconds(1_796_564_599_180_979_400);

    assert_eq!(record.started_at, Some(created));
    assert!(ClaudeSessionRecord::starts_match(
        record.started_at.expect("a start"),
        created
    ));
    assert!(!ClaudeSessionRecord::starts_match(
        Moment::from_unix_milliseconds(1_796_564_667_478.0).expect("a moment"),
        created
    ));
}

/// The process number as Claude Code writes it, and quoted as older records had it; anything
/// that is not a whole number of a process is no record.
#[test]
fn a_record_names_its_process_by_number() {
    let process =
        |text: &str| ClaudeSessionRecord::from_bytes(text.as_bytes()).map(|r| r.process_id);

    assert_eq!(process(r#"{"pid":26940}"#), Some(26_940));
    assert_eq!(process(r#"{"pid":"4242"}"#), Some(4_242));
    for not_one in [
        r#"{"pid":4242.5}"#,
        r#"{"pid":"42x"}"#,
        r#"{"pid":null}"#,
        r#"{"kind":"interactive"}"#,
        r#"{"pid":99999999999}"#,
        "not json",
        "[]",
    ] {
        assert_eq!(process(not_one), None, "{not_one}");
    }
}

/// `claude -p` writes `sdk-cli`, the Agent SDK `sdk-ts` and `sdk-py`; a session in a terminal
/// says `cli` and one Claude.app started `claude-desktop`.
#[test]
fn the_entrypoint_says_whether_a_program_runs_the_session() {
    let headless = |entrypoint: &str| {
        ClaudeSessionRecord::from_bytes(
            format!(r#"{{"pid":1,"entrypoint":"{entrypoint}"}}"#).as_bytes(),
        )
        .expect("a record")
        .is_headless_run
    };

    for program in ["sdk-cli", "sdk-ts", "sdk-py"] {
        assert!(headless(program), "{program}");
    }
    for person in ["cli", "claude-desktop", "SDK-CLI", ""] {
        assert!(!headless(person), "{person}");
    }
}

/// A start that reads as neither spelling is no start, and `startedAt` stands in for it.
#[test]
fn a_start_that_cannot_be_read_falls_back_to_claude_codes_clock() {
    for unreadable in [
        "Sat Sep 12 09:53:31",
        "Sat Sep 31 09:53:31 2026",
        "Xyz Sep 12 09:53:31 2026",
        "Sat Sep 12 24:00:00 2026",
        "Sat Sep 12 09:53:31 2026 extra",
        "-134410381991809794",
        "",
    ] {
        let text = format!(r#"{{"pid":1,"procStart":"{unreadable}","startedAt":1000}}"#);
        assert_eq!(
            start(&text),
            Some(Moment::from_unix_seconds(1)),
            "{unreadable}"
        );
    }
}

/// The tolerance is a minute, and a minute apart is already another process.
#[test]
fn starts_a_minute_apart_are_two_processes() {
    let at = Moment::from_unix_seconds(1_789_206_811);
    let within = Moment::from_unix_nanoseconds(at.unix_nanoseconds() + 59_999_999_999);
    let apart = Moment::from_unix_seconds(1_789_206_871);

    assert!(ClaudeSessionRecord::starts_match(at, within));
    assert!(ClaudeSessionRecord::starts_match(within, at));
    assert!(!ClaudeSessionRecord::starts_match(at, apart));
}

/// A record is the live process's only when it names that process and its start agrees with the
/// system's; one left by a process that went, under a number since handed on, is not. Both
/// shells and the sender read a record this way, by its file name and never by a listing.
#[test]
fn a_record_is_the_live_processes_only_when_its_number_and_start_agree() {
    let record = br#"{"pid":4242,"startedAt":1789206871829}"#;
    let at = Moment::from_unix_milliseconds(1_789_206_871_829.0).expect("a moment");
    let later = Moment::from_unix_seconds(1_789_206_871 + 3600);
    assert_eq!(
        ClaudeSessionRecord::live(record, 4242, Some(at)).map(|record| record.process_id),
        Some(4242)
    );
    assert!(ClaudeSessionRecord::live(record, 4243, Some(at)).is_none());
    assert!(ClaudeSessionRecord::live(record, 4242, Some(later)).is_none());
    assert!(ClaudeSessionRecord::live(record, 4242, None).is_none());
    assert!(ClaudeSessionRecord::live(br#"{"pid":4242}"#, 4242, Some(at)).is_none());
    assert_eq!(ClaudeSessionRecord::file_name(4242), "4242.json");
    assert_eq!(ClaudeSessionRecord::FOLDER, "sessions");
}

/// A Windows file time is one moment wherever it is read: the record's `procStart`, the lookup's
/// answer and the ending of a run all count hundreds of nanoseconds since 1601 through
/// `Moment::from_windows_file_time`.
#[test]
fn a_windows_file_time_is_read_by_one_rule() {
    let ticks: u64 = 134_051_808_000_000_000;
    let record = format!(r#"{{"pid":7,"procStart":"{ticks}"}}"#);
    assert_eq!(
        ClaudeSessionRecord::from_bytes(record.as_bytes())
            .expect("a record")
            .started_at,
        Moment::from_windows_file_time(ticks)
    );
    assert_eq!(
        Moment::from_windows_file_time(116_444_736_000_000_000),
        Some(Moment::from_unix_seconds(0))
    );
    assert_eq!(Moment::from_windows_file_time(u64::MAX), None);
}

/// Windows takes a desktop chat's folder from its record, since it cannot ask the system for
/// another process's folder (ADR-0040); Swift asks the system, so this case is Windows' only. The
/// folder is read only from a record Claude.app wrote, and only when the caller calls it absolute
/// and it holds no NUL. `cwd` is the session's folder: measured on Claude Code 2.1.335, Windows
/// 10.0.22621.
#[test]
fn a_desktop_chats_folder_is_read_from_its_record_when_absolute() {
    let record = |text: &str| ClaudeSessionRecord::from_bytes(text.as_bytes()).expect("a record");
    let absolute = |path: &str| path.get(1..3) == Some(":\\");
    let desktop = record(r#"{"pid":7,"entrypoint":"claude-desktop","cwd":"C:\\Work\\app"}"#);
    assert_eq!(desktop.desktop_folder(absolute), Some("C:\\Work\\app"));
    let terminal = record(r#"{"pid":7,"entrypoint":"cli","cwd":"C:\\Work\\app"}"#);
    assert_eq!(terminal.desktop_folder(absolute), None);
    let relative = record(r#"{"pid":7,"entrypoint":"claude-desktop","cwd":"Work\\app"}"#);
    assert_eq!(relative.desktop_folder(absolute), None);
    let broken = record(r#"{"pid":7,"entrypoint":"claude-desktop","cwd":"C:\\Work\\a\u0000b"}"#);
    assert_eq!(broken.desktop_folder(absolute), None);
    let missing = record(r#"{"pid":7,"entrypoint":"claude-desktop"}"#);
    assert_eq!(missing.desktop_folder(absolute), None);
}

/// Several of Claude's folders can hold a record of one number: a process that died leaves its
/// file, and the number is handed out again.
#[test]
fn the_live_processs_own_record_counts_and_a_lone_one_is_not_asked_about() {
    let choose = |records: &[&str], started: Option<i64>| {
        ClaudeSessionRecord::choose(records, 7, || started.map(Moment::from_unix_seconds))
    };
    let (old, new) = (
        r#"{"pid":7,"startedAt":1000000}"#,
        r#"{"pid":7,"startedAt":9000000}"#,
    );
    assert_eq!(choose(&[], Some(9_000)), None);
    assert_eq!(choose(&[r#"{"pid":7}"#], Some(9_000)), Some(0));
    assert_eq!(choose(&[old, new], Some(9_000)), Some(1));
    assert_eq!(choose(&[old, new], Some(1_000)), Some(0));
    assert_eq!(
        choose(&[old, new], Some(5_000)),
        Some(0),
        "nobody's: the first"
    );
    assert_eq!(choose(&[old, new], None), Some(0));
}

#[test]
fn a_record_is_known_by_its_files_name() {
    assert_eq!(
        ClaudeSessionRecord::process_of_file("39806.json"),
        Some(39_806)
    );
    for name in [
        "39806.db773a6c.key",
        "notes.json",
        "07.json",
        "+7.json",
        "7",
        "",
    ] {
        assert_eq!(ClaudeSessionRecord::process_of_file(name), None, "{name}");
    }
    assert_eq!(ClaudeSessionRecord::file_name(7), "7.json");
}
