//! The command Git protection's hook is on macOS, and which commands are the app's own.
//!
//! The hook is a script in the app's bundle, and the bundle may be gone or slow to open while the
//! agent waits: so the command is a launcher that bounds the script's time, and a refusal the
//! agent reads when the script could not run at all. An agent whose hook only failed would run
//! the command unchecked.

use crate::agent_install::{shell_quoted, shell_unquoted};
use crate::wire::AgentSource;

/// The hook's script inside the app's bundle.
pub const HOOK_SCRIPT: &str = "/Contents/Resources/GitProtection/hooks/git-guard.sh";

/// Starts the outer deadline before opening the bundle. The timer stops the launcher group, so
/// the agent gets a denial; the hook itself bounds the Git processes it starts.
const LAUNCHER: &str = r#"set -m
exec 3<&0
/bin/bash "$@" <&3 3<&- &
worker=$!
(/bin/sleep 8; kill -KILL -- "-$worker" 2>/dev/null || :) 3<&- &
timer=$!
wait "$worker" 2>/dev/null
status=$?
kill -TERM -- "-$timer" 2>/dev/null || :
wait "$timer" 2>/dev/null || :
exit "$status""#;

/// What the agent is answered when the launcher fails: a denial, while the bundle is absent too.
const FAILED_HOOK: &str = r#"{"hookSpecificOutput":{"hookEventName":"PreToolUse","permissionDecision":"deny","permissionDecisionReason":"Agent Watch Git: the installed hook could not run. Repair Git Hook in Agent Watch and try again."}}"#;

/// The first word of the command, before `-c` now and before the script in older versions.
const SHELL: &str = "/bin/bash ";

fn prefix() -> String {
    format!("{SHELL}-c {} agent-watch-git ", shell_quoted(LAUNCHER))
}

fn fallback() -> String {
    format!(" || /usr/bin/printf '%s\\n' {}", shell_quoted(FAILED_HOOK))
}

const fn host_words(source: AgentSource) -> &'static str {
    match source {
        AgentSource::Claude => "",
        AgentSource::Codex => " --host codex",
    }
}

/// The command the app writes into `source`'s profile for the script at `script`.
pub fn hook_command(script: &str, source: AgentSource) -> String {
    format!(
        "{}{}{}{}",
        prefix(),
        shell_quoted(script),
        host_words(source),
        fallback()
    )
}

/// Whether a command found in `source`'s profile is one the app wrote: for the script at
/// `script`, for the script of a bundle that moved since, or either in the form older versions
/// wrote, `/bin/bash` and the script alone.
pub fn is_our_command(command: &str, script: &str, source: AgentSource) -> bool {
    let current = command
        .strip_prefix(&prefix())
        .and_then(|rest| rest.strip_suffix(&fallback()));
    let (rest, app) = match (current, command.strip_prefix(SHELL)) {
        (Some(rest), _) => (rest, ".app"),
        // Only the older form is short enough to be somebody's own; a bundle under another name
        // never wrote it.
        (None, Some(rest)) => (rest, "/AgentWatch.app"),
        (None, None) => return false,
    };
    let Some(word) = rest.strip_suffix(host_words(source)) else {
        return false;
    };
    let named = shell_unquoted(word);
    shell_quoted(&named) == word
        && (named == script
            || named.starts_with('/')
                && named
                    .strip_suffix(HOOK_SCRIPT)
                    .is_some_and(|bundle| bundle.ends_with(app)))
}

/// Whether a profile that cannot be parsed may still hold the hook: its bytes name the script,
/// also in an encoding that puts zeros between the letters, such as UTF-16.
pub fn may_hold_the_hook(bytes: &[u8]) -> bool {
    let name = HOOK_SCRIPT.rsplit('/').next().unwrap_or(HOOK_SCRIPT);
    let letters: Vec<u8> = bytes.iter().copied().filter(|byte| *byte != 0).collect();
    letters
        .windows(name.len())
        .any(|part| part == name.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    const CLAUDE: AgentSource = AgentSource::Claude;
    const CODEX: AgentSource = AgentSource::Codex;

    #[test]
    fn a_command_is_ours_from_this_bundle_and_from_one_that_moved() {
        let here = format!("/A/Agent Watch's Test.app{HOOK_SCRIPT}");
        let moved = format!("/Users/me/Elsewhere/Agent Watch Beta.app{HOOK_SCRIPT}");
        for source in [CLAUDE, CODEX] {
            let command = hook_command(&here, source);
            assert!(is_our_command(&command, &here, source));
            assert!(is_our_command(&command, &moved, source));
            assert!(!is_our_command(
                &command,
                &here,
                if source == CLAUDE { CODEX } else { CLAUDE }
            ));
        }
    }

    #[test]
    fn the_older_form_is_ours_only_for_the_app_under_its_own_name() {
        let here = format!("/A/AgentWatch.app{HOOK_SCRIPT}");
        let old = |bundle: &str| {
            format!(
                "/bin/bash {}",
                shell_quoted(&format!("{bundle}{HOOK_SCRIPT}"))
            )
        };
        assert!(is_our_command(&old("/Old/AgentWatch.app"), &here, CLAUDE));
        assert!(is_our_command(
            &(old("/Old/AgentWatch.app") + " --host codex"),
            &here,
            CODEX
        ));
        assert!(!is_our_command(&old("/Old/Other.app"), &here, CLAUDE));
        assert!(!is_our_command(&old("Old/AgentWatch.app"), &here, CLAUDE));
        // Not one word, or not quoted as the app quotes it.
        assert!(!is_our_command(&format!("/bin/bash {here}"), &here, CLAUDE));
        assert!(!is_our_command("echo user-bash-hook", &here, CLAUDE));
    }

    #[test]
    fn a_broken_profile_may_hold_the_hook_when_it_names_the_script() {
        assert!(may_hold_the_hook(br#"{"hooks": "git-guard.sh"#));
        let utf16: Vec<u8> = "\"git-guard.sh\""
            .encode_utf16()
            .flat_map(u16::to_be_bytes)
            .collect();
        assert!(may_hold_the_hook(&utf16));
        assert!(!may_hold_the_hook(b"{"));
        assert!(!may_hold_the_hook(b""));
    }
}
