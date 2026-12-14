//! Tells when a session's agent process ends, without polling: the twin of
//! `SessionProcessExitWatcher`. Windows only for now; on macOS the app is still Swift's.
//!
//! Each process is waited on in the system's thread pool, so nothing runs while nothing is
//! watched and there is no limit of 64 processes. The handler runs on a pool thread.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError, Weak};

use crate::system::process_wait::{Opened, ProcessWait, open};

/// What `watch` found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Watch {
    /// The handler will be told when the process ends — at once when it already has.
    Watching,
    /// No process has this number: it has ended and nothing holds it. The handler is not told;
    /// this is the answer.
    Gone,
    /// The system would not let the process be waited on, or the wait could not be set up. Its
    /// end will not be told, and a refusal is not an end: the session stays as it is.
    Unknown,
}

/// Watches agent processes by session and tells their ends by session identifier.
pub struct ExitWatcher {
    shared: Arc<Shared>,
}

struct Shared {
    handler: Box<dyn Fn(&str) + Send + Sync>,
    watched: Mutex<BTreeMap<String, Watched>>,
    next: AtomicU64,
}

struct Watched {
    process_id: i32,
    /// Which watch of the session this is, so an end that arrives for one it replaced is not told.
    token: u64,
    wait: ProcessWait,
}

impl ExitWatcher {
    /// `handler` is told the session's identifier, once, when its process ends. It runs on a
    /// thread of the system's pool; a panic in it is caught and the end is not told again.
    pub fn new(handler: impl Fn(&str) + Send + Sync + 'static) -> Self {
        Self {
            shared: Arc::new(Shared {
                handler: Box::new(handler),
                watched: Mutex::new(BTreeMap::new()),
                next: AtomicU64::new(0),
            }),
        }
    }

    /// Watches `process_id` for `session_id`, in place of any process watched for it before.
    ///
    /// A process number Windows has since given to another process is not told apart: the
    /// number comes from the agent's hook a moment before, as in the Swift app.
    pub fn watch(&self, session_id: &str, process_id: i32) -> Watch {
        let opened = match u32::try_from(process_id) {
            Ok(number) => open(number),
            Err(_) => Opened::Refused,
        };
        let process = match opened {
            Opened::Open(process) => process,
            Opened::Gone => {
                drop(self.unwatched(session_id));
                return Watch::Gone;
            }
            Opened::Refused => {
                drop(self.unwatched(session_id));
                return Watch::Unknown;
            }
        };
        let token = self.shared.next.fetch_add(1, Ordering::Relaxed);
        let weak: Weak<Shared> = Arc::downgrade(&self.shared);
        let session = session_id.to_owned();
        let on_end = Box::new(move || {
            weak.upgrade()
                .and_then(|shared| shared.ended(&session, token))
        });
        // Held while the wait is registered: a process already ended calls back at once, and
        // that call waits here until the watch it is for is in the list.
        let mut watched = self.shared.list();
        let Some(wait) = ProcessWait::start(process, on_end) else {
            let replaced = watched.remove(session_id);
            drop(watched);
            drop(replaced);
            return Watch::Unknown;
        };
        let replaced = watched.insert(
            session_id.to_owned(),
            Watched {
                process_id,
                token,
                wait,
            },
        );
        drop(watched);
        // Outside the lock: letting go of a wait waits for its callback, which takes the lock.
        drop(replaced);
        Watch::Watching
    }

    /// Stops watching the session's process. Its end is not told afterwards.
    pub fn unwatch(&self, session_id: &str) {
        drop(self.unwatched(session_id));
    }

    /// The process watched for a session, if any.
    pub fn watched_process(&self, session_id: &str) -> Option<i32> {
        self.shared
            .list()
            .get(session_id)
            .map(|watched| watched.process_id)
    }

    fn unwatched(&self, session_id: &str) -> Option<Watched> {
        self.shared.list().remove(session_id)
    }
}

impl Drop for ExitWatcher {
    /// Lets go of every wait here, not on a pool thread that might hold the last reference.
    /// An end already being told when this runs may still reach the handler.
    fn drop(&mut self) {
        let all = std::mem::take(&mut *self.shared.list());
        drop(all);
    }
}

impl Shared {
    fn list(&self) -> std::sync::MutexGuard<'_, BTreeMap<String, Watched>> {
        self.watched.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A process ended: tell its session, if the watch is still the session's, and hand its wait
    /// back to the callback that is running, to be let go of there.
    fn ended(&self, session_id: &str, token: u64) -> Option<ProcessWait> {
        let mut watched = self.list();
        if watched.get(session_id).map(|current| current.token) != Some(token) {
            return None;
        }
        let ended = watched.remove(session_id);
        drop(watched);
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            (self.handler)(session_id);
        }));
        ended.map(|ended| ended.wait)
    }
}
