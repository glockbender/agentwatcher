//! The channel a hook sends its event to (ADR-0036): a named pipe of one account, named after the
//! app's support folder, with a free instance at every moment.
//!
//! A connection carries one request, read as the macOS app reads one from its socket
//! (`UnixSocketIngress`): up to the line feed or the end, at most `MAXIMUM_MESSAGE_BYTE_COUNT`
//! bytes, within `READ_TIMEOUT`. What the bytes say is the core's (`wire`).

use std::time::Duration;

use agent_watch_core::capture::MAXIMUM_INPUT_BYTE_COUNT;

#[cfg(windows)]
pub use crate::system::{
    ListenError, Server, channel_endpoint, current_account_sid, pipe_descriptor, support_folder,
};

/// The longest request read: the longest input a hook may redact, and room for what the sender
/// adds around it — the bound of the macOS app.
pub const MAXIMUM_MESSAGE_BYTE_COUNT: usize = MAXIMUM_INPUT_BYTE_COUNT + 65_536;

/// How long one connection may take to say its request, as on macOS. A sender writes it at once;
/// a connection that says nothing must not hold a reader.
pub const READ_TIMEOUT: Duration = Duration::from_millis(200);

/// What one connection brought.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Received {
    /// A request's bytes, without the line feed that ends it.
    Message(Vec<u8>),
    /// The connection ended without a byte.
    Empty,
    /// More than `MAXIMUM_MESSAGE_BYTE_COUNT` bytes and no line feed.
    TooLarge,
    /// No end within `READ_TIMEOUT`.
    TimedOut,
    /// The system would not read the connection.
    Failed,
}

/// The bytes of one connection so far.
/// Only the Windows server reads a connection; the rules are checked everywhere.
#[cfg(any(windows, test))]
#[derive(Debug, Default)]
pub(crate) struct Reading {
    bytes: Vec<u8>,
}

#[cfg(any(windows, test))]
impl Reading {
    /// Takes the next bytes read, and says what the connection brought once that is decided:
    /// at a line feed, or past the bound.
    pub(crate) fn add(&mut self, chunk: &[u8]) -> Option<Received> {
        if let Some(end) = chunk.iter().position(|byte| *byte == b'\n') {
            self.bytes
                .extend_from_slice(chunk.get(..end).unwrap_or_default());
            return Some(self.finished());
        }
        self.bytes.extend_from_slice(chunk);
        (self.bytes.len() > MAXIMUM_MESSAGE_BYTE_COUNT).then_some(Received::TooLarge)
    }

    /// What the connection brought, when it ended.
    pub(crate) fn end(self) -> Received {
        self.finished()
    }

    fn finished(&self) -> Received {
        if self.bytes.len() > MAXIMUM_MESSAGE_BYTE_COUNT {
            Received::TooLarge
        } else if self.bytes.is_empty() {
            Received::Empty
        } else {
            Received::Message(self.bytes.clone())
        }
    }
}

/// The app's support folder, from the values `variable` gives: `AgentWatch` in `APPDATA`, or in
/// `AGENT_WATCH_SUPPORT_DIR` when `debug`. Spelled as the sender spells it before it hashes the
/// name (`windows_endpoint`), so the folder and the pipe go together.
pub fn support_folder_in(variable: impl Fn(&str) -> Option<String>, debug: bool) -> Option<String> {
    let set = |name: &str| variable(name).filter(|value| !value.is_empty());
    let enclosing = debug
        .then(|| set("AGENT_WATCH_SUPPORT_DIR"))
        .flatten()
        .or_else(|| set("APPDATA"))?;
    Some(format!(
        r"{}\AgentWatch",
        enclosing.trim_end_matches(['\\', '/'])
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_ends_at_its_line_feed_or_at_the_end() {
        let mut reading = Reading::default();
        assert_eq!(reading.add(b"{\"a\""), None);
        assert_eq!(
            reading.add(b":1}\nafter"),
            Some(Received::Message(b"{\"a\":1}".to_vec()))
        );

        let mut reading = Reading::default();
        assert_eq!(reading.add(b"{}"), None);
        assert_eq!(reading.end(), Received::Message(b"{}".to_vec()));

        assert_eq!(Reading::default().end(), Received::Empty);
        assert_eq!(Reading::default().add(b"\n"), Some(Received::Empty));
    }

    #[test]
    fn a_request_past_the_bound_is_refused_whether_or_not_it_ends() {
        let mut reading = Reading::default();
        assert_eq!(reading.add(&vec![b'x'; MAXIMUM_MESSAGE_BYTE_COUNT]), None);
        assert_eq!(reading.add(b"x"), Some(Received::TooLarge));

        let mut reading = Reading::default();
        assert_eq!(reading.add(&vec![b'x'; MAXIMUM_MESSAGE_BYTE_COUNT]), None);
        assert_eq!(
            reading.end(),
            Received::Message(vec![b'x'; MAXIMUM_MESSAGE_BYTE_COUNT])
        );
    }

    /// The app listens where the sender sends for every spelling of the enclosing folder, and its
    /// own files are in the folder the pipe is named after.
    #[test]
    fn the_folder_and_the_senders_pipe_go_together() {
        use agent_watch_sender::channel::{pipe_name, windows_endpoint};
        for (appdata, support) in [
            (r"C:\Users\Me\AppData\Roaming", None),
            (r"C:\Users\Me\AppData\Roaming\", None),
            (r"C:\Users\Me\AppData\Roaming", Some(r"C:\scratch\\")),
            (r"C:\Users\Me\AppData\Roaming", Some("C:/scratch/")),
            (r"C:\Users\Me\AppData\Roaming", Some("")),
        ] {
            let variable = |name: &str| match name {
                "APPDATA" => Some(appdata.to_owned()),
                "AGENT_WATCH_SUPPORT_DIR" => support.map(str::to_owned),
                _ => None,
            };
            for debug in [false, true] {
                let folder = support_folder_in(variable, debug).expect("a folder");
                assert_eq!(
                    pipe_name(&folder),
                    windows_endpoint(variable, debug),
                    "{appdata} {support:?} {debug}"
                );
            }
        }
        assert_eq!(support_folder_in(|_| None, true), None);
    }
}
