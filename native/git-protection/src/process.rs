use crate::system::{Caller, Group};
use std::io::{ErrorKind, Read};
use std::process::{Command, ExitStatus, Stdio};
use std::sync::mpsc::{self, RecvTimeoutError, SyncSender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

const MAX_OUTPUT: usize = 1024 * 1024;
/// How much of each stream a confirmed push keeps once it has printed `MAX_OUTPUT`.
const TAIL: usize = 128 * 1024;

#[derive(Clone)]
pub struct Cancellation {
    cancelled: Arc<Mutex<bool>>,
    caller: Option<Arc<Caller>>,
}

/// What `check` says once the deadline has passed.
pub const EXPIRED: &str = "The confirmation expired.";

impl Cancellation {
    pub fn new() -> Self {
        Self {
            cancelled: Arc::new(Mutex::new(false)),
            caller: None,
        }
    }

    /// Only an interactive shell command is tied to the invoking parent and output pipe.
    /// MCP has its own explicit request cancellation and connection lifecycle.
    pub fn for_command() -> Result<Self, String> {
        Ok(Self {
            caller: Some(Arc::new(Caller::watch()?)),
            ..Self::new()
        })
    }

    fn caller_gone(&self) -> bool {
        self.caller.as_ref().is_some_and(|caller| caller.gone())
    }

    #[cfg(any(test, feature = "mcp-fixture"))]
    pub fn cancel(&self) {
        *self
            .cancelled
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = true;
    }

    pub fn check(&self, deadline: Instant) -> Result<(), String> {
        if self.caller_gone() || *self.cancelled.lock().map_err(|_| "The request stopped.")? {
            Err("The request was cancelled.".into())
        } else if Instant::now() >= deadline {
            Err(EXPIRED.into())
        } else {
            Ok(())
        }
    }
}

pub struct Output {
    pub status: ExitStatus,
    pub stdout: String,
    pub stderr: String,
}

pub enum RunError {
    NotStarted(String),
    /// Git itself could not be started: the reason names the system error.
    SpawnFailed(String),
    /// Started, then stopped before it finished: the reason says why.
    Interrupted(String),
}

#[derive(Clone, Copy)]
enum Stream {
    Out,
    Err,
}

enum Piece {
    Bytes(Stream, Vec<u8>),
    Closed(Stream),
    Failed,
}

/// Reads one pipe on a thread of its own, so waiting for it is the same on every system.
/// A process outside the group that keeps the pipe open and silent keeps this thread waiting
/// after `collect` returns; its next write ends the thread.
fn pump(
    mut pipe: impl Read + Send + 'static,
    stream: Stream,
    pieces: SyncSender<Piece>,
) -> Result<(), String> {
    thread::Builder::new()
        .spawn(move || {
            let mut buffer = [0; 8192];
            loop {
                let piece = match pipe.read(&mut buffer) {
                    Ok(0) => Piece::Closed(stream),
                    Ok(count) => Piece::Bytes(stream, buffer[..count].to_vec()),
                    Err(error) if error.kind() == ErrorKind::Interrupted => continue,
                    Err(_) => Piece::Failed,
                };
                let last = !matches!(piece, Piece::Bytes(..));
                if pieces.send(piece).is_err() || last {
                    return;
                }
            }
        })
        .map(drop)
        .map_err(|_| "Git output could not be read.".into())
}

/// What becomes of output that is too long or no text.
#[derive(Clone, Copy, PartialEq)]
enum Keep {
    /// The command stops: its answer is read, and a part of it would mislead.
    All,
    /// The command goes on, and the end of its output is kept for people to read.
    Tail,
}

impl Keep {
    fn add(self, output: &mut Vec<u8>, bytes: &[u8]) -> Result<(), String> {
        output.extend_from_slice(bytes);
        if output.len() > MAX_OUTPUT {
            if self == Self::All {
                return Err("Git produced too much output.".into());
            }
            output.drain(..output.len() - TAIL);
        }
        Ok(())
    }

    fn text(self, output: Vec<u8>) -> Result<String, String> {
        match self {
            Self::All => String::from_utf8(output).map_err(|_| "Git returned invalid text.".into()),
            Self::Tail => Ok(String::from_utf8_lossy(&output).into_owned()),
        }
    }
}

pub fn run(
    command: &mut Command,
    cancel: &Cancellation,
    deadline: Instant,
    start_deadline: Instant,
) -> Result<Output, RunError> {
    start(command, cancel, deadline, start_deadline, Keep::All)
}

/// Runs a push the person has confirmed: nothing it prints may stop it halfway.
pub fn run_confirmed(
    command: &mut Command,
    cancel: &Cancellation,
    deadline: Instant,
    start_deadline: Instant,
) -> Result<Output, RunError> {
    start(command, cancel, deadline, start_deadline, Keep::Tail)
}

fn start(
    command: &mut Command,
    cancel: &Cancellation,
    deadline: Instant,
    start_deadline: Instant,
    keep: Keep,
) -> Result<Output, RunError> {
    let child = {
        // Starting Git and accepting cancellation are serialized; consent cannot
        // start another process after cancellation has already been observed.
        let cancelled = cancel
            .cancelled
            .lock()
            .map_err(|_| RunError::NotStarted("The request stopped.".into()))?;
        if *cancelled || cancel.caller_gone() || Instant::now() >= start_deadline {
            return Err(RunError::NotStarted(
                "The request was cancelled or expired.".into(),
            ));
        }
        command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        Group::spawn(command)
            .map_err(|error| RunError::SpawnFailed(format!("Git could not be started: {error}")))?
    };
    collect(child, cancel, deadline, keep).map_err(RunError::Interrupted)
}

fn collect(
    mut child: Group,
    cancel: &Cancellation,
    deadline: Instant,
    keep: Keep,
) -> Result<Output, String> {
    let stdout = child
        .child()
        .stdout
        .take()
        .ok_or("Git stdout is unavailable.")?;
    let stderr = child
        .child()
        .stderr
        .take()
        .ok_or("Git stderr is unavailable.")?;
    let (sender, pieces) = mpsc::sync_channel(16);
    pump(stdout, Stream::Out, sender.clone())?;
    pump(stderr, Stream::Err, sender)?;
    let mut out = Vec::new();
    let mut err = Vec::new();
    let (mut out_closed, mut err_closed) = (false, false);
    let mut status = None;
    loop {
        cancel.check(deadline)?;
        if status.is_none() {
            status = child
                .child()
                .try_wait()
                .map_err(|_| "Git could not be reaped.")?;
        }
        if let Some(status) = status.filter(|_| out_closed && err_closed) {
            return Ok(Output {
                status,
                stdout: keep.text(out)?,
                stderr: String::from_utf8_lossy(&err).into_owned(),
            });
        }
        if out_closed && err_closed {
            // Pipe closure can precede the exit status by one scheduler turn.
            thread::sleep(Duration::from_millis(2));
            continue;
        }
        // Wait for output or exit instead of waking 100 times a second during a human prompt.
        // A short bound also lets us notice parent loss and disconnected clients.
        let remaining = deadline.saturating_duration_since(Instant::now());
        match pieces.recv_timeout(remaining.min(Duration::from_millis(100))) {
            Ok(Piece::Bytes(Stream::Out, bytes)) => keep.add(&mut out, &bytes)?,
            Ok(Piece::Bytes(Stream::Err, bytes)) => keep.add(&mut err, &bytes)?,
            Ok(Piece::Closed(Stream::Out)) => out_closed = true,
            Ok(Piece::Closed(Stream::Err)) => err_closed = true,
            Ok(Piece::Failed) | Err(RecvTimeoutError::Disconnected) => {
                return Err("Git output could not be read.".into());
            }
            Err(RecvTimeoutError::Timeout) => {}
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::io::Write;
    use std::path::{Path, PathBuf};

    /// Names the part a started copy of this test binary plays; see `helper`.
    const ROLE: &str = "AGENT_WATCH_GIT_TEST_ROLE";

    /// A command that starts this test binary as a child in the role `role`. The children are
    /// programs, not shell scripts, so the same cases run on every system.
    pub(crate) fn helper_command(role: &str) -> Command {
        let mut command = Command::new(std::env::current_exe().unwrap());
        command
            .args([
                "--exact",
                "process::tests::helper",
                "--nocapture",
                "--quiet",
            ])
            .args(["--test-threads", "1"])
            .env(ROLE, role);
        command
    }

    /// Plays a child when the binary was started by `helper_command`, and passes otherwise.
    #[test]
    fn helper() {
        let Ok(role) = std::env::var(ROLE) else {
            return;
        };
        let (part, argument) = role.split_once(':').unwrap_or((role.as_str(), ""));
        let mut out = std::io::stdout();
        match part {
            "print" => out.write_all(argument.as_bytes()).unwrap(),
            // Floods its output and stays, so only being stopped ends it.
            "flood" => {
                let _lock = announce(Path::new(argument));
                let chunk = vec![b'x'; 64 * 1024];
                for _ in 0..40 {
                    let _ = out.write_all(&chunk);
                }
                std::thread::sleep(Duration::from_secs(30));
            }
            // As `flood` and `invalid`, but leaves, as a push that ends well does.
            "chatter" => {
                out.write_all(&vec![b'x'; 2 * MAX_OUTPUT]).unwrap();
                out.write_all(b"\xff\xfelast").unwrap();
            }
            "invalid" => out.write_all(&[0xff, 0xfe, 0xfd]).unwrap(),
            "sleep" => {
                let _lock = announce(Path::new(argument));
                std::thread::sleep(Duration::from_secs(30));
            }
            // Starts a sleeping child of its own that keeps this one's output, then sleeps or
            // leaves.
            "parent" | "leaver" => {
                let folder = Path::new(argument);
                #[expect(
                    clippy::zombie_processes,
                    reason = "the grandchild is left on purpose: the cases check who stops it"
                )]
                helper_command(&format!("sleep:{}", folder.join("grandchild").display()))
                    .stdin(Stdio::null())
                    .spawn()
                    .unwrap();
                // The grandchild runs before this one leaves, however slow the machine.
                pid(&folder.join("grandchild"));
                let _lock = announce(&folder.join("child"));
                if part == "parent" {
                    std::thread::sleep(Duration::from_secs(30));
                }
            }
            // Runs a `parent` the way the hook runs Git, and waits for it.
            "runner" => {
                let folder = Path::new(argument);
                let _ = run(
                    &mut helper_command(&format!("parent:{}", folder.display())),
                    &Cancellation::new(),
                    soon(),
                    soon(),
                );
            }
            // Watches the process that started it the way `push` does, and says so in files.
            "caller" => {
                let folder = Path::new(argument);
                let cancel = Cancellation::for_command().unwrap();
                publish(&folder.join("watching"), &std::process::id().to_string());
                let until = Instant::now() + Duration::from_secs(30);
                while Instant::now() < until {
                    if cancel.check(until).is_err() {
                        std::fs::write(folder.join("gone"), "").unwrap();
                        break;
                    }
                    thread::sleep(Duration::from_millis(20));
                }
            }
            // Watches like `caller` while a thread of its own is stuck writing to a full
            // output, and says whether every check still answered.
            "stuck" => {
                let folder = Path::new(argument);
                let cancel = Cancellation::for_command().unwrap();
                thread::spawn(|| {
                    let chunk = vec![b'x'; 64 * 1024];
                    let mut output = std::io::stdout();
                    while output.write_all(&chunk).is_ok() {}
                });
                thread::sleep(Duration::from_millis(500));
                let until = Instant::now() + Duration::from_secs(2);
                let mut answer = "listening";
                while Instant::now() < until {
                    if cancel.check(until + Duration::from_secs(60)).is_err() {
                        answer = "gone";
                    }
                    thread::sleep(Duration::from_millis(20));
                }
                publish(&folder.join("answered"), answer);
            }
            // Starts a `caller` and sleeps, so the case can end the caller's parent.
            "middle" => {
                #[expect(
                    clippy::zombie_processes,
                    reason = "the case kills this process; the caller must notice on its own"
                )]
                helper_command(&format!("caller:{argument}"))
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .spawn()
                    .unwrap();
                std::thread::sleep(Duration::from_secs(30));
            }
            _ => panic!("unknown role {role}"),
        }
        out.flush().unwrap();
        std::process::exit(0);
    }

    pub(crate) fn folder(label: &str) -> PathBuf {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let number = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let folder = std::env::temp_dir().join(format!(
            "agent-watch-git-{label}-{}-{number}",
            std::process::id()
        ));
        std::fs::create_dir_all(&folder).unwrap();
        folder
    }

    /// Writes `text` to `file` whole: a reader sees nothing or all of it.
    fn publish(file: &Path, text: &str) {
        let draft = file.with_extension("draft");
        std::fs::write(&draft, text).unwrap();
        std::fs::rename(draft, file).unwrap();
    }

    fn lock_file(file: &Path) -> PathBuf {
        file.with_extension("lock")
    }

    /// Locks `file`'s lock for as long as this process runs, then writes its pid to `file`.
    /// The system lets the lock go when the process ends, before anyone reaps it: unlike its
    /// number, the lock tells a stopped process from a running one.
    fn announce(file: &Path) -> std::fs::File {
        let lock = std::fs::File::create(lock_file(file)).unwrap();
        lock.lock().unwrap();
        publish(file, &std::process::id().to_string());
        lock
    }

    /// Whether the process that announced itself in `file` still runs.
    fn running(file: &Path) -> bool {
        let lock = std::fs::File::open(lock_file(file)).unwrap();
        match lock.try_lock() {
            Ok(()) => false,
            Err(std::fs::TryLockError::WouldBlock) => true,
            Err(std::fs::TryLockError::Error(error)) => panic!("{error}"),
        }
    }

    pub(crate) fn pid(file: &Path) -> u32 {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            if let Some(pid) = std::fs::read_to_string(file)
                .ok()
                .and_then(|text| text.trim().parse().ok())
            {
                return pid;
            }
            assert!(Instant::now() < deadline, "no pid in {}", file.display());
            thread::sleep(Duration::from_millis(10));
        }
    }

    pub(crate) fn assert_gone(file: &Path) {
        pid(file);
        let deadline = Instant::now() + Duration::from_secs(5);
        while running(file) {
            assert!(Instant::now() < deadline, "{} still runs", file.display());
            thread::sleep(Duration::from_millis(20));
        }
    }

    /// Waits until a `caller` in `folder` watches, checks that it does not leave on its own,
    /// does `end`, and checks that the caller notices.
    fn caller_notices(folder: &Path, end: impl FnOnce(u32)) {
        let caller = pid(&folder.join("watching"));
        thread::sleep(Duration::from_millis(300));
        assert!(!folder.join("gone").exists(), "the caller left on its own");
        end(caller);
        let deadline = Instant::now() + Duration::from_secs(10);
        while !folder.join("gone").exists() {
            assert!(Instant::now() < deadline, "the caller did not notice");
            thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn the_caller_is_gone_when_its_parent_ends() {
        let folder = folder("parent");
        let mut middle = helper_command(&format!("middle:{}", folder.display()))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        caller_notices(&folder, |_| {
            middle.kill().unwrap();
            middle.wait().unwrap();
        });
        let _ = std::fs::remove_dir_all(folder);
    }

    #[test]
    fn the_caller_is_gone_when_nobody_reads_its_output() {
        let folder = folder("reader");
        let mut caller = helper_command(&format!("caller:{}", folder.display()))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let output = caller.stdout.take();
        caller_notices(&folder, |_| drop(output));
        caller.wait().unwrap();
        let _ = std::fs::remove_dir_all(folder);
    }

    /// Whether the caller still listens is asked while its output is full and somebody is
    /// stuck writing to it: the question must answer in time. Unix sees a reader that is
    /// there; Windows cannot ask while the write is stuck, and a question without an answer
    /// counts as a caller that is gone.
    #[test]
    fn the_caller_is_checked_in_time_while_its_output_is_full() {
        let folder = folder("stuck");
        let mut caller = helper_command(&format!("stuck:{}", folder.display()))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let output = caller.stdout.take();
        let deadline = Instant::now() + Duration::from_secs(10);
        while !folder.join("answered").exists() {
            assert!(Instant::now() < deadline, "a check of the caller hung");
            thread::sleep(Duration::from_millis(20));
        }
        let expected = if cfg!(windows) { "gone" } else { "listening" };
        let answer = std::fs::read_to_string(folder.join("answered")).unwrap();
        assert_eq!(answer, expected);
        drop(output);
        caller.wait().unwrap();
        let _ = std::fs::remove_dir_all(folder);
    }

    #[test]
    fn the_caller_is_gone_on_a_request_to_stop() {
        let folder = folder("interrupt");
        let mut command = helper_command(&format!("caller:{}", folder.display()));
        crate::system::interruptible(&mut command);
        let mut caller = command
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        caller_notices(&folder, crate::system::interrupt);
        caller.wait().unwrap();
        let _ = std::fs::remove_dir_all(folder);
    }

    fn soon() -> Instant {
        Instant::now() + Duration::from_secs(20)
    }

    #[test]
    fn the_output_of_a_finished_child_is_returned() {
        let output = run(
            &mut helper_command("print:agent-watch-marker"),
            &Cancellation::new(),
            soon(),
            soon(),
        )
        .ok()
        .unwrap();
        assert!(output.status.success());
        assert!(
            output.stdout.contains("agent-watch-marker"),
            "{}",
            output.stdout
        );
    }

    #[test]
    fn too_much_output_stops_the_child() {
        let folder = folder("flood");
        let child = folder.join("child");
        let before = Instant::now();
        let error = run(
            &mut helper_command(&format!("flood:{}", child.display())),
            &Cancellation::new(),
            soon(),
            soon(),
        )
        .err()
        .unwrap();
        assert!(
            matches!(&error, RunError::Interrupted(reason) if reason == "Git produced too much output.")
        );
        assert!(before.elapsed() < Duration::from_secs(15));
        assert_gone(&child);
        let _ = std::fs::remove_dir_all(folder);
    }

    /// A confirmed push goes on whatever it prints, and the end of that is kept.
    #[test]
    fn a_confirmed_command_keeps_the_end_of_output_that_is_too_long_or_no_text() {
        let run =
            |run: fn(&mut Command, &Cancellation, Instant, Instant) -> Result<Output, RunError>| {
                let deadline = Instant::now() + Duration::from_secs(30);
                run(
                    &mut helper_command("chatter"),
                    &Cancellation::new(),
                    deadline,
                    deadline,
                )
            };
        assert!(matches!(run(super::run), Err(RunError::Interrupted(_))));
        let Ok(output) = run(run_confirmed) else {
            panic!("the confirmed command was stopped");
        };
        assert!(output.status.success());
        assert!(output.stdout.contains("x\u{FFFD}\u{FFFD}last"));
        assert!(output.stdout.len() <= MAX_OUTPUT + 1024);
    }

    #[test]
    fn output_that_is_not_text_is_refused() {
        let error = run(
            &mut helper_command("invalid"),
            &Cancellation::new(),
            soon(),
            soon(),
        )
        .err()
        .unwrap();
        assert!(
            matches!(&error, RunError::Interrupted(reason) if reason == "Git returned invalid text.")
        );
    }

    #[test]
    fn cancelling_stops_the_child_and_everything_it_started() {
        let folder = folder("cancel");
        let cancel = Cancellation::new();
        let watcher = cancel.clone();
        let (child, grandchild) = (folder.join("child"), folder.join("grandchild"));
        let started = {
            let (child, grandchild) = (child.clone(), grandchild.clone());
            thread::spawn(move || {
                pid(&child);
                pid(&grandchild);
                watcher.cancel();
            })
        };
        let before = Instant::now();
        let error = run(
            &mut helper_command(&format!("parent:{}", folder.display())),
            &cancel,
            soon(),
            soon(),
        )
        .err()
        .unwrap();
        started.join().unwrap();
        assert!(
            matches!(&error, RunError::Interrupted(reason) if reason == "The request was cancelled.")
        );
        assert!(before.elapsed() < Duration::from_secs(15));
        assert_gone(&child);
        assert_gone(&grandchild);
        let _ = std::fs::remove_dir_all(folder);
    }

    #[test]
    fn a_descendant_that_keeps_the_output_open_is_stopped_at_the_deadline() {
        let folder = folder("deadline");
        let before = Instant::now();
        let error = run(
            &mut helper_command(&format!("leaver:{}", folder.display())),
            &Cancellation::new(),
            Instant::now() + Duration::from_secs(3),
            soon(),
        )
        .err()
        .unwrap();
        assert!(matches!(&error, RunError::Interrupted(reason) if reason == EXPIRED));
        assert!(before.elapsed() < Duration::from_secs(15));
        assert_gone(&folder.join("grandchild"));
        let _ = std::fs::remove_dir_all(folder);
    }

    /// Windows only: there the system stops what Git started when the job's last handle closes,
    /// so even a runner that is killed leaves nothing behind. On Unix only the runner itself
    /// stops its group (ADR-0031).
    #[cfg(windows)]
    #[test]
    fn killing_the_runner_stops_the_child_and_everything_it_started() {
        let folder = folder("killed");
        let mut runner = helper_command(&format!("runner:{}", folder.display()))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        let (child, grandchild) = (folder.join("child"), folder.join("grandchild"));
        pid(&child);
        assert!(running(&child) && running(&grandchild));
        runner.kill().unwrap();
        runner.wait().unwrap();
        assert_gone(&child);
        assert_gone(&grandchild);
        let _ = std::fs::remove_dir_all(folder);
    }

    #[test]
    fn cancelled_or_expired_calls_never_start_a_process() {
        let cancelled = Cancellation::new();
        cancelled.cancel();
        let mut command = Command::new("this-command-must-never-be-started");
        let error = run(
            &mut command,
            &cancelled,
            Instant::now() + Duration::from_secs(1),
            Instant::now() + Duration::from_secs(1),
        )
        .err()
        .unwrap();
        assert!(matches!(error, RunError::NotStarted(reason) if reason.contains("cancelled")));
        let error = run(
            &mut command,
            &Cancellation::new(),
            Instant::now(),
            Instant::now(),
        )
        .err()
        .unwrap();
        assert!(matches!(error, RunError::NotStarted(reason) if reason.contains("expired")));
    }
}
