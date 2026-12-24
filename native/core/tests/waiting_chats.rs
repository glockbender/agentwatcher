//! The waiting chats' list and the Projects & Recent window's catalog. The cases named after
//! `WaitingChatsTests` and `ProjectBrowserTests` are those cases; the window and the beacon's
//! clicks are the caller's, played here by closures.

mod support;

use std::collections::BTreeMap;

use agent_watch_core::project_catalog::{
    CHAT_GONE, CatalogChoice, CatalogEntry, CatalogFilter, CatalogScope, GitWorkingCopy,
    RECENT_LIMIT, WatchDestination, candidates, detail, has_unknown_project, profile_sessions,
    projects, refreshed, title, visible, wants_reread,
};
use agent_watch_core::waiting_chats::{
    NO_MATCH, NOTHING_TO_RESET_TITLE, NOTHING_WAITING, RESET_BEACON_TITLE, UNAVAILABLE,
    WaitingChat, WaitingChats,
};
use agent_watch_core::{
    ActivityKind, AgentSource, Moment, SessionActivity, SessionClientKind, SessionPhase,
    SessionSnapshot,
};
use support::moment;

/// `testSession` of the Swift package: `<source>:session-<index>`, named `Session`.
fn chat(
    index: i64,
    source: AgentSource,
    phase: SessionPhase,
    client_kind: Option<SessionClientKind>,
    last_observed_at: Moment,
) -> SessionSnapshot {
    let mut session = support::session_at_index(
        index,
        source,
        agent_watch_core::SessionMode::Unknown,
        phase,
        last_observed_at,
    );
    session.client_kind = client_kind;
    session
}

fn asking(mut session: SessionSnapshot, question: &str, at: Moment) -> SessionSnapshot {
    session.set_pending_codex_questions(Some(BTreeMap::from([(question.to_owned(), at)])));
    session
}

fn ids(rows: &[WaitingChat]) -> Vec<&str> {
    rows.iter().map(|row| row.id.as_str()).collect()
}

fn entry(session: SessionSnapshot) -> CatalogEntry {
    CatalogEntry {
        session,
        copy: None,
    }
}

fn entry_ids<'a>(entries: &[&'a CatalogEntry]) -> Vec<&'a str> {
    entries.iter().map(|entry| entry.id()).collect()
}

// MARK: - WaitingChatsTests

#[test]
fn equal_counts_still_replace_answered_chats_and_focus_only_the_selected_conversation() {
    let start = moment(100);
    let first = chat(
        1,
        AgentSource::Codex,
        SessionPhase::WaitingForUser,
        None,
        start,
    );
    let second = chat(
        2,
        AgentSource::Claude,
        SessionPhase::WaitingForUser,
        None,
        moment(101),
    );
    let headless = chat(
        3,
        AgentSource::Claude,
        SessionPhase::WaitingForUser,
        Some(SessionClientKind::Headless),
        start,
    );
    let third = chat(
        4,
        AgentSource::Codex,
        SessionPhase::WaitingForUser,
        None,
        moment(102),
    );
    let mut focused = Vec::new();
    let mut model = WaitingChats::default();

    model.update(&[first.clone(), headless, second.clone()]);
    assert_eq!(ids(model.rows()), [second.id(), first.id()]);
    model.open(first.id(), |id| {
        focused.push(id.to_owned());
        true
    });
    model.update(&[third.clone(), second.clone()]);
    assert_eq!(ids(model.rows()), [third.id(), second.id()]);
    model.open(first.id(), |id| {
        focused.push(id.to_owned());
        true
    });
    model.open(second.id(), |id| {
        focused.push(id.to_owned());
        true
    });
    assert_eq!(focused, [first.id(), second.id()]);
    model.update(&[]);
    assert!(model.rows().is_empty());
}

