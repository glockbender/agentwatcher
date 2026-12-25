//! The arguments in what macOS keeps of how a process was started (`KERN_PROCARGS2`), read as
//! `AgentProcessLocator.parseStartBuffer` reads them in Swift.
//!
//! The buffer is a count in the machine's byte order, the path the process was executed from,
//! padding, that many NUL-terminated arguments, then the environment. The path is skipped rather
//! than returned. The environment is not read here: the sender asks nothing of it.

/// The arguments of a start buffer. A buffer too short for its count holds none; an argument the
/// buffer ends inside is left out; bytes that are not UTF-8 are read leniently.
pub(crate) fn arguments(buffer: &[u8]) -> Vec<String> {
    let Some((count, rest)) = buffer.split_first_chunk::<4>() else {
        return Vec::new();
    };
    // A negative count asks for no argument, as Swift's comparison with it does.
    let count = usize::try_from(i32::from_ne_bytes(*count)).unwrap_or(0);
    // The executed path, then the padding after it: every NUL, as Swift skips them, so an empty
    // first argument goes with the padding.
    let after_path = rest
        .iter()
        .position(|byte| *byte == 0)
        .unwrap_or(rest.len());
    let words = rest.get(after_path..).unwrap_or_default();
    let start = words
        .iter()
        .position(|byte| *byte != 0)
        .unwrap_or(words.len());
    let words = words.get(start..).unwrap_or_default();

    // `split` yields a last piece after the last NUL: the argument the buffer ends inside, or an
    // empty piece. Neither is a whole argument.
    let mut pieces: Vec<&[u8]> = words.split(|byte| *byte == 0).collect();
    pieces.pop();
    pieces
        .into_iter()
        .take(count)
        .map(|word| String::from_utf8_lossy(word).into_owned())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::arguments;

    fn buffer(count: i32, words: &[&str]) -> Vec<u8> {
        let mut buffer = count.to_ne_bytes().to_vec();
        for word in words {
            buffer.extend_from_slice(word.as_bytes());
            buffer.push(0);
        }
        buffer
    }

    /// The case of the Swift `ProcessResourceSamplerTests` under its name; Rust reads the arguments only.
    #[test]
    fn start_buffer_holds_arguments_then_environment() {
        let words = [
            "/bin/x",
            "",
            "",
            "a",
            "",
            "K=V",
            "CLAUDE_CODE_SESSION_ID=abc",
            "",
            "",
            "executable_path=/bin/x",
        ];
        assert_eq!(arguments(&buffer(2, &words)), ["a", ""]);
    }

    /// Rust only: the edges of `parseStartBuffer`, held as Swift reads them.
    #[test]
    fn a_short_or_unfinished_buffer_holds_what_ended_in_it() {
        assert!(arguments(&[]).is_empty());
        assert!(
            arguments(&2_i32.to_ne_bytes()).is_empty(),
            "a count and nothing after it"
        );
        assert!(
            arguments(&buffer(-1, &["/bin/x", "a"])).is_empty(),
            "a negative count"
        );
        assert_eq!(
            arguments(&buffer(9, &["/bin/x", "a", "b"])),
            ["a", "b"],
            "a count too large"
        );

        let mut unfinished = buffer(2, &["/bin/x", "a"]);
        unfinished.extend_from_slice(b"cut");
        assert_eq!(
            arguments(&unfinished),
            ["a"],
            "the argument the buffer ends inside"
        );

        let mut lenient = buffer(1, &["/bin/x"]);
        lenient.extend_from_slice(&[b'a', 0xFF, 0]);
        assert_eq!(arguments(&lenient), ["a\u{FFFD}"]);
    }
}
