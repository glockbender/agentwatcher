//! The sessions a launch remembers for the next one, as Swift's `SessionHistoryStore` and the
//! supervisor's pairings keep them: what goes into `sessions-remembered.json` and when is the
//! core's (`history_store`, `memory_files`), which session each agent process runs is the core's
//! `AgentProcessPairs`, and the file is `agent_watch_windows::session_memory`.
//!
//! A system that hands process numbers out again is why a pairing keeps the process's start
//! time, and why a remembered session comes back only when the process on its number started no
//! later than the session was last heard (`session_reach::is_host_alive`).

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use agent_watch_core::history::RememberedWait;
use agent_watch_core::history_store::HistoryWrites;
use agent_watch_core::memory_files::session_memory_file;
use agent_watch_core::session_reach::{self, AgentProcessPairs};
use agent_watch_core::wire::AgentSource;
use agent_watch_core::{DiscoveredAgentProcess, Moment, SessionSnapshot};
use agent_watch_windows::session_memory;

pub struct Memory {
    /// The support folder; `None` when there is none, and nothing is remembered.
    folder: Option<PathBuf>,
    writes: HistoryWrites,
    pairs: AgentProcessPairs,
    /// What the last launch left, until the start takes it.
    remembered: Vec<SessionSnapshot>,
}

impl Memory {
    /// Reads what the last launch left in `folder`, and forgets the pairings whose process has
    /// gone since: the next write carries only the live ones.
    pub fn open(folder: Option<PathBuf>) -> Self {
        let read = folder
            .as_deref()
            .map(session_memory::read)
            .unwrap_or_default();
        let mut memory = Self {
            folder,
            writes: HistoryWrites::default(),
            pairs: AgentProcessPairs::remembered(read.agent_processes),
            remembered: read.sessions,
        };
        memory.forget_ended_processes();
        memory
    }

    /// The sessions the last launch remembered, once.
    pub fn take_remembered(&mut self) -> Vec<SessionSnapshot> {
        std::mem::take(&mut self.remembered)
    }

    /// Whether something still vouches for a remembered session: its agent's process, on the same
    /// run of its number. A thread of Codex Desktop names no process and is vouched for by the
    /// application, which `codex_desktop_runs` answers for; a chat of Claude Desktop has its own.
    pub fn is_host_alive(
        session: &SessionSnapshot,
        codex_desktop_runs: impl FnOnce() -> bool,
    ) -> bool {
        session_reach::is_host_alive(session, agent_watch_lookup::start_time, |source| {
            (source == AgentSource::Codex).then(codex_desktop_runs)
        })
    }

    /// Pairs the row with its agent process, when it spoke for itself and names one.
    pub fn remember_process(&mut self, row: &SessionSnapshot) {
        self.pairs.remember(row, agent_watch_lookup::start_time);
    }

    /// The process, knowing its session when a hook once paired this very run of it.
    pub fn recognised(&self, process: &DiscoveredAgentProcess) -> DiscoveredAgentProcess {
        self.pairs.recognised(process)
    }

    /// Forgets the pairings whose run of the process is over: an ended agent, or its number
    /// handed to another process. Asked when an agent ends, so the next write leaves it out.
    pub fn forget_ended_processes(&mut self) {
        let live: BTreeSet<String> = self
            .pairs
            .records()
            .filter(|pair| agent_watch_lookup::start_time(pair.process_id) == Some(pair.started_at))
            .map(agent_watch_core::RememberedAgentProcess::process_label)
            .collect();
        self.pairs.keep_live(&live);
    }

    /// Keeps the file in step with the sessions: at once when which sessions there are, which
    /// waits or which pairings changed, and otherwise at most once a minute. `awaiting` is the
    /// waits the engine still checks, which the file goes on carrying meanwhile.
    pub fn update<'a>(
        &mut self,
        sessions: impl IntoIterator<Item = &'a SessionSnapshot>,
        awaiting: &BTreeMap<String, RememberedWait>,
        now: Moment,
    ) {
        let Some(folder) = &self.folder else {
            return;
        };
        let sessions: Vec<SessionSnapshot> = sessions.into_iter().cloned().collect();
        let pairs: Vec<_> = self.pairs.records().cloned().collect();
        if !self.writes.should_write(&sessions, awaiting, &pairs, now) {
            return;
        }
        if let Some(bytes) = session_memory_file(&sessions, awaiting, &pairs) {
            // Fail-open, as Swift's: a lost write costs one restart an empty widget.
            let _ = session_memory::write(folder, &bytes);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use agent_watch_core::session_reach::is_still_the_agent;
    use agent_watch_core::wire::SessionClientKind;

    #[test]
    fn this_process_vouches_for_a_session_heard_after_it_started_and_not_before() {
        let own = i32::try_from(std::process::id()).unwrap();
        let started = agent_watch_lookup::start_time(own).unwrap();
        assert!(is_still_the_agent(
            own,
            started,
            agent_watch_lookup::start_time
        ));
        let before = started.before(std::time::Duration::from_secs(60));
        assert!(!is_still_the_agent(
            own,
            before,
            agent_watch_lookup::start_time
        ));
    }

    #[test]
    fn a_codex_desktop_thread_is_vouched_for_by_the_app_and_a_claude_chat_by_its_process() {
        let mut thread = SessionSnapshot::new("codex:thread", AgentSource::Codex, 1, now_ish());
        thread.client_kind = Some(SessionClientKind::Desktop);
        assert!(Memory::is_host_alive(&thread, || true));
        assert!(!Memory::is_host_alive(&thread, || false));

        let own = i32::try_from(std::process::id()).unwrap();
        let unasked = || -> bool { panic!("not a thread of Codex Desktop") };
        let mut chat = SessionSnapshot::new("claude:chat", AgentSource::Claude, 2, now_ish());
        chat.client_kind = Some(SessionClientKind::Desktop);
        assert!(!Memory::is_host_alive(&chat, unasked), "no process");
        chat.agent_process_id = Some(own);
        assert!(Memory::is_host_alive(&chat, unasked));
        // A number no process holds: Windows hands out multiples of four.
        chat.agent_process_id = Some(i32::MAX - 2);
        assert!(!Memory::is_host_alive(&chat, unasked));
        // The same Codex in a terminal is its own process's.
        thread.client_kind = Some(SessionClientKind::Cli);
        thread.agent_process_id = Some(own);
        assert!(Memory::is_host_alive(&thread, unasked));
    }

    fn now_ish() -> Moment {
        let since = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap();
        Moment::from_unix_nanoseconds(i64::try_from(since.as_nanos()).unwrap())
    }

    #[test]
    fn without_a_folder_nothing_is_read_or_written() {
        let mut memory = Memory::open(None);
        assert!(memory.take_remembered().is_empty());
        memory.update([], &BTreeMap::new(), Moment::from_unix_seconds(0));
    }
}