#[test]
fn search_can_find_terminal_chats_and_known_project_folders_without_capping_the_waiting_list() {
    let now = moment(100);
    let mut terminal_chats: Vec<SessionSnapshot> = (1..=25)
        .map(|index| {
            chat(
                index,
                AgentSource::Claude,
                SessionPhase::WaitingForUser,
                Some(SessionClientKind::Cli),
                now,
            )
        })
        .collect();
    terminal_chats[24].git_branch = Some("Beacon-Fix".to_owned());
    let desktop = chat(
        0,
        AgentSource::Codex,
        SessionPhase::WaitingForUser,
        Some(SessionClientKind::Desktop),
        now,
    );
    let entries = [CatalogEntry {
        session: desktop.clone(),
        copy: Some(GitWorkingCopy {
            common_directory: "/workspace/shared-project/.git".to_owned(),
            root: "/workspace/shared-project".to_owned(),
            project: "/workspace/shared-project".to_owned(),
        }),
    }];
    let mut model = WaitingChats::default();
    let mut sessions = terminal_chats.clone();
    sessions.push(desktop.clone());
    model.update(&sessions);

    assert_eq!(model.visible_rows("", &entries).len(), 26);
    let found: Vec<&str> = model
        .visible_rows("  beacon-fix ", &entries)
        .iter()
        .map(|row| row.id.as_str())
        .collect();
    assert_eq!(found, [terminal_chats[24].id()]);
    let found: Vec<&str> = model
        .visible_rows("shared-project", &entries)
        .iter()
        .map(|row| row.id.as_str())
        .collect();
    assert_eq!(found, [desktop.id()]);
}

#[test]
fn codex_can_keep_working_while_its_question_is_in_the_list() {
    let session = asking(
        chat(
            0,
            AgentSource::Codex,
            SessionPhase::Executing,
            None,
            moment(100),
        ),
        "question-1",
        moment(100),
    );
    let mut model = WaitingChats::default();
    model.update(std::slice::from_ref(&session));
    assert_eq!(ids(model.rows()), [session.id()]);
    let mut answered = session;
    answered.set_pending_codex_questions(None);
    model.update(&[answered]);
    assert!(model.rows().is_empty());
}

#[test]
fn only_the_selected_codex_chat_with_an_async_question_can_reset_its_beacon() {
    let at = moment(100);
    let first = asking(
        chat(1, AgentSource::Codex, SessionPhase::Executing, None, at),
        "q1",
        at,
    );
    let second = asking(
        chat(2, AgentSource::Codex, SessionPhase::Executing, None, at),
        "q2",
        at,
    );
    let permission = chat(
        3,
        AgentSource::Codex,
        SessionPhase::WaitingForUser,
        None,
        at,
    );
    let mut model = WaitingChats::default();
    model.update(&[first.clone(), second.clone(), permission.clone()]);
    let mut resettable: Vec<&str> = model
        .rows()
        .iter()
        .filter(|row| row.can_reset_beacon)
        .map(|row| row.id.as_str())
        .collect();
    resettable.sort_unstable();
    assert_eq!(resettable, [first.id(), second.id()]);
    let mut reset = Vec::new();
    model.reset_beacon(permission.id(), |id| reset.push(id.to_owned()));
    model.reset_beacon(second.id(), |id| reset.push(id.to_owned()));
    assert_eq!(reset, [second.id()]);
}

#[test]
fn beacon_menu_resets_every_codex_question_and_no_other_wait() {
    let at = moment(100);
    let row = |index, source, phase| chat(index, source, phase, None, at);
    let first = asking(
        row(1, AgentSource::Codex, SessionPhase::Executing),
        "one",
        at,
    );
    let second = asking(
        row(2, AgentSource::Codex, SessionPhase::Executing),
        "two",
        at,
    );
    let permission = row(3, AgentSource::Codex, SessionPhase::WaitingForUser);
    let claude = row(4, AgentSource::Claude, SessionPhase::WaitingForUser);
    let mut model = WaitingChats::default();
    assert_eq!(model.reset_item(), (NOTHING_TO_RESET_TITLE, false));

    model.update(&[
        first.clone(),
        second.clone(),
        permission.clone(),
        claude.clone(),
    ]);
    assert_eq!(model.reset_item(), (RESET_BEACON_TITLE, true));
    let mut resettable = model.resettable_ids();
    resettable.sort_unstable();
    assert_eq!(resettable, [first.id(), second.id()]);

    model.update(&[permission, claude]);
    assert_eq!(model.rows().len(), 2);
    assert_eq!(model.reset_item(), (NOTHING_TO_RESET_TITLE, false));
    assert!(model.resettable_ids().is_empty());
}

