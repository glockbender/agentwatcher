//! The way to a session's tab and how many of its host's windows a click brings forward. The
//! cases named after `SessionFocusWindowsTests` and `WaitingChatsTests` are those cases; the
//! raise and the walk along the route are the caller's, played here by closures that write down
//! what they were asked.

mod support;

use agent_watch_core::session_reach::{
    FocusOutcome, FocusPlan, TabFocusAttempt, TabRoute, focus_by_route, focus_plan,
    open_desktop_chat, raises_every_window,
};
use agent_watch_core::{
    AgentSource, SessionClientKind, SessionMode, SessionPhase, SessionSnapshot,
};
use support::moment;

fn session(client_kind: SessionClientKind) -> SessionSnapshot {
    let mut session = support::session(
        AgentSource::Claude,
        SessionMode::Unknown,
        SessionPhase::Idle,
        moment(1_700_000_000),
    );
    session.client_kind = Some(client_kind);
    session
}

fn ghostty() -> TabRoute {
    TabRoute::Ghostty {
        terminal_id: "6B1F0E2C-4D3A-4F5B-9C8D-7E6F5A4B3C2D".to_owned(),
    }
}

/// Ghostty's `focus` raises the terminal's own window, so there is nothing left for a wide net
/// to do but undo that.
#[test]
fn an_addressed_ghostty_tab_brings_only_its_own_window() {
    assert!(!raises_every_window(&ghostty()));
}

/// A desktop client's own link shows its main window with the session in it.
#[test]
fn a_desktop_clients_session_brings_only_the_window_it_shows_it_in() {
    for address in [
        "claude://code/continue?session=local_3f2a9c1e-8b47-4d05-a6e2-91c0d7b4e5f8",
        "codex://threads/019a2b3c-4d5e-7f60-8a9b-0c1d2e3f4a5b",
    ] {
        let route = TabRoute::DesktopClient(address.to_owned());
        assert!(!raises_every_window(&route), "{address}");
    }
}

/// Windows Terminal's window is known and its tab is not (ADR-0041): that window alone comes
/// forward, and no tab is asked for. Rust only: macOS never knows a window without its tab.
#[test]
fn a_known_terminal_window_comes_forward_alone_and_no_tab_is_asked() {
    let route = TabRoute::Window {
        window_id: 0x0003_04a2,
    };
    assert!(!raises_every_window(&route));

    let mut raised_with = Vec::new();
    let outcome = focus_by_route(
        &session(SessionClientKind::Cli),
        Some(route.clone()),
        false,
        false,
        |every| {
            raised_with.push(every);
            true
        },
        |_| panic!("a window route has no tab to follow"),
    );
    assert_eq!(raised_with, [false]);
    assert_eq!(
        outcome,
        FocusOutcome {
            raised: true,
            tab: TabFocusAttempt::Unaddressable,
        }
    );

    let chat = open_desktop_chat(&route, |_| panic!("not a chat link"));
    assert_eq!(
        chat,
        FocusOutcome {
            raised: false,
            tab: TabFocusAttempt::Unaddressable,
        }
    );
}

/// With no route, the wide net is the whole point: the session is in one of those windows and
/// nothing can say which.
#[test]
fn with_no_route_to_the_tab_every_window_still_comes_forward() {
    for route in [
        TabRoute::NoTab(TabFocusAttempt::Unaddressable),
        TabRoute::NoTab(TabFocusAttempt::Missing(
            "Ghostty did not answer; check Automation permission".to_owned(),
        )),
        TabRoute::NoTab(TabFocusAttempt::Missing(
            "several terminal tabs match this session's name".to_owned(),
        )),
    ] {
        assert!(
            raises_every_window(&route),
            "nothing will pick a window, so all of them is the widest net there is"
        );
    }
}

