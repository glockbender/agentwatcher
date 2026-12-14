//! Reading what the agent wrote to the hook, without waiting on it for ever.

use std::io::Read;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

/// Everything `reader` holds, or `None` when it holds more than `limit` bytes, fails, or has
/// not ended within `timeout`.
///
/// The read happens on a thread of its own and this one waits for it no longer than the
/// timeout: an agent that never closes the hook's input must not keep the hook alive. A read
/// that outlives the wait is left where it is — the caller is a process about to exit, and
/// the thread ends with it.
pub fn read_within<R>(reader: R, limit: usize, timeout: Duration) -> Option<Vec<u8>>
where
    R: Read + Send + 'static,
{
    let (done, result) = mpsc::channel();
    thread::Builder::new()
        .spawn(move || {
            // One byte past the limit, so that "too much" can be told from "exactly enough"
            // without reading the rest of it.
            let most = u64::try_from(limit).unwrap_or(u64::MAX).saturating_add(1);
            let mut input = Vec::new();
            let read = reader.take(most).read_to_end(&mut input);
            let _ = done.send(read.ok().map(|_| input));
        })
        .ok()?;

    let input = result.recv_timeout(timeout).ok()??;
    (input.len() <= limit).then_some(input)
}

#[cfg(test)]
mod tests {
    use std::io;
    use std::time::Instant;

    use super::*;

    /// An input whose writer never closes it: a read that does not return.
    struct NeverEnds(mpsc::Receiver<()>);

    impl Read for NeverEnds {
        fn read(&mut self, _buffer: &mut [u8]) -> io::Result<usize> {
            let _ = self.0.recv();
            Ok(0)
        }
    }

    struct Fails;

    impl Read for Fails {
        fn read(&mut self, _buffer: &mut [u8]) -> io::Result<usize> {
            Err(io::Error::other("the input is gone"))
        }
    }

    const LONG: Duration = Duration::from_secs(30);

    #[test]
    fn reads_all_of_an_input_that_ends() {
        assert_eq!(
            read_within(io::Cursor::new(b"{\"a\":1}".to_vec()), 1_024, LONG),
            Some(b"{\"a\":1}".to_vec())
        );
        assert_eq!(read_within(io::empty(), 1_024, LONG), Some(Vec::new()));
    }

    #[test]
    fn takes_exactly_the_limit_and_nothing_past_it() {
        assert_eq!(
            read_within(io::Cursor::new(vec![b'a'; 8]), 8, LONG).map(|input| input.len()),
            Some(8)
        );
        assert_eq!(read_within(io::Cursor::new(vec![b'a'; 9]), 8, LONG), None);
        assert_eq!(read_within(io::repeat(b'a'), 8, LONG), None);
    }

    #[test]
    fn gives_up_on_an_input_that_does_not_end() {
        let (keep_open, never_written) = mpsc::channel();
        let started = Instant::now();

        assert_eq!(
            read_within(NeverEnds(never_written), 1_024, Duration::from_millis(50)),
            None
        );
        assert!(started.elapsed() >= Duration::from_millis(50));
        assert!(started.elapsed() < LONG);
        drop(keep_open);
    }

    #[test]
    fn an_input_that_fails_is_no_input() {
        assert_eq!(read_within(Fails, 1_024, LONG), None);
    }
}
