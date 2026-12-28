//! Which `codex` in a terminal a click on a thread of the background server may go to.

use agent_watch_core::codex_clients::{CodexProgram, clients_of};
use agent_watch_core::{AgentSource, SessionPhase, SessionSnapshot, label_for_raw_identifier};

const THREAD: &str = "019b4a52-0b1c-7d10-9a55-1c2d3e4f5061";

fn program(process_id: i32, folder: &str, words: &[&str]) -> CodexProgram {
    CodexProgram {
        process_id,
        arguments: std::iter::once("codex")
            .chain(words.iter().copied())
            .map(str::to_owned)
            .collect(),
        working_directory: Some(folder.to_owned()),
    }
}

fn thread(phase: SessionPhase) -> SessionSnapshot {
    let id = SessionSnapshot::id_for(AgentSource::Codex, &label_for_raw_identifier(THREAD));
    let mut thread =
        SessionSnapshot::new(&id, AgentSource::Codex, 0, crate::support::moment(1_000));
    thread.phase = phase;
    thread
}

fn clients(folder: Option<&str>, programs: &[CodexProgram]) -> Vec<i32> {
    clients_of(&thread(SessionPhase::Idle), folder, programs)
}

#[test]
fn a_closed_thread_is_shown_only_by_a_client_that_names_it() {
    let closed = thread(SessionPhase::SessionClosed);
    let beside = program(10, "/p/alpha", &[]);
    let resumed = program(11, "/p/alpha", &["resume", THREAD]);
    assert!(clients_of(&closed, Some("/p/alpha"), std::slice::from_ref(&beside)).is_empty());
    assert_eq!(
        clients_of(&closed, Some("/p/alpha"), &[beside, resumed]),
        [11]
    );
}

#[test]
fn a_thread_is_shown_by_the_clients_started_in_its_folder() {
    let programs = [
        program(10, "/p/alpha", &["Tidy the notes"]),
        program(11, "/p/beta", &[]),
        program(12, "/p/alpha", &["--model", "gpt-5.5"]),
    ];
    assert_eq!(clients(Some("/p/alpha"), &programs), [10, 12]);
    assert_eq!(clients(Some("/p/beta/"), &programs), [11]);
    assert!(clients(Some("/p/gamma"), &programs).is_empty());
    assert!(clients(None, &programs).is_empty());
}

/// Measured on Codex 0.179.0: a client started with `-C` stays in the folder it was started in.
#[test]
fn a_folder_named_to_the_client_is_the_threads_and_its_own_is_not() {
    let programs = [
        program(10, "/p/work", &["-C", "/p/alpha"]),
        program(11, "/p/work", &["--cd", "../alpha", "go"]),
        program(12, "/p/work", &["--cd=/p/./alpha/"]),
        program(13, "/p/work", &["-C/p/alpha"]),
        program(14, "/p/alpha", &["-C", "/p/beta"]),
        program(15, "/p/work", &["-C=/p/alpha"]),
    ];
    assert_eq!(clients(Some("/p/alpha"), &programs), [10, 11, 12, 13, 15]);
    assert!(clients(Some("/p/work"), &programs).is_empty());
}

#[test]
fn a_client_asked_to_resume_the_thread_is_the_only_answer() {
    let programs = [
        program(10, "/p/alpha", &[]),
        program(11, "/p/beta", &["resume", THREAD]),
        program(12, "/p/alpha", &["fork", THREAD]),
        program(
            13,
            "/p/alpha",
            &["resume", "019b4a52-0000-7d10-9a55-1c2d3e4f5061"],
        ),
    ];
    assert_eq!(clients(Some("/p/alpha"), &programs), [11]);
    assert_eq!(clients(None, &programs), [11], "with no folder known too");
}

/// They run no thread of the server: a run without a window, a program that holds its own thread,
/// the server itself.
#[test]
fn a_codex_that_is_no_client_is_never_an_answer() {
    let programs = [
        program(10, "/p/alpha", &["exec", "go"]),
        program(11, "/p/alpha", &["--no-daemon"]),
        program(12, "/p/alpha", &["-c", "model=x"]),
        program(13, "/p/alpha", &["--config=model=x"]),
        program(14, "/p/alpha", &["app-server", "--managed-daemon"]),
        program(15, "/p/alpha", &["mcp-server"]),
        program(16, "/p/alpha", &["exec the plan"]),
        program(17, "/p/alpha", &["-a", "never", "exec", "go"]),
        program(18, "/p/alpha", &["e", "go"]),
        program(19, "/p/alpha", &["-cmodel=x"]),
        program(20, "/p/alpha", &["--remote", "unix:///p/other.sock"]),
        program(21, "/p/alpha", &["sandbox", "make"]),
    ];
    assert_eq!(clients(Some("/p/alpha"), &programs), [16]);
}

/// After `/new` in it the client shows a thread that no argument names.
#[test]
fn a_client_that_resumed_another_thread_still_counts_for_its_folder() {
    let other = "019b4a52-0000-7d10-9a55-1c2d3e4f5061";
    let programs = [
        program(10, "/p/alpha", &["resume", other]),
        program(11, "/p/alpha", &[]),
    ];
    assert_eq!(clients(Some("/p/alpha"), &programs), [10, 11]);
}

#[test]
fn a_program_whose_folder_is_unknown_is_left_out() {
    let mut unknown = program(10, "/p/alpha", &["-C", "alpha"]);
    unknown.working_directory = None;
    let mut silent = program(11, "/p/alpha", &[]);
    silent.working_directory = None;
    assert!(clients(Some("/p/alpha"), &[unknown, silent]).is_empty());
}