#[test]
fn desktop_beacon_succeeds_only_when_the_selected_chat_link_was_sent() {
    let mut opened: Vec<String> = Vec::new();
    let mut follow = |route: &TabRoute, accepted: bool| -> TabFocusAttempt {
        let TabRoute::DesktopClient(link) = route else {
            panic!("Expected a chat link");
        };
        opened.push(link.clone());
        if accepted {
            TabFocusAttempt::Asked
        } else {
            TabFocusAttempt::Missing("No handler".to_owned())
        }
    };

    let missing = open_desktop_chat(
        &TabRoute::NoTab(TabFocusAttempt::Missing(
            "No matching transcript".to_owned(),
        )),
        |route| follow(route, true),
    );
    assert!(!missing.raised);
    assert_eq!(
        missing.tab,
        TabFocusAttempt::Missing("No matching transcript".to_owned())
    );
    for target in [
        "codex://threads/test-thread",
        "claude://code/continue?session=local_test",
    ] {
        let route = TabRoute::DesktopClient(target.to_owned());
        assert!(!open_desktop_chat(&route, |route| follow(route, false)).raised);
        assert!(open_desktop_chat(&route, |route| follow(route, true)).raised);
    }
    assert_eq!(
        opened,
        [
            "codex://threads/test-thread",
            "codex://threads/test-thread",
            "claude://code/continue?session=local_test",
            "claude://code/continue?session=local_test",
        ]
    );
}

/// What a click asked of the caller, in order.
#[derive(Debug, PartialEq, Eq)]
enum Asked {
    Raise { every_window: bool },
    Follow(TabRoute),
}

fn focus(
    session: &SessionSnapshot,
    route: Option<TabRoute>,
    require_desktop_link: bool,
    desktop_application: bool,
    raised: bool,
    walked: TabFocusAttempt,
) -> (FocusOutcome, Vec<Asked>) {
    let asked = std::cell::RefCell::new(Vec::new());
    let outcome = focus_by_route(
        session,
        route,
        require_desktop_link,
        desktop_application,
        |every_window| {
            asked.borrow_mut().push(Asked::Raise { every_window });
            raised
        },
        |route| {
            asked.borrow_mut().push(Asked::Follow(route.clone()));
            walked
        },
    );
    (outcome, asked.into_inner())
}

/// The host is raised before the tab is asked for, and the route says how many windows come.
#[test]
fn the_host_is_raised_before_the_route_is_followed() {
    let (outcome, asked) = focus(
        &session(SessionClientKind::Cli),
        Some(ghostty()),
        false,
        false,
        true,
        TabFocusAttempt::Asked,
    );

    assert_eq!(
        outcome,
        FocusOutcome {
            raised: true,
            tab: TabFocusAttempt::Asked
        }
    );
    assert_eq!(
        asked,
        [
            Asked::Raise {
                every_window: false
            },
            Asked::Follow(ghostty())
        ]
    );
}

/// With no route, every window comes and the reason is what the tab answers; a raise that
/// failed is said as such.
#[test]
fn a_host_with_no_route_raises_every_window_and_keeps_the_reason() {
    let reason = TabFocusAttempt::Missing("several terminal tabs match".to_owned());
    let (outcome, asked) = focus(
        &session(SessionClientKind::Cli),
        Some(TabRoute::NoTab(reason.clone())),
        false,
        false,
        false,
        reason.clone(),
    );

    assert_eq!(
        outcome,
        FocusOutcome {
            raised: false,
            tab: reason.clone()
        }
    );
    assert_eq!(
        asked,
        [
            Asked::Raise { every_window: true },
            Asked::Follow(TabRoute::NoTab(reason))
        ]
    );
}

/// No application holds the session: nothing is raised and nothing is asked.
#[test]
fn with_no_application_nothing_is_raised_or_asked() {
    let (outcome, asked) = focus(
        &session(SessionClientKind::Cli),
        None,
        true,
        true,
        true,
        TabFocusAttempt::Asked,
    );

    assert_eq!(
        outcome,
        FocusOutcome {
            raised: false,
            tab: TabFocusAttempt::Unaddressable
        }
    );
    assert!(asked.is_empty());
}

/// A tab that is gone raises nothing: the window that came forward would be one nobody asked
/// for.
#[test]
fn a_gone_tab_raises_nothing() {
    let gone = TabFocusAttempt::Gone("Ghostty has no tab for it".to_owned());
    let (outcome, asked) = focus(
        &session(SessionClientKind::Cli),
        Some(TabRoute::NoTab(gone.clone())),
        false,
        false,
        true,
        TabFocusAttempt::Asked,
    );

    assert_eq!(
        outcome,
        FocusOutcome {
            raised: false,
            tab: gone
        }
    );
    assert!(asked.is_empty());
}

