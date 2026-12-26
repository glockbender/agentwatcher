//! Asks Codex about Agent Watch's hooks in one of its folders, and has it trust them (ADR-0067):
//! the process half of `agent_watch_core::codex_trust`, which says what is asked and which hooks
//! are ours.
//!
//! Each question starts Codex's `app-server` with the folder as its `CODEX_HOME` and ends it
//! again: about a tenth of a second, no prompt and no request to anybody. A server left running
//! would hold its databases open. It shares one job with everything it starts, so one that does
//! not end in time is stopped whole.

use std::ffi::OsString;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use agent_watch_core::agent_install::CODEX_HOOKS_FILE;
use agent_watch_core::codex_trust::{
    ARGUMENTS, Answer, ListedHook, OwnHook, TrustProblem, answer, check_trusted,
    initialize_request, initialized_notice, list_request, our_hooks, still_the_shown_ones,
    trust_request,
};

use crate::claude_usage_probe::environment;
use crate::system::ProcessGroup;

/// How long one whole exchange may take. The slow cases are the first start in a folder, where
/// Codex makes its databases, and the first start after an update, where the system may inspect
/// the new program: on macOS that took 40 seconds in a virtual machine. A Codex that ends is
/// reported at once, so only one that hangs is waited for this long.
pub const TIMEOUT: Duration = Duration::from_secs(60);

/// How long a server is given to end by itself once its input is closed.
const GRACE: Duration = Duration::from_secs(2);

/// Which Codex is asked, and about what.
#[derive(Debug, Clone)]
pub struct Question {
    pub program: PathBuf,
    pub arguments: Vec<String>,
    /// The account's home folder.
    pub home: PathBuf,
    /// The folder of Codex's the hooks are in.
    pub folder: PathBuf,
    /// The hooks this copy of the app writes there.
    pub own: Vec<OwnHook>,
    pub timeout: Duration,
}

impl Question {
    pub fn new(program: PathBuf, home: PathBuf, folder: PathBuf, own: Vec<OwnHook>) -> Self {
        Self {
            program,
            arguments: ARGUMENTS.map(str::to_owned).to_vec(),
            home,
            folder,
            own,
            timeout: TIMEOUT,
        }
    }

    /// Agent Watch's hooks as Codex lists them. Writes nothing.
    ///
    /// Blocks for as long as Codex takes, so a caller on the event loop hands it to a thread.
    ///
    /// # Errors
    ///
    /// When Codex cannot be asked, or lists none of them.
    pub fn look(&self) -> Result<Vec<ListedHook>, TrustProblem> {
        Server::start(self)?.list(self)
    }

    /// Has Codex trust those of `shown` it does not trust yet, and asks again whether it does.
    ///
    /// Blocks, as `look` does.
    ///
    /// # Errors
    ///
    /// When Codex cannot be asked or refuses, when the hooks are not the ones shown any more —
    /// nothing is trusted then — or when it still does not trust them.
    pub fn trust(&self, shown: &[ListedHook]) -> Result<(), TrustProblem> {
        let mut server = Server::start(self)?;
        let listed = server.list(self)?;
        let waiting = still_the_shown_ones(&listed, shown)?;
        if waiting.is_empty() {
            return check_trusted(&listed);
        }
        server.request(|id| trust_request(id, &waiting))?;
        check_trusted(&server.list(self)?)
    }

    fn is_the_hooks_file(&self, listed: &str) -> bool {
        let ours = std::fs::canonicalize(self.folder.join(CODEX_HOOKS_FILE));
        let theirs = std::fs::canonicalize(Path::new(listed));
        matches!((ours, theirs), (Ok(ours), Ok(theirs)) if ours == theirs)
    }
}

/// Whether Codex takes `folder` when nothing names one.
///
/// Such a folder is then not named to it: Codex resolves a named folder and not its default one,
/// and it finds a trusted hook by the path of its file. Trust given through a link's target would
/// be looked for at the link and missed. Measured on Codex 0.180.0-alpha.5: a folder named by a
/// junction or in other letters is listed under its real path.
fn is_the_account_s_own(folder: &Path, account_home: Option<&Path>) -> bool {
    account_home.is_some_and(|home| folder == home.join(".codex"))
}