#[test]
fn unavailable_chat_can_be_retried_while_it_still_needs_an_answer() {
    let session = chat(
        0,
        AgentSource::Claude,
        SessionPhase::WaitingForUser,
        None,
        moment(100),
    );
    let mut model = WaitingChats::default();
    model.update(std::slice::from_ref(&session));
    model.open(session.id(), |_| false);
    assert_eq!(model.unavailable_id(), Some(session.id()));
    model.open(session.id(), |_| true);
    assert_eq!(model.unavailable_id(), None);
}

// MARK: - ProjectBrowserTests

#[test]
fn sidebar_accepts_only_the_three_navigation_links() {
    for destination in WatchDestination::ALL {
        let link = format!("agentwatch://{}", destination.name());
        assert_eq!(WatchDestination::from_link(&link, false), Some(destination));
    }
    assert_eq!(
        WatchDestination::from_link("agentwatch-dev://waiting", true),
        Some(WatchDestination::Waiting)
    );
    assert_eq!(
        WatchDestination::from_link("agentwatch-dev://waiting", false),
        None
    );
    assert_eq!(
        WatchDestination::from_link("agentwatch://waiting", true),
        None
    );
    for invalid in [
        "https://projects",
        "agentwatch://unknown",
        "agentwatch://settings?execute=true",
        "agentwatch://waiting/extra",
        "agentwatch://user@projects",
    ] {
        assert_eq!(
            WatchDestination::from_link(invalid, false),
            None,
            "{invalid}"
        );
    }
}

#[test]
fn opening_recent_selects_the_requested_filter_and_clears_the_previous_search() {
    let mut choice = CatalogChoice {
        scope: Some(CatalogScope::Profiles),
        filter: CatalogFilter::Quiet,
        search: "an old search".to_owned(),
        message: Some("An old opening error".to_owned()),
    };
    choice.show_recent(CatalogFilter::Waiting);
    assert_eq!(choice.scope, Some(CatalogScope::Recent));
    assert_eq!(choice.filter, CatalogFilter::Waiting);
    assert!(choice.shows_waiting_chats());
    assert!(choice.search.is_empty());
    assert_eq!(choice.message, None);

    choice.scope = Some(CatalogScope::Unknown);
    assert!(!choice.shows_waiting_chats());

    choice.show_recent(CatalogFilter::All);
    assert_eq!(choice.scope, Some(CatalogScope::Recent));
    assert_eq!(choice.filter, CatalogFilter::All);
    assert!(!choice.shows_waiting_chats());
}

#[test]
fn the_waiting_filter_matches_the_beacons_list() {
    let now = moment(5000);
    let question = asking(
        chat(1, AgentSource::Codex, SessionPhase::Executing, None, now),
        "question-1",
        now,
    );
    let reply = chat(
        2,
        AgentSource::Claude,
        SessionPhase::WaitingForUser,
        None,
        now,
    );
    let working = chat(3, AgentSource::Claude, SessionPhase::Executing, None, now);
    let mut answered = question.clone();
    answered.set_pending_codex_questions(None);
    let mut beacon = WaitingChats::default();
    for sessions in [
        [question, reply.clone(), working.clone()],
        [answered, reply.clone(), working],
    ] {
        beacon.update(&sessions);
        let mut filtered: Vec<&str> = sessions
            .iter()
            .filter(|session| CatalogFilter::Waiting.includes(session, now))
            .map(SessionSnapshot::id)
            .collect();
        filtered.sort_unstable();
        let mut listed = ids(beacon.rows());
        listed.sort_unstable();
        assert_eq!(filtered, listed);
    }
    assert_eq!(ids(beacon.rows()), [reply.id()]);
}

#[test]
fn filters_run_before_limit_and_use_the_recorded_phase_and_age() {
    let now = moment(5000);
    let entries: Vec<CatalogEntry> = (0..=25)
        .map(|index| {
            let first = index == 0;
            let mut session = chat(
                index,
                if first {
                    AgentSource::Claude
                } else {
                    AgentSource::Codex
                },
                if first {
                    SessionPhase::WaitingForUser
                } else {
                    SessionPhase::Executing
                },
                None,
                moment(5000 + index - 80),
            );
            session.title = Some(format!("Chat {index}"));
            entry(session)
        })
        .collect();
    let list = |filter: CatalogFilter, search: &str| {
        visible(&entries, &CatalogScope::Recent, filter, search, now)
    };
    assert_eq!(list(CatalogFilter::All, "").len(), RECENT_LIMIT);
    assert_eq!(RECENT_LIMIT, 20);
    assert_eq!(
        list(CatalogFilter::All, "")
            .first()
            .unwrap()
            .session
            .title
            .as_deref(),
        Some("Chat 25")
    );
    assert_eq!(
        entry_ids(&list(CatalogFilter::Waiting, "")),
        [entries[0].id()]
    );
    assert!(list(CatalogFilter::Working, "CLAUDE").is_empty());
    assert_eq!(
        entry_ids(&list(CatalogFilter::All, "CLAUDE")),
        [entries[0].id()]
    );
    let quiet: Vec<&str> = entries[1..=20].iter().rev().map(CatalogEntry::id).collect();
    assert_eq!(entry_ids(&list(CatalogFilter::Quiet, "")), quiet);
}