/// A waiting chat in a desktop client is opened by its link alone, whether the client is told
/// by the session's host or by the application; the application is never raised on its own.
#[test]
fn a_waiting_chat_in_a_desktop_client_is_opened_by_its_link_alone() {
    let link = TabRoute::DesktopClient("codex://threads/test-thread".to_owned());
    for (client_kind, desktop_application) in [
        (SessionClientKind::Desktop, false),
        (SessionClientKind::Cli, true),
    ] {
        let (outcome, asked) = focus(
            &session(client_kind),
            Some(link.clone()),
            true,
            desktop_application,
            true,
            TabFocusAttempt::Missing("No handler".to_owned()),
        );

        assert_eq!(
            outcome,
            FocusOutcome {
                raised: false,
                tab: TabFocusAttempt::Missing("No handler".to_owned())
            },
            "{client_kind:?}"
        );
        assert_eq!(asked, [Asked::Follow(link.clone())], "{client_kind:?}");
    }
}

/// Without the beacon's demand, or outside a desktop client, the link is one route among the
/// others: the host is raised first.
#[test]
fn only_the_beacon_in_a_desktop_client_skips_the_raise() {
    let link = TabRoute::DesktopClient("claude://code/continue?session=local_test".to_owned());
    for (client_kind, require_desktop_link, desktop_application) in [
        (SessionClientKind::Desktop, false, true),
        (SessionClientKind::Cli, true, false),
    ] {
        let (outcome, asked) = focus(
            &session(client_kind),
            Some(link.clone()),
            require_desktop_link,
            desktop_application,
            true,
            TabFocusAttempt::Asked,
        );

        assert!(outcome.raised, "{client_kind:?}");
        assert_eq!(
            asked,
            [
                Asked::Raise {
                    every_window: false
                },
                Asked::Follow(link.clone())
            ],
            "{client_kind:?}"
        );
    }
}

/// The beacon's route that is not a chat link opens nothing: a terminal is not asked
/// for a chat, and the reason a route has none is kept.
#[test]
fn the_beacon_opens_only_a_chat_link() {
    for route in [ghostty(), TabRoute::Window { window_id: 7 }] {
        let (outcome, asked) = focus(
            &session(SessionClientKind::Desktop),
            Some(route.clone()),
            true,
            false,
            true,
            TabFocusAttempt::Asked,
        );

        assert_eq!(
            outcome,
            FocusOutcome {
                raised: false,
                tab: TabFocusAttempt::Unaddressable
            },
            "{route:?}"
        );
        assert!(asked.is_empty(), "{route:?}");
    }
    let gone = TabFocusAttempt::Gone("the chat is archived".to_owned());
    let (outcome, asked) = focus(
        &session(SessionClientKind::Desktop),
        Some(TabRoute::NoTab(gone.clone())),
        true,
        false,
        true,
        TabFocusAttempt::Asked,
    );
    assert_eq!(
        outcome,
        FocusOutcome {
            raised: false,
            tab: gone
        }
    );
    assert!(asked.is_empty());
}

/// The plan is the whole of the decision: a shell that takes the steps itself has nothing left to
/// choose.
#[test]
fn a_plan_raises_opens_a_link_or_says_why_not() {
    let desktop = Some(SessionClientKind::Desktop);
    let cli = Some(SessionClientKind::Cli);
    let link = TabRoute::DesktopClient("claude://x".to_owned());
    let gone = TabRoute::NoTab(TabFocusAttempt::Gone("no tab".to_owned()));
    let none = TabRoute::NoTab(TabFocusAttempt::Unaddressable);
    let raise = |every_window| FocusPlan::Raise { every_window };
    let nothing = |tab| FocusPlan::Nothing(tab);

    assert_eq!(focus_plan(cli, &ghostty(), false, false), raise(false));
    assert_eq!(focus_plan(desktop, &link, false, false), raise(false));
    assert_eq!(focus_plan(cli, &none, false, false), raise(true));
    assert_eq!(
        focus_plan(cli, &gone, false, false),
        nothing(TabFocusAttempt::Gone("no tab".to_owned()))
    );
    assert_eq!(focus_plan(desktop, &link, true, false), FocusPlan::OpenLink);
    assert_eq!(focus_plan(cli, &link, true, true), FocusPlan::OpenLink);
    assert_eq!(focus_plan(cli, &ghostty(), true, false), raise(false));
    for route in [&none, &ghostty()] {
        assert_eq!(
            focus_plan(desktop, route, true, false),
            nothing(TabFocusAttempt::Unaddressable)
        );
    }
}