struct Server {
    group: ProcessGroup,
    /// `None` once closed, which is what ends the server.
    input: Option<ChildStdin>,
    lines: Receiver<Vec<u8>>,
    deadline: Instant,
    next_id: u32,
}

impl Server {
    fn start(question: &Question) -> Result<Self, TrustProblem> {
        let mut environment = environment(&question.program, &question.home, |name| {
            std::env::var_os(name)
        });
        if !is_the_account_s_own(&question.folder, crate::home_folder(false).as_deref()) {
            environment.push((
                OsString::from("CODEX_HOME"),
                question.folder.clone().into_os_string(),
            ));
        }
        let mut command = Command::new(&question.program);
        command
            .args(&question.arguments)
            .current_dir(&question.folder)
            .env_clear()
            .envs(environment)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let did_not_start = |error: std::io::Error| TrustProblem::DidNotStart(error.to_string());
        let mut group = ProcessGroup::spawn(&mut command).map_err(did_not_start)?;
        let input = group.child().stdin.take();
        let output = group.child().stdout.take().ok_or(TrustProblem::NoAnswer)?;
        // A pipe is read here only by blocking, so a thread reads it and this one waits with the
        // deadline. It is never joined: when the job ends, the pipe closes and so does it.
        let (sender, lines) = channel();
        std::thread::Builder::new()
            .name("codex app-server".into())
            .spawn(move || {
                for line in BufReader::new(output).split(b'\n').map_while(Result::ok) {
                    if sender.send(line).is_err() {
                        return;
                    }
                }
            })
            .map_err(did_not_start)?;
        let mut server = Self {
            group,
            input,
            lines,
            deadline: Instant::now() + question.timeout,
            next_id: 1,
        };
        server.request(initialize_request)?;
        server.say(&initialized_notice())?;
        Ok(server)
    }

    fn list(&mut self, question: &Question) -> Result<Vec<ListedHook>, TrustProblem> {
        let folder = question.folder.to_string_lossy();
        let listing = self.request(|id| list_request(id, &folder))?;
        our_hooks(&listing, &question.own, |file| {
            question.is_the_hooks_file(file)
        })
    }

    fn say(&mut self, bytes: &[u8]) -> Result<(), TrustProblem> {
        let input = self.input.as_mut().ok_or(TrustProblem::NoAnswer)?;
        input
            .write_all(bytes)
            .and_then(|()| input.flush())
            .map_err(|_| TrustProblem::NoAnswer)
    }

    fn request(&mut self, message: impl FnOnce(u32) -> Vec<u8>) -> Result<Answer, TrustProblem> {
        let id = self.next_id;
        self.next_id += 1;
        self.say(&message(id))?;
        loop {
            let left = self.deadline.saturating_duration_since(Instant::now());
            // Also when notices keep coming: only the answer counts.
            if left.is_zero() {
                return Err(TrustProblem::NoAnswer);
            }
            let line = self
                .lines
                .recv_timeout(left)
                .map_err(|_| TrustProblem::NoAnswer)?;
            if let Some(said) = answer(&line, id) {
                return said;
            }
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        // Closing the input ends the server; the job, dropped next, stops one that stays.
        self.input = None;
        let _ = self.group.wait_until(Instant::now() + GRACE);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_account_s_own_folder_goes_unnamed() {
        let home = Path::new(r"C:\home");
        assert!(is_the_account_s_own(
            Path::new(r"C:\home\.codex"),
            Some(home)
        ));
        for other in [r"C:\work\.codex", r"C:\home\codex-work", r"C:\home"] {
            assert!(
                !is_the_account_s_own(Path::new(other), Some(home)),
                "{other}"
            );
        }
        assert!(!is_the_account_s_own(Path::new(r"C:\home\.codex"), None));
    }
}
