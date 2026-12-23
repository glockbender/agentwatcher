//! A recording talks to a real Claude Code, so its prompts cost money (`docs/paid-checks.md`).
//! Nothing is sent until the command names the number of prompts the owner agreed to.
use super::{NAMES, Result};
use std::env;
use std::sync::atomic::{AtomicU32, Ordering};

pub(super) const AGREED: &str = "AW_OWNER_AGREED_TO_PROMPTS";

/// How many prompts this command may still send.
static LEFT: AtomicU32 = AtomicU32::new(0);

/// The most prompts one `media` command sends. Fewer go out when a take has ended some sessions.
pub(super) fn prompts(args: &[&str]) -> u32 {
    match args {
        ["stage", "up" | "reset-settings"] => NAMES.len() as u32,
        ["take", "start" | "icon" | "fullscreen", ..] => 1,
        ["take", "menu" | "look"] => 2,
        ["take", "order"] => 3,
        _ => 0,
    }
}

/// Refuse to go on without the owner's yes to exactly this many prompts.
pub(super) fn ask(most: u32) -> Result {
    agreed(most, env::var(AGREED).ok().as_deref())?;
    LEFT.store(most, Ordering::Relaxed);
    Ok(())
}

fn agreed(most: u32, said: Option<&str>) -> Result {
    if most == 0 || said == Some(most.to_string().as_str()) {
        return Ok(());
    }
    Err(format!(
        "This is a paid run: up to {most} prompts to a real Claude Code. Ask the owner first; after a yes, start it again with {AGREED}={most}."
    ))
}

/// Count one prompt. A take that grew past its price stops instead of sending it.
pub(super) fn spend() -> Result {
    LEFT.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |left| {
        left.checked_sub(1)
    })
    .map(|_| ())
    .map_err(|_| {
        "This prompt is not in the number the owner agreed to: correct media/paid.rs".into()
    })
}

#[cfg(test)]
mod tests {
    use super::{agreed, prompts};

    #[test]
    fn a_paid_command_waits_for_a_yes_to_its_own_number() {
        assert!(agreed(7, None).unwrap_err().contains("up to 7 prompts"));
        assert!(agreed(7, Some("2")).is_err());
        assert!(agreed(7, Some("")).is_err());
        assert!(agreed(7, Some("7")).is_ok());
    }

    #[test]
    fn a_command_that_sends_nothing_does_not_ask() {
        for args in [
            &["stage", "down"][..],
            &["stage", "status"],
            &["take", "setup"],
            &["take", "rows"],
            &["take", "folders"],
            &["aw", "screen"],
        ] {
            assert!(agreed(prompts(args), None).is_ok(), "{args:?}");
        }
    }
}
