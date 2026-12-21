//! The channel server on this machine, with the sender's own delivery as its client.
#![cfg(windows)]

use std::io::Write;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::time::Duration;

use agent_watch_core::{AgentSource, JsonValue, RedactedRequest, SessionFacts};
use agent_watch_sender::channel::{DeliveryError, deliver};
use agent_watch_windows::channel::{
    ListenError, MAXIMUM_MESSAGE_BYTE_COUNT, Received, Server, current_account_sid,
    descriptor_as_read, pipe_descriptor,
};

/// A name of this test run's own, so runs and cases never meet.
fn unique_name() -> String {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    format!(
        r"\\.\pipe\agent-watch-test-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    )
}

fn listen(name: &str) -> (Server, Receiver<Received>) {
    let (sent, received) = mpsc::channel();
    let server = Server::start(name, move |request| {
        let _ = sent.send(request);
    })
    .expect("the pipe is created");
    (server, received)
}

fn request(session: &str) -> RedactedRequest {
    let payload = JsonValue::object([
        ("session_id", JsonValue::string(session)),
        ("hook_event_name", JsonValue::string("Stop")),
    ]);
    RedactedRequest::make(
        AgentSource::Claude,
        "Stop",
        &payload,
        SessionFacts::default(),
    )
    .expect("a request")
}

fn line(request: &RedactedRequest) -> Vec<u8> {
    let mut message = request.to_message().unwrap();
    assert_eq!(message.pop(), Some(b'\n'));
    message
}

const WAIT: Duration = Duration::from_secs(5);

#[test]
fn a_request_the_sender_delivers_arrives_whole() {
    let name = unique_name();
    let (_server, received) = listen(&name);
    let sent = request("one");
    deliver(&sent, &name, Duration::from_millis(500)).expect("delivered");
    assert_eq!(
        received.recv_timeout(WAIT),
        Ok(Received::Message(line(&sent)))
    );
}

/// Every hook of a turn may fire at once, and a sender lives about a millisecond: none of them
/// may find the pipe without a free instance.
#[test]
fn many_senders_at_once_all_arrive() {
    const SENDERS: usize = 64;
    let name = unique_name();
    let (_server, received) = listen(&name);
    let senders: Vec<_> = (0..SENDERS)
        .map(|index| {
            let name = name.clone();
            std::thread::spawn(move || {
                deliver(
                    &request(&format!("s{index}")),
                    &name,
                    Duration::from_secs(2),
                )
            })
        })
        .collect();
    for sender in senders {
        assert_eq!(sender.join().unwrap(), Ok(()));
    }
    let mut messages = 0;
    while let Ok(request) = received.recv_timeout(WAIT) {
        assert!(matches!(request, Received::Message(_)), "{request:?}");
        messages += 1;
        if messages == SENDERS {
            break;
        }
    }
    assert_eq!(messages, SENDERS);
}

#[test]
fn a_second_server_on_the_name_is_told_it_is_taken() {
    let name = unique_name();
    let (_first, _) = listen(&name);
    assert!(matches!(
        Server::start(&name, |_| {}),
        Err(ListenError::NameTaken)
    ));
}

#[test]
fn a_stopped_server_gives_its_name_back() {
    let name = unique_name();
    let (first, _) = listen(&name);
    drop(first);
    let (_second, received) = listen(&name);
    let sent = request("again");
    deliver(&sent, &name, Duration::from_millis(500)).expect("delivered");
    assert_eq!(
        received.recv_timeout(WAIT),
        Ok(Received::Message(line(&sent)))
    );
}

/// The descriptor names one account as owner and gives it alone full access, protected from
/// inheritance: no reading for everyone and no anonymous logon (ADR-0036).
#[test]
fn the_pipe_belongs_to_this_account_alone() {
    let name = unique_name();
    let (_server, received) = listen(&name);
    let account = current_account_sid().expect("an account");
    // Read back as the pipe's text is, where the built-in Administrator is `LA`, not its number.
    let expected = descriptor_as_read(&format!("O:{account}D:P(A;;FA;;;{account})"))
        .expect("the descriptor is written back");
    // The first connection takes the first instance, the second one made after it, which is
    // given no descriptor of its own.
    for _ in 0..2 {
        let read = (0..100).find_map(|_| {
            pipe_descriptor(&name).or_else(|| {
                std::thread::sleep(Duration::from_millis(10));
                None
            })
        });
        assert_eq!(read.as_deref(), Some(expected.as_str()));
        assert_eq!(received.recv_timeout(WAIT), Ok(Received::Empty));
    }
}

/// A client whose account the descriptor does not name is refused: here the pipe is open to
/// Local Service only, and this test's account is not it.
#[test]
fn an_account_the_pipe_is_not_open_to_is_refused() {
    let name = unique_name();
    let _server = Server::start_for(&name, "S-1-5-19", |_| {}).expect("the pipe is created");
    // Denied, not absent: the pipe is there and the system says this account may not open it.
    let opened = std::fs::OpenOptions::new().write(true).open(&name);
    assert_eq!(opened.err().and_then(|error| error.raw_os_error()), Some(5));
    assert_eq!(
        deliver(&request("refused"), &name, Duration::from_millis(300)),
        Err(DeliveryError::ConnectionFailed)
    );
}

/// A connection that says nothing is dropped at the read timeout, and the next one is served
/// meanwhile.
#[test]
fn a_silent_connection_neither_holds_the_pipe_nor_stays() {
    let name = unique_name();
    let (_server, received) = listen(&name);
    let silent = std::fs::OpenOptions::new().write(true).open(&name).unwrap();
    let sent = request("after");
    deliver(&sent, &name, Duration::from_millis(500)).expect("delivered");
    assert_eq!(
        received.recv_timeout(WAIT),
        Ok(Received::Message(line(&sent)))
    );
    assert_eq!(received.recv_timeout(WAIT), Ok(Received::TimedOut));
    drop(silent);
}

#[test]
fn a_request_past_the_bound_is_refused() {
    let name = unique_name();
    let (_server, received) = listen(&name);
    let writer = std::thread::spawn({
        let name = name.clone();
        move || {
            let mut pipe = std::fs::OpenOptions::new().write(true).open(&name).unwrap();
            // The server stops reading at the bound; what is left fails to write, and that is
            // the client's business.
            let _ = pipe.write_all(&vec![b'x'; MAXIMUM_MESSAGE_BYTE_COUNT + 2]);
        }
    });
    assert_eq!(received.recv_timeout(WAIT), Ok(Received::TooLarge));
    writer.join().unwrap();
}