#[test]
fn completed_turn_follows_current_chats_and_project_scope_is_not_capped() {
    let now = moment(5000);
    let entries: Vec<CatalogEntry> = (0..=22)
        .map(|index| {
            entry(chat(
                index,
                AgentSource::Claude,
                if index == 22 {
                    SessionPhase::Completed
                } else {
                    SessionPhase::Executing
                },
                None,
                moment(5000 + index),
            ))
        })
        .collect();
    let rows = visible(
        &entries,
        &CatalogScope::Unknown,
        CatalogFilter::All,
        "",
        now,
    );
    assert_eq!(rows.len(), entries.len());
    assert_eq!(rows.last().unwrap().id(), entries[22].id());
    assert_eq!(rows.first().unwrap().id(), entries[21].id());
}

// MARK: - Only here

#[test]
fn a_waiting_chat_is_named_by_its_title_its_project_or_its_identifier() {
    let mut session = chat(
        0,
        AgentSource::Codex,
        SessionPhase::WaitingForUser,
        None,
        moment(1),
    );
    session.project_name = Some("app".to_owned());
    session.git_branch = Some("main".to_owned());
    let named = WaitingChat::new(&session);
    assert_eq!(named.title, "Session");
    assert_eq!(named.detail, "Codex · app · main");
    assert!(!named.can_reset_beacon);
    session.title = None;
    let by_project = WaitingChat::new(&session);
    assert_eq!(by_project.title, "app");
    assert_eq!(by_project.detail, "Codex · main");
    session.project_name = None;
    session.git_branch = None;
    let by_identifier = WaitingChat::new(&session);
    assert_eq!(by_identifier.title, "Chat ession-0");
    assert_eq!(by_identifier.detail, "Codex");
    // An empty name is still a name: Swift falls back only on none.
    session.title = Some(String::new());
    assert_eq!(WaitingChat::new(&session).title, "");
    let claude = chat(
        7,
        AgentSource::Claude,
        SessionPhase::WaitingForUser,
        None,
        moment(1),
    );
    assert_eq!(WaitingChat::new(&claude).detail, "Claude");
    let claude_asking = asking(claude, "q", moment(1));
    assert!(!WaitingChat::new(&claude_asking).can_reset_beacon);
    // A Codex thread waiting on its permission, with an empty list of questions, has nothing a
    // beacon reset would clear.
    let mut permission = chat(
        8,
        AgentSource::Codex,
        SessionPhase::WaitingForUser,
        None,
        moment(1),
    );
    permission.set_pending_codex_questions(Some(BTreeMap::new()));
    assert!(!WaitingChat::new(&permission).can_reset_beacon);
}

#[test]
fn a_waiting_chat_is_found_by_its_name() {
    let mut session = chat(
        0,
        AgentSource::Claude,
        SessionPhase::WaitingForUser,
        None,
        moment(1),
    );
    session.title = Some("Fix The Lamp".to_owned());
    let mut model = WaitingChats::default();
    model.update(std::slice::from_ref(&session));
    assert_eq!(model.visible_rows("the LAMP", &[]).len(), 1);
    assert!(model.visible_rows("lamps", &[]).is_empty());
}

#[test]
fn the_list_says_whether_nothing_waits_or_nothing_matches() {
    let mut model = WaitingChats::default();
    assert_eq!(model.empty_text(), NOTHING_WAITING);
    assert_eq!(
        NOTHING_WAITING,
        "All caught up. No chats are waiting for a reply."
    );
    assert!(model.update(&[chat(
        0,
        AgentSource::Claude,
        SessionPhase::WaitingForUser,
        None,
        moment(1)
    )]));
    assert!(model.visible_rows("nothing like it", &[]).is_empty());
    assert_eq!(model.empty_text(), NO_MATCH);
    assert_eq!(NO_MATCH, "No matching chats");
    assert_eq!(
        UNAVAILABLE,
        "Couldn’t open this chat. Open it in its app or try again."
    );
    assert_eq!(RESET_BEACON_TITLE, "Reset Beacon");
}

