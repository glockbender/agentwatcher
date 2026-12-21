//! The owner's tool for the Windows update feed's key (ADR-0057). It never prints a private key.
//!
//! - `agent-watch-feed-key new <key file>` makes a private key into a file that must not exist
//!   yet and prints its public key, the one the app is built with;
//! - `agent-watch-feed-key public <key file>` prints the public key of a key file;
//! - `agent-watch-feed-key sign <key file> <feed>` writes the feed's signature beside it, as
//!   `<feed>.sig`, and checks it against the public key before saying it is done;
//! - `agent-watch-feed-key verify <public key> <feed>` checks `<feed>.sig` against a public key,
//!   as the app does, and prints `verified`; the Mac's release probe runs it on a published feed.

use std::fs;
use std::io::Write;
use std::process::ExitCode;

use agent_watch_windows::update_feed::{SIGNATURE_SUFFIX, private_key, public_key, sign, verify};

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let answer = match arguments.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["new", key_file] => make(key_file),
        ["public", key_file] => read_key(key_file)
            .and_then(|seed| public_key(&seed).ok_or_else(|| format!("{key_file} holds no key"))),
        ["sign", key_file, feed] => sign_feed(key_file, feed),
        ["verify", key, feed] => verify_feed(key, feed),
        _ => Err(
            "usage: agent-watch-feed-key new|public <key file> | sign <key file> <feed> \
             | verify <public key> <feed>"
                .to_owned(),
        ),
    };
    match answer {
        Ok(line) => {
            println!("{line}");
            ExitCode::SUCCESS
        }
        Err(problem) => {
            eprintln!("{problem}");
            ExitCode::FAILURE
        }
    }
}

fn make(key_file: &str) -> Result<String, String> {
    // Off Windows there is no generator here: keys are made on the machine that releases.
    #[cfg(windows)]
    let random = agent_watch_windows::random_bytes();
    #[cfg(not(windows))]
    let random: Option<[u8; 32]> = None;
    let random = random.ok_or("the system gave no random bytes")?;
    let seed = private_key(random);
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(key_file)
        .map_err(|error| format!("{key_file}: {error}"))?;
    file.write_all(seed.as_bytes())
        .map_err(|error| format!("{key_file}: {error}"))?;
    public_key(&seed).ok_or_else(|| "the new key gave no public key".to_owned())
}

fn read_key(key_file: &str) -> Result<String, String> {
    fs::read_to_string(key_file).map_err(|error| format!("{key_file}: {error}"))
}

fn sign_feed(key_file: &str, feed: &str) -> Result<String, String> {
    let seed = read_key(key_file)?;
    let bytes = fs::read(feed).map_err(|error| format!("{feed}: {error}"))?;
    let signature = sign(&bytes, &seed).ok_or_else(|| format!("{key_file} holds no key"))?;
    let public = public_key(&seed).ok_or_else(|| format!("{key_file} holds no key"))?;
    verify(&bytes, &signature, &public).map_err(|refusal| refusal.text().to_owned())?;
    let target = format!("{feed}{SIGNATURE_SUFFIX}");
    fs::write(&target, &signature).map_err(|error| format!("{target}: {error}"))?;
    Ok(format!("signed {feed} for public key {public}"))
}

fn verify_feed(public: &str, feed: &str) -> Result<String, String> {
    let bytes = fs::read(feed).map_err(|error| format!("{feed}: {error}"))?;
    let source = format!("{feed}{SIGNATURE_SUFFIX}");
    let signature = fs::read_to_string(&source).map_err(|error| format!("{source}: {error}"))?;
    verify(&bytes, &signature, public).map_err(|refusal| refusal.text().to_owned())?;
    Ok("verified".to_owned())
}
