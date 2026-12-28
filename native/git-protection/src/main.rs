#![cfg_attr(not(windows), forbid(unsafe_code))]

mod confirmation;
mod domain;
mod git;
mod hook;
mod levels;
mod process;
#[cfg(feature = "mcp-fixture")]
mod protocol;
mod push;
mod system;
mod window;

/// The most a request on standard input may hold, and how long the caller has to write it.
const MAX_REQUEST_BYTES: u64 = 1024 * 1024;
const REQUEST_WAIT: std::time::Duration = std::time::Duration::from_secs(10);

/// The request `push -` reads from standard input: a PowerShell 5.1 argument loses its `"`, a
/// pipe keeps them (docs/research/windows-port-stages.md, step 1.7). PowerShell writes a byte order mark ahead of
/// UTF-8, sometimes two (measured on Claude Code 2.1.335 and Codex 0.174.0-alpha.17, Windows
/// 10.0.22621), and a line end after it; both are passed over.
fn request_from_input() -> Result<String, String> {
    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let read = std::io::Read::read_to_end(
            &mut std::io::Read::take(std::io::stdin(), MAX_REQUEST_BYTES + 1),
            &mut bytes,
        );
        let _ = sender.send(read.map(|_| bytes));
    });
    let bytes = match receiver.recv_timeout(REQUEST_WAIT) {
        Ok(Ok(bytes)) => bytes,
        Ok(Err(_)) => return Err("The push request could not be read.".into()),
        Err(_) => return Err("No push request arrived on standard input.".into()),
    };
    if bytes.len() as u64 > MAX_REQUEST_BYTES {
        return Err("The push request is too large.".into());
    }
    let text = String::from_utf8(bytes).map_err(|_| "The push request is not UTF-8 text.")?;
    Ok(text.trim_start_matches('\u{feff}').to_owned())
}

/// The push arguments in `request`. The advice to Codex on Windows writes each `"` of the JSON as
/// `\"` (ADR-0038): Windows PowerShell 5.1 hands the program the text without the backslashes, but
/// PowerShell 7, which Codex prefers where it is installed, passes an argument as written. JSON
/// never opens with `{\"`, so such a text is read once more with `\"` as `"`.
fn arguments(request: &str) -> Result<domain::Arguments, String> {
    serde_json::from_str(request)
        .or_else(|error| match request.strip_prefix("{\\\"") {
            Some(_) => serde_json::from_str(&request.replace("\\\"", "\"")),
            None => Err(error),
        })
        .map_err(|_| "Expected one JSON object containing valid push arguments.".into())
}

fn push_once(request: &str) -> Result<(), String> {
    let request = if request == "-" {
        request_from_input()?
    } else {
        request.to_owned()
    };
    let args = arguments(&request)?;
    let cancel = process::Cancellation::for_command()?;
    let result = push::execute(&args, &cancel, true, |form, deadline| {
        window::confirm(form, &cancel, deadline)
    })?;
    // The reader may already be gone when cancellation came from closing the chat.
    std::io::Write::write_fmt(&mut std::io::stdout().lock(), format_args!("{result}\n"))
        .map_err(|_| "The caller stopped listening.")?;
    if result["status"] == "completed" {
        Ok(())
    } else {
        Err("The push did not complete.".into())
    }
}

fn main() {
    system::answer_errors_without_windows();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.as_slice() {
        #[cfg(feature = "paid-checks")]
        [cmd, host] if cmd == "paid-check" && matches!(host.as_str(), "codex" | "claude") => {
            hook::paid::run(host)
        }
        [cmd, arguments @ ..] if cmd == "hook" => hook::run(arguments),
        [cmd, request] if cmd == "push" => push_once(request),
        #[cfg(feature = "mcp-fixture")]
        [] => protocol::run(!cfg!(target_os = "macos")),
        #[cfg(feature = "mcp-fixture")]
        [flag] if flag == "--mcp-forms" => protocol::run(!cfg!(target_os = "macos")),
        #[cfg(feature = "mcp-fixture")]
        [flag] if flag == "--client-forms" => protocol::run(true),
        [flag] if flag == "--version" => {
            println!("agent-watch-git {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        [flag, request] if flag == "--confirmation-window" => {
            window::show(request).map(|answer| println!("{answer}"))
        }
        _ => Err("Usage: agent-watch-git push <JSON object> | push - | --version".into()),
    };
    if let Err(message) = result {
        eprintln!("{message}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::arguments;

    /// The request as Windows PowerShell 5.1 and as PowerShell 7 hand it over reads the same;
    /// `\"` is undone only where the text could not be JSON as it stands.
    #[test]
    fn a_request_reads_the_same_with_its_quotes_escaped() {
        let plain = r#"{"repository":"C:/work/repo","destination":"refs/heads/main","reason":"it's\u0020a\u0022trial\u0022"}"#;
        let escaped = plain.replace('"', "\\\"");
        for text in [plain, &escaped] {
            let read = arguments(text).unwrap();
            assert_eq!(read.repository, "C:/work/repo");
            assert_eq!(read.destination, "refs/heads/main");
            assert_eq!(read.reason.as_deref(), Some("it's a\"trial\""));
        }
        let quoted = r#"{"repository":"C:/r","destination":"refs/heads/x","reason":"say \"hi\""}"#;
        assert_eq!(
            arguments(quoted).unwrap().reason.as_deref(),
            Some("say \"hi\"")
        );
        for broken in [r"{\x}", r#" {\"repository\":\"C:/r\"}"#, r#"\"{}"#] {
            assert!(arguments(broken).is_err(), "{broken}");
        }
    }
}
