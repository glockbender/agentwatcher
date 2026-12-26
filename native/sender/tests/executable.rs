//! The executable itself, run the way an agent runs a hook: arguments, a payload on its input,
//! and something listening where the app would.
//!
//! The listener is real on both systems — a Unix socket, or a named pipe served by PowerShell,
//! which every Windows has. Only the half for the system the tests run on is compiled, so a
//! run on one system says nothing about the other.

use std::io::{Read, Write};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use agent_watch_core::{AgentSource, HookIngressRequest, JsonValue};

/// Longer than anything here takes on a loaded machine; a test that reaches it has failed.
const PATIENCE: Duration = Duration::from_secs(30);

/// The first PowerShell of a machine loads .NET from disk, and several tests start one at once:
/// on GitHub's Windows runner 30 seconds were not enough.
#[cfg(windows)]
const POWERSHELL_PATIENCE: Duration = Duration::from_secs(120);

/// How long a sender told to wait 300 ms may take before it is gone, starting and stopping the
/// process included. Generous on purpose: a busy machine can take seconds to start a process,
/// and what this is here to catch is a wait that does not end with its limit, which takes far
/// longer than this.
const GONE_WITHIN: Duration = Duration::from_secs(10);

/// A name no other test and no other run of these tests is using.
fn unique_name() -> String {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    format!(
        "aw-test-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    )
}

// MARK: - Something listening where the app would

/// Listens where the app would and hands over each message it was sent, in order.
struct Listener {
    endpoint: String,
    messages: mpsc::Receiver<Vec<u8>>,
    #[cfg(windows)]
    server: Child,
    #[cfg(unix)]
    directory: std::path::PathBuf,
}

impl Listener {
    fn next_message(&self) -> Vec<u8> {
        self.messages
            .recv_timeout(PATIENCE)
            .expect("nothing was sent to the listener")
    }

    fn next_request(&self) -> HookIngressRequest {
        let message = self.next_message();
        assert_eq!(message.last(), Some(&b'\n'), "a message ends its line");
        HookIngressRequest::from_message(&message).expect("a request the app can read")
    }
}

#[cfg(windows)]
impl Listener {
    /// Serves `connections` clients one after another on a pipe with a single instance, so a
    /// second client finds it busy while the first is being read.
    fn start(connections: usize) -> Self {
        Self::start_reading_after(connections, Duration::ZERO)
    }

    /// As `start`, but each client is read only `late` after it connected, as by an app busy
    /// with something else.
    fn start_reading_after(connections: usize, late: Duration) -> Self {
        use std::io::{BufRead, BufReader};

        let late = late.as_millis();
        let name = unique_name();
        // One line, fed to PowerShell on its input: no file to write and no quoting to get
        // wrong. Each message is printed as hexadecimal, which no console encoding can bend.
        let script = format!(
            "$p = New-Object System.IO.Pipes.NamedPipeServerStream('{name}', \
             [System.IO.Pipes.PipeDirection]::In, 1); \
             [Console]::Out.WriteLine('ready'); \
             for ($i = 0; $i -lt {connections}; $i++) {{ \
             $p.WaitForConnection(); Start-Sleep -Milliseconds {late}; \
             $m = New-Object System.IO.MemoryStream; $p.CopyTo($m); \
             [Console]::Out.WriteLine('message ' + [BitConverter]::ToString($m.ToArray())); \
             $p.Disconnect() }}\n"
        );
        let mut server = Command::new("powershell.exe")
            .args(["-NoLogo", "-NoProfile", "-NonInteractive", "-Command", "-"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("PowerShell starts");
        server
            .stdin
            .take()
            .unwrap()
            .write_all(script.as_bytes())
            .unwrap();

        let (found, lines) = mpsc::channel();
        let output = BufReader::new(server.stdout.take().unwrap());
        thread::spawn(move || {
            for line in output.lines().map_while(Result::ok) {
                if found.send(line).is_err() {
                    break;
                }
            }
        });
        // The pipe exists from the moment the server object does, and that is when it says so.
        assert_eq!(
            lines
                .recv_timeout(POWERSHELL_PATIENCE)
                .expect("the pipe was created"),
            "ready"
        );

        let (decoded, messages) = mpsc::channel();
        thread::spawn(move || {
            for line in lines {
                let hex = line.strip_prefix("message ").expect("a message line");
                let bytes = hex
                    .split('-')
                    .filter(|byte| !byte.is_empty())
                    .map(|byte| u8::from_str_radix(byte, 16).expect("a byte"))
                    .collect();
                if decoded.send(bytes).is_err() {
                    break;
                }
            }
        });
        Self {
            endpoint: format!(r"\\.\pipe\{name}"),
            messages,
            server,
        }
    }

    /// Connects as a client would and keeps the connection, so the test decides when it ends.
    fn connect(&self) -> impl Write {
        std::fs::OpenOptions::new()
            .write(true)
            .open(&self.endpoint)
            .expect("the pipe takes a client")
    }
}

#[cfg(unix)]
impl Listener {
    fn start(connections: usize) -> Self {
        Self::start_reading_after(connections, Duration::ZERO)
    }

    fn start_reading_after(connections: usize, late: Duration) -> Self {
        use std::os::unix::net::UnixListener;

        let directory = std::env::temp_dir().join(unique_name());
        std::fs::create_dir(&directory).unwrap();
        let path = directory.join("agent-watch.sock");
        let listener = UnixListener::bind(&path).expect("a socket to listen on");

        let (received, messages) = mpsc::channel();
        thread::spawn(move || {
            for _ in 0..connections {
                let Ok((mut client, _)) = listener.accept() else {
                    break;
                };
                thread::sleep(late);
                let mut message = Vec::new();
                let _ = client.read_to_end(&mut message);
                if received.send(message).is_err() {
                    break;
                }
            }
        });
        Self {
            endpoint: path.to_str().expect("a Unicode path").to_owned(),
            messages,
            directory,
        }
    }

    fn connect(&self) -> impl Write {
        std::os::unix::net::UnixStream::connect(&self.endpoint).expect("the socket takes a client")
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        #[cfg(windows)]
        {
            let _ = self.server.kill();
            let _ = self.server.wait();
        }
        #[cfg(unix)]
        {
            let _ = std::fs::remove_dir_all(&self.directory);
        }
    }
}

/// Somewhere nothing listens, in the spelling this system's channel takes.
fn nowhere() -> String {
    if cfg!(windows) {
        format!(r"\\.\pipe\{}", unique_name())
    } else {
        std::env::temp_dir()
            .join(unique_name())
            .to_str()
            .unwrap()
            .to_owned()
    }
}

// MARK: - Running the sender

struct Run {
    status: ExitStatus,
    output: Vec<u8>,
    errors: Vec<u8>,
    took: Duration,
}

impl Run {
    /// What a hook owes the agent whatever happened: success, and not a word.
    fn assert_quiet_success(&self) {
        assert!(self.status.success(), "ended with {}", self.status);
        assert_eq!(
            String::from_utf8_lossy(&self.output),
            "",
            "wrote to its output"
        );
        assert_eq!(
            String::from_utf8_lossy(&self.errors),
            "",
            "wrote to its errors"
        );
    }
}

enum Input<'a> {
    /// Written and closed, as an agent does.
    Closed(&'a [u8]),
    /// Written and left open: an agent that never ends its hook's input.
    LeftOpen(&'a [u8]),
}

fn start_sender(arguments: &[&str]) -> Child {
    Command::new(env!("CARGO_BIN_EXE_agent-watch-send"))
        .args(arguments)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("the sender starts")
}

fn finish(mut sender: Child, started: Instant) -> Run {
    let status = loop {
        if let Some(status) = sender.try_wait().unwrap() {
            break status;
        }
        if started.elapsed() > PATIENCE {
            let _ = sender.kill();
            panic!("the sender did not end");
        }
        thread::sleep(Duration::from_millis(2));
    };
    let took = started.elapsed();
    let mut output = Vec::new();
    let mut errors = Vec::new();
    sender
        .stdout
        .take()
        .unwrap()
        .read_to_end(&mut output)
        .unwrap();
    sender
        .stderr
        .take()
        .unwrap()
        .read_to_end(&mut errors)
        .unwrap();
    Run {
        status,
        output,
        errors,
        took,
    }
}

fn run_sender(arguments: &[&str], input: &Input) -> Run {
    let started = Instant::now();
    let mut sender = start_sender(arguments);
    let mut writer = sender.stdin.take().unwrap();
    let (Input::Closed(bytes) | Input::LeftOpen(bytes)) = input;
    // A sender that has already ended — over its arguments, say — is not there to be written
    // to; that is its answer, not a failure of the test.
    let _ = writer.write_all(bytes);
    let held = match input {
        Input::Closed(_) => {
            drop(writer);
            None
        }
        Input::LeftOpen(_) => Some(writer),
    };
    let run = finish(sender, started);
    drop(held);
    run
}

/// Shows that the sender sent nothing: the first thing the listener hears is this test.
fn assert_nothing_was_sent(listener: &Listener) {
    let mut probe = listener.connect();
    probe.write_all(b"probe").unwrap();
    drop(probe);
    assert_eq!(listener.next_message(), b"probe");
}

fn field<'a>(request: &'a HookIngressRequest, name: &str) -> Option<&'a JsonValue> {
    request.payload.as_object().unwrap().get(name)
}

/// The time a case that waits for a delivery gives the sender. Its default of 100 ms covers the
/// read of its input and the delivery, and a loaded machine misses it: the sender then ends
/// quietly, as it should, and the listener waits in vain.
const DELIVERY_MS: &str = "5000";

// MARK: - The cases

#[test]
fn ends_quietly_when_nothing_listens() {
    let nowhere = nowhere();
    let run = run_sender(
        &[
            "--source",
            "codex",
            "--event",
            "SessionStart",
            "--socket",
            &nowhere,
        ],
        &Input::Closed(br#"{"session_id":"session"}"#),
    );

    run.assert_quiet_success();
}

#[test]
fn redacts_the_payload_before_sending_it() {
    let listener = Listener::start(1);
    let run = run_sender(
        &[
            "--source",
            "claude",
            "--event",
            "UserPromptSubmit",
            "--socket",
            &listener.endpoint,
            "--timeout-ms",
            DELIVERY_MS,
        ],
        &Input::Closed(br#"{"session_id":"session-secret","prompt":"private prompt"}"#),
    );

    run.assert_quiet_success();
    let message = listener.next_message();
    let text = String::from_utf8(message.clone()).unwrap();
    assert!(!text.contains("session-secret"));
    assert!(!text.contains("private prompt"));
    assert_eq!(text.matches('\n').count(), 1, "one line");
    let request = HookIngressRequest::from_message(&message).unwrap();
    assert_eq!(request.source, AgentSource::Claude);
    assert_eq!(request.declared_event, "UserPromptSubmit");
    assert_eq!(
        field(&request, "prompt"),
        Some(&JsonValue::string("<redacted>"))
    );
    assert!(
        field(&request, "session_id")
            .and_then(JsonValue::as_str)
            .is_some_and(|label| label.starts_with("id_"))
    );
}

/// A subagent's tool call reaches the app and says whose it is, by a label.
#[test]
fn delivers_a_subagents_call_and_names_the_subagent_by_a_label() {
    let listener = Listener::start(1);
    let run = run_sender(
        &[
            "--source",
            "claude",
            "--event",
            "PreToolUse",
            "--socket",
            &listener.endpoint,
            "--timeout-ms",
            DELIVERY_MS,
        ],
        &Input::Closed(
            br#"{"session_id":"session","agent_id":"agent-a","agent_type":"general-purpose","tool_use_id":"tool","tool_name":"Bash","transcript_path":"/tmp/projects/p/session.jsonl"}"#,
        ),
    );

    run.assert_quiet_success();
    let request = listener.next_request();
    let agent = field(&request, "agent_id").and_then(JsonValue::as_str);
    assert!(agent.is_some_and(|label| label.starts_with("id_")));
    assert_ne!(agent, Some("agent-a"));
    assert_eq!(
        field(&request, "tool_name"),
        Some(&JsonValue::string("Bash"))
    );
}

#[test]
fn delivers_the_background_flag_without_the_command_it_sat_next_to() {
    let listener = Listener::start(1);
    let run = run_sender(
        &[
            "--source",
            "claude",
            "--event",
            "PreToolUse",
            "--socket",
            &listener.endpoint,
            "--timeout-ms",
            DELIVERY_MS,
        ],
        &Input::Closed(
            br#"{"session_id":"session","tool_use_id":"call","tool_name":"Bash","tool_input":{"command":"tail -f /var/log/secret.log","run_in_background":true}}"#,
        ),
    );

    run.assert_quiet_success();
    let message = listener.next_message();
    let text = String::from_utf8(message.clone()).unwrap();
    assert!(!text.contains("secret.log"), "the command must not cross");
    assert!(!text.contains("tail -f"), "the command must not cross");
    assert_eq!(
        HookIngressRequest::from_message(&message)
            .unwrap()
            .tool_runs_in_background,
        Some(true)
    );
}

/// An installation older than the status line's removal still runs the sender for it.
#[test]
fn an_old_status_line_invocation_ends_without_sending() {
    let listener = Listener::start(1);
    let run = run_sender(
        &[
            "--source",
            "claude",
            "--event",
            "StatusLine",
            "--socket",
            &listener.endpoint,
        ],
        &Input::Closed(
            br#"{"session_id":"old-session","context_window":{"used_percentage":42.5}}"#,
        ),
    );

    run.assert_quiet_success();
    assert_nothing_was_sent(&listener);
}

#[test]
fn a_command_line_it_does_not_understand_ends_without_sending() {
    let listener = Listener::start(1);
    for arguments in [
        vec!["--source", "claude", "--event"],
        vec!["--source", "gemini", "--event", "Stop"],
        vec!["--source", "claude", "--event", "Stop", "--timeout-ms", "0"],
        vec!["claude", "Stop"],
        vec![],
    ] {
        let mut arguments = arguments;
        arguments.extend(["--socket", listener.endpoint.as_str()]);
        let run = run_sender(&arguments, &Input::Closed(br#"{"session_id":"session"}"#));

        run.assert_quiet_success();
    }
    assert_nothing_was_sent(&listener);
}

#[test]
fn an_input_that_is_not_one_json_object_ends_without_sending() {
    let listener = Listener::start(1);
    let too_long = format!(r#"{{"prompt":"{}"}}"#, "a".repeat(1_048_576));
    for input in [
        b"".as_slice(),
        b"not json at all",
        br#"["session"]"#,
        br#"{"session_id":"session"} trailing"#,
        too_long.as_bytes(),
    ] {
        let run = run_sender(
            &[
                "--source",
                "claude",
                "--event",
                "Stop",
                "--socket",
                &listener.endpoint,
            ],
            &Input::Closed(input),
        );

        run.assert_quiet_success();
    }
    assert_nothing_was_sent(&listener);
}

/// The largest input it takes is a megabyte, and that much does arrive.
#[test]
fn takes_an_input_of_exactly_the_limit() {
    let listener = Listener::start(1);
    let frame = r#"{"session_id":"session","prompt":""}"#;
    let input = format!(
        r#"{{"session_id":"session","prompt":"{}"}}"#,
        "a".repeat(1_048_576 - frame.len())
    );
    assert_eq!(input.len(), 1_048_576);

    let run = run_sender(
        &[
            "--source",
            "claude",
            "--event",
            "UserPromptSubmit",
            "--socket",
            &listener.endpoint,
            "--timeout-ms",
            "5000",
        ],
        &Input::Closed(input.as_bytes()),
    );

    run.assert_quiet_success();
    assert_eq!(listener.next_request().declared_event, "UserPromptSubmit");
}

/// An agent that never closes the hook's input must not keep the hook alive: the sender
/// waits as long as it was told to and ends as it always does.
#[test]
fn an_input_left_open_does_not_keep_it_alive() {
    let listener = Listener::start(1);
    let run = run_sender(
        &[
            "--source",
            "claude",
            "--event",
            "Stop",
            "--socket",
            &listener.endpoint,
            "--timeout-ms",
            "300",
        ],
        &Input::LeftOpen(br#"{"session_id":"session"}"#),
    );

    run.assert_quiet_success();
    assert!(
        run.took >= Duration::from_millis(300),
        "gave up after {:?}",
        run.took
    );
    assert!(run.took < GONE_WITHIN, "still there after {:?}", run.took);
    assert_nothing_was_sent(&listener);
}

/// An app that reads a while after the hook connected still gets the event, if it reads within
/// the hook's time. The pipe this test serves has no buffer, as a `NamedPipeServerStream` has by
/// default: the write is taken only when it is read, and the sender waits for that.
#[test]
fn an_app_that_reads_late_still_gets_the_event() {
    let listener = Listener::start_reading_after(1, Duration::from_millis(500));
    let run = run_sender(
        &[
            "--source",
            "claude",
            "--event",
            "Stop",
            "--socket",
            &listener.endpoint,
            "--timeout-ms",
            DELIVERY_MS,
        ],
        &Input::Closed(br#"{"session_id":"session"}"#),
    );

    run.assert_quiet_success();
    assert_eq!(listener.next_request().declared_event, "Stop");
}

/// A pipe that never becomes free must not keep the hook alive either: this test is the
/// client that holds its only instance for as long as the sender is trying.
#[cfg(windows)]
#[test]
fn a_pipe_that_stays_busy_is_given_up_on_in_time() {
    let listener = Listener::start(1);
    let held = listener.connect();

    let run = run_sender(
        &[
            "--source",
            "claude",
            "--event",
            "Stop",
            "--socket",
            &listener.endpoint,
            "--timeout-ms",
            "300",
        ],
        &Input::Closed(br#"{"session_id":"session"}"#),
    );

    run.assert_quiet_success();
    assert!(
        run.took >= Duration::from_millis(300),
        "gave up after {:?}",
        run.took
    );
    assert!(run.took < GONE_WITHIN, "still there after {:?}", run.took);
    drop(held);
    assert_eq!(listener.next_message(), b"", "only the test's own client");
}

/// Two hooks at once: the pipe serves one client per instance, and the second is told it is
/// busy. Its event must arrive once the first has been read, not be lost.
#[cfg(windows)]
#[test]
fn a_busy_pipe_is_tried_again_until_it_is_free() {
    let listener = Listener::start(2);
    let mut first = listener.connect();
    first.write_all(b"first").unwrap();

    let started = Instant::now();
    let mut sender = start_sender(&[
        "--source",
        "claude",
        "--event",
        "Stop",
        "--socket",
        &listener.endpoint,
        "--timeout-ms",
        "20000",
    ]);
    let mut input = sender.stdin.take().unwrap();
    input.write_all(br#"{"session_id":"session"}"#).unwrap();
    drop(input);
    // Long enough for the sender to have started and met the busy pipe.
    thread::sleep(Duration::from_millis(500));
    assert!(
        sender.try_wait().unwrap().is_none(),
        "the sender gave up on a busy pipe"
    );
    drop(first);

    finish(sender, started).assert_quiet_success();
    assert_eq!(listener.next_message(), b"first");
    assert_eq!(listener.next_request().declared_event, "Stop");
}

/// Only a pipe on this machine is written to: under any other name the argument would be a
/// file to write a session into, or another machine to send it to.
#[cfg(windows)]
#[test]
fn writes_to_nothing_that_is_not_a_local_pipe() {
    let file = std::env::temp_dir().join(unique_name());
    std::fs::write(&file, b"untouched").unwrap();

    // Windows resolves `..` under `\\.\`, so a name that climbs out of the pipe namespace is
    // the file again, spelled so that it starts like a pipe.
    let climbing_out = format!(r"\\.\pipe\..\{}", file.to_str().unwrap());
    let climbing_out_with_slashes = climbing_out.replace('\\', "/");
    for endpoint in [
        file.to_str().unwrap(),
        climbing_out.as_str(),
        climbing_out_with_slashes.as_str(),
        r"\\.\pipe\",
        r"\\.\pipe\agent-watch\inner",
        r"\\elsewhere\pipe\agent-watch",
    ] {
        let run = run_sender(
            &[
                "--source", "claude", "--event", "Stop", "--socket", endpoint,
            ],
            &Input::Closed(br#"{"session_id":"session"}"#),
        );

        run.assert_quiet_success();
    }
    assert_eq!(std::fs::read(&file).unwrap(), b"untouched");
    let _ = std::fs::remove_file(&file);
}

/// A second copy of the app asks the first to show itself with the core's control message,
/// nothing an agent wrote in it (ADR-0047).
#[test]
fn a_second_copy_asks_the_first_to_show_itself() {
    let listener = Listener::start(1);
    assert!(agent_watch_sender::request_reveal_existing_instance(
        &listener.endpoint
    ));
    let request = listener.next_request();
    assert!(agent_watch_core::wire::control::is_reveal_existing_instance(&request));
}

/// With no first copy listening, the request gives up after the retry window, as Swift's does.
#[test]
fn a_second_copy_stops_asking_when_nothing_listens() {
    let started = Instant::now();
    assert!(!agent_watch_sender::request_reveal_existing_instance(
        &nowhere()
    ));
    let waited = started.elapsed();
    assert!(waited >= agent_watch_sender::REVEAL_RETRY, "{waited:?}");
    assert!(waited < agent_watch_sender::REVEAL_RETRY * 4, "{waited:?}");
}
