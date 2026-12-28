//! One full gate at a time among the worktrees of this repository.
//!
//! Two at once take longer than one after the other, and an overloaded machine fails tests that
//! wait for a fixed time.
use super::git;
use std::{
    fs::{File, OpenOptions, TryLockError},
    io::{Read, Seek, Write},
    path::Path,
    thread::sleep,
    time::{Duration, Instant},
};

/// Longer than two full gates one after the other. After it the gate runs anyway: a gate that
/// hangs must not stop the work in every other worktree.
const LIMIT: Duration = Duration::from_secs(30 * 60);

/// Waits until no other gate runs. The turn lasts as long as the returned file is open, and the
/// system closes it even when the gate is killed. `None` means that there is no turn to hold,
/// which never stops a gate.
pub(super) fn wait(command: &str) -> Option<File> {
    let folder = git(&["rev-parse", "--path-format=absolute", "--git-common-dir"]).ok()?;
    let folder = String::from_utf8(folder).ok()?;
    let file = Path::new(folder.trim_end_matches(['\r', '\n'])).join("agent-watch-gate.lock");
    take(command, &file, LIMIT, Duration::from_secs(1))
}

fn take(command: &str, file: &Path, limit: Duration, pause: Duration) -> Option<File> {
    let mut turn = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(file)
        .ok()?;
    let start = Instant::now();
    let mut said = false;
    loop {
        match turn.try_lock() {
            Ok(()) => break,
            Err(TryLockError::Error(_)) => return None,
            Err(TryLockError::WouldBlock) => {}
        }
        if start.elapsed() >= limit {
            println!("{command}: the other gate has not ended; running beside it");
            return None;
        }
        if !said {
            said = true;
            println!(
                "{command}: waiting for the gate that runs in {}, at most {} minutes",
                holder(&mut turn),
                limit.as_secs() / 60
            );
        }
        sleep(pause);
    }
    // Only for the message above, so a failure here changes nothing.
    if let Ok(worktree) = std::env::current_dir() {
        let _ = turn.set_len(0);
        let _ = turn.rewind();
        let _ = write!(turn, "{}", worktree.display());
    }
    Some(turn)
}

/// The worktree whose gate holds the turn. Windows lets nobody else read a locked file.
fn holder(turn: &mut File) -> String {
    let mut worktree = String::new();
    match turn.read_to_string(&mut worktree) {
        Ok(_) if !worktree.is_empty() => worktree,
        _ => "another worktree".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAUSE: Duration = Duration::from_millis(5);

    struct LockFile(std::path::PathBuf);

    impl LockFile {
        fn new(name: &str) -> Self {
            let name = format!("agent-watch-turn-{}-{name}", std::process::id());
            Self(std::env::temp_dir().join(name))
        }
    }

    impl Drop for LockFile {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }

    #[test]
    fn a_gate_waits_until_the_one_before_it_ends() {
        let file = LockFile::new("waits");
        let first = take("pre-commit", &file.0, LIMIT, PAUSE).expect("nobody holds the turn");
        let ended = std::sync::atomic::AtomicBool::new(false);
        std::thread::scope(|scope| {
            let second = scope.spawn(|| {
                let turn = take("pre-commit", &file.0, LIMIT, PAUSE);
                (
                    turn.is_some(),
                    ended.load(std::sync::atomic::Ordering::SeqCst),
                )
            });
            sleep(PAUSE * 10);
            ended.store(true, std::sync::atomic::Ordering::SeqCst);
            drop(first);
            assert_eq!(second.join().unwrap(), (true, true));
        });
    }

    #[test]
    fn a_gate_that_never_ends_holds_the_others_only_up_to_the_limit() {
        let file = LockFile::new("limit");
        let _hanging = take("pre-commit", &file.0, LIMIT, PAUSE).expect("nobody holds the turn");

        assert!(take("pre-commit", &file.0, PAUSE * 4, PAUSE).is_none());
    }

    #[test]
    fn a_turn_that_cannot_be_kept_stops_no_gate() {
        let missing = std::env::temp_dir().join("agent-watch-no-such-folder/turn");

        assert!(take("pre-commit", &missing, LIMIT, PAUSE).is_none());
    }
}