#[test]
fn an_unchanged_list_says_so_and_a_chat_that_leaves_takes_its_failure_with_it() {
    let at = moment(1);
    let first = chat(
        1,
        AgentSource::Claude,
        SessionPhase::WaitingForUser,
        None,
        at,
    );
    let second = chat(
        2,
        AgentSource::Claude,
        SessionPhase::WaitingForUser,
        None,
        at,
    );
    let mut model = WaitingChats::default();
    assert!(!model.update(&[]));
    assert!(model.update(&[first.clone(), second.clone()]));
    assert!(!model.update(&[second.clone(), first.clone()]));
    model.open(first.id(), |_| false);
    assert!(model.update(std::slice::from_ref(&first)));
    assert_eq!(model.unavailable_id(), Some(first.id()));
    assert!(model.update(&[second]));
    assert_eq!(model.unavailable_id(), None);
    // A chat not in the list is not opened at all.
    model.open(first.id(), |_| panic!("not listed"));
    model.reset_beacon(first.id(), |_| panic!("not listed"));
}

#[test]
fn chats_heard_at_the_same_moment_go_by_identifier() {
    let at = moment(1);
    let mut model = WaitingChats::default();
    model.update(&[
        chat(
            2,
            AgentSource::Claude,
            SessionPhase::WaitingForUser,
            None,
            at,
        ),
        chat(
            1,
            AgentSource::Codex,
            SessionPhase::WaitingForUser,
            None,
            at,
        ),
        chat(
            1,
            AgentSource::Claude,
            SessionPhase::WaitingForUser,
            None,
            at,
        ),
    ]);
    assert_eq!(
        ids(model.rows()),
        ["claude:session-1", "claude:session-2", "codex:session-1"]
    );
}

#[test]
fn a_chat_is_searched_by_every_field_the_window_shows_ignoring_case() {
    let mut session = chat(
        0,
        AgentSource::Codex,
        SessionPhase::Executing,
        None,
        moment(1),
    );
    session.title = Some("Fix The Lamp".to_owned());
    session.project_name = Some("Widget".to_owned());
    session.git_branch = Some("feature/Glow".to_owned());
    let mut catalog = entry(session);
    for needle in ["the lamp", "WIDGET", "glow", "codex"] {
        assert!(catalog.matches_search(needle), "{needle}");
    }
    assert!(!catalog.matches_search("/srv"));
    catalog.copy = Some(GitWorkingCopy {
        common_directory: "/srv/repo.git".to_owned(),
        root: "/srv/Checkout".to_owned(),
        project: "/srv/Repo.git".to_owned(),
    });
    assert!(catalog.matches_search("checkout"));
    assert!(catalog.matches_search("repo.GIT"));
    // The shared Git folder is how a scope names a project, not something searched.
    catalog.copy = Some(GitWorkingCopy {
        common_directory: "/hidden/common".to_owned(),
        root: "/a".to_owned(),
        project: "/b".to_owned(),
    });
    assert!(!catalog.matches_search("hidden"));
}

#[test]
fn the_sidebar_lists_each_repository_once_by_the_projects_path() {
    let copy = |common: &str, root: &str, project: &str| {
        Some(GitWorkingCopy {
            common_directory: common.to_owned(),
            root: root.to_owned(),
            project: project.to_owned(),
        })
    };
    let mut entries: Vec<CatalogEntry> = (0..4)
        .map(|index| {
            entry(chat(
                index,
                AgentSource::Claude,
                SessionPhase::Executing,
                None,
                moment(100),
            ))
        })
        .collect();
    entries[0].copy = copy("/w/b/.git", "/w/b", "/w/b");
    entries[1].copy = copy("/w/a/.git", "/w/a", "/w/a");
    entries[2].copy = copy("/w/b/.git", "/elsewhere/b", "/w/b");
    entries[3].copy = copy("/v/a/.git", "/v/a", "/v/a");
    let listed: Vec<&str> = projects(&entries)
        .into_iter()
        .map(|copy| copy.project.as_str())
        .collect();
    assert_eq!(listed, ["/v/a", "/w/a", "/w/b"]);
    assert!(!has_unknown_project(&entries));
    entries[1].copy = None;
    assert!(has_unknown_project(&entries));
}

#[test]
fn a_chats_line_names_its_agent_state_latest_work_branch_and_copy() {
    let mut session = chat(
        1,
        AgentSource::Codex,
        SessionPhase::Executing,
        None,
        moment(100),
    );
    session.title = None;
    session.git_branch = None;
    let mut entry = entry(session);
    assert_eq!(title(&entry.session), "Untitled chat");
    let state = agent_watch_core::theme::phase_settings_name(SessionPhase::Executing);
    assert_eq!(detail(&entry), format!("Codex · {state} · Unknown project"));
    let work = |id: &str, kind, at| SessionActivity::new(id, kind, moment(at));
    // Of two works started at one moment the first listed is named, as Swift's `max(by:)`.
    entry.session.activities = vec![
        work("a", ActivityKind::Shell, 50),
        work("b", ActivityKind::Subagent, 60),
        work("c", ActivityKind::Tool, 60),
    ];
    entry.session.git_branch = Some("fix".to_owned());
    entry.copy = Some(GitWorkingCopy {
        common_directory: "/w/b/.git".to_owned(),
        root: "/w/b".to_owned(),
        project: "/w/b".to_owned(),
    });
    assert_eq!(
        detail(&entry),
        format!("Codex · {state} · subagent · fix · /w/b")
    );
}

#[test]
fn a_project_scope_lists_only_the_chats_of_its_repository() {
    let now = moment(5000);
    let copy = |common: &str| GitWorkingCopy {
        common_directory: common.to_owned(),
        root: "/r".to_owned(),
        project: "/p".to_owned(),
    };
    let mut entries: Vec<CatalogEntry> = (0..3)
        .map(|index| {
            entry(chat(
                index,
                AgentSource::Claude,
                SessionPhase::Idle,
                None,
                moment(5000 - index),
            ))
        })
        .collect();
    entries[0].copy = Some(copy("/one/.git"));
    entries[1].copy = Some(copy("/two/.git"));
    let ids_in = |scope: &CatalogScope| {
        entry_ids(&visible(&entries, scope, CatalogFilter::All, "", now))
            .into_iter()
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    assert_eq!(
        ids_in(&CatalogScope::Project("/one/.git".to_owned())),
        [entries[0].id()]
    );
    assert_eq!(ids_in(&CatalogScope::Unknown), [entries[2].id()]);
    assert_eq!(ids_in(&CatalogScope::Recent).len(), 3);
    assert_eq!(ids_in(&CatalogScope::Profiles).len(), 3);
    assert!(ids_in(&CatalogScope::Project("/three/.git".to_owned())).is_empty());
}

#[test]
fn chats_heard_at_the_same_moment_are_listed_by_identifier_and_a_search_ignores_spaces() {
    let now = moment(5000);
    let entries: Vec<CatalogEntry> = [2, 1, 3]
        .into_iter()
        .map(|index| {
            entry(chat(
                index,
                AgentSource::Claude,
                SessionPhase::Idle,
                None,
                now,
            ))
        })
        .collect();
    let listed = visible(
        &entries,
        &CatalogScope::Recent,
        CatalogFilter::All,
        " \n ",
        now,
    );
    assert_eq!(
        entry_ids(&listed),
        ["claude:session-1", "claude:session-2", "claude:session-3"]
    );
}

#[test]
fn the_working_filter_takes_only_the_phases_that_claim_work() {
    let now = moment(5000);
    for phase in SessionPhase::ALL {
        let session = chat(0, AgentSource::Claude, phase, None, now);
        assert_eq!(
            CatalogFilter::Working.includes(&session, now),
            phase.claims_work(),
            "{phase:?}"
        );
        assert!(CatalogFilter::All.includes(&session, now));
    }
    assert_eq!(
        CatalogFilter::ALL.map(CatalogFilter::name),
        ["All", "Working", "Waiting for you", "No recent activity"]
    );
    // Quiet is a minute without a word, and only for work under way.
    let working = chat(
        0,
        AgentSource::Claude,
        SessionPhase::Executing,
        None,
        moment(4940),
    );
    assert!(CatalogFilter::Quiet.includes(&working, now));
    assert!(!CatalogFilter::Quiet.includes(&working, moment(4999)));
    let idle = chat(0, AgentSource::Claude, SessionPhase::Idle, None, moment(0));
    assert!(!CatalogFilter::Quiet.includes(&idle, now));
}

#[test]
fn the_window_lists_desktop_chats_and_counts_open_codex_threads() {
    let at = moment(1);
    let desktop =
        |index, source, phase| chat(index, source, phase, Some(SessionClientKind::Desktop), at);
    let sessions = [
        desktop(1, AgentSource::Codex, SessionPhase::Idle),
        desktop(2, AgentSource::Codex, SessionPhase::SessionClosed),
        desktop(3, AgentSource::Claude, SessionPhase::Executing),
        chat(
            4,
            AgentSource::Codex,
            SessionPhase::Idle,
            Some(SessionClientKind::Cli),
            at,
        ),
    ];
    let listed: Vec<&str> = candidates(&sessions)
        .into_iter()
        .map(SessionSnapshot::id)
        .collect();
    assert_eq!(listed, ["claude:session-3", "codex:session-1"]);
    let profiles: Vec<&str> = profile_sessions(&sessions)
        .into_iter()
        .map(SessionSnapshot::id)
        .collect();
    assert_eq!(profiles, ["codex:session-1", "codex:session-4"]);
    assert_eq!(
        CHAT_GONE,
        "This chat is no longer available in its desktop app."
    );
}

#[test]
fn the_disk_is_read_again_only_for_a_change_that_can_move_a_chat() {
    let at = moment(1);
    let base = chat(
        1,
        AgentSource::Codex,
        SessionPhase::Idle,
        Some(SessionClientKind::Desktop),
        at,
    );
    let previous = [&base];
    assert!(!wants_reread(&previous, &[&base], false, false));
    assert!(wants_reread(&previous, &[&base], true, false));
    assert!(wants_reread(&previous, &[&base], false, true));
    assert!(wants_reread(&previous, &[], false, false));
    assert!(wants_reread(&[], &[&base], false, false));

    let mut cheap = base.clone();
    cheap.phase = SessionPhase::Executing;
    cheap.title = Some("Renamed".to_owned());
    cheap.last_observed_at = moment(99);
    assert!(!wants_reread(&previous, &[&cheap], false, false));

    let mut changes: Vec<SessionSnapshot> = Vec::new();
    let mut process = base.clone();
    process.agent_process_id = Some(42);
    changes.push(process);
    let mut project = base.clone();
    project.project_name = Some("elsewhere".to_owned());
    changes.push(project);
    let mut branch = base.clone();
    branch.git_branch = Some("other".to_owned());
    changes.push(branch);
    let mut copied = base.clone();
    copied.continued_by = Some(vec!["id_copy".to_owned()]);
    changes.push(copied);
    changes.push(chat(
        2,
        AgentSource::Codex,
        SessionPhase::Idle,
        Some(SessionClientKind::Desktop),
        at,
    ));
    // The same label from the other agent is another chat.
    changes.push(chat(
        1,
        AgentSource::Claude,
        SessionPhase::Idle,
        Some(SessionClientKind::Desktop),
        at,
    ));
    for changed in &changes {
        assert!(
            wants_reread(&previous, &[changed], false, false),
            "{changed:?}"
        );
    }
}

#[test]
fn a_found_chat_keeps_its_working_copy_and_takes_its_new_state() {
    let at = moment(1);
    let first = chat(
        1,
        AgentSource::Codex,
        SessionPhase::Idle,
        Some(SessionClientKind::Desktop),
        at,
    );
    let second = chat(
        2,
        AgentSource::Codex,
        SessionPhase::Idle,
        Some(SessionClientKind::Desktop),
        at,
    );
    let copy = GitWorkingCopy {
        common_directory: "/c/.git".to_owned(),
        root: "/c".to_owned(),
        project: "/c".to_owned(),
    };
    let entries = [
        CatalogEntry {
            session: first.clone(),
            copy: Some(copy.clone()),
        },
        entry(second),
    ];
    let mut now_working = first;
    now_working.phase = SessionPhase::Executing;
    let kept = refreshed(&entries, &[&now_working]);
    assert_eq!(
        kept,
        [CatalogEntry {
            session: now_working,
            copy: Some(copy),
        }]
    );
}
