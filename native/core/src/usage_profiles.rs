//! What the Usage by profile page says about each agent folder's quota.
//!
//! A profile is the named local agent folder that produced the reading: it does not identify the
//! signed-in account. Claude's quota is read for the default folder alone; a Codex folder's comes
//! from its observed chats' transcripts. Reading the folders, the dates and the numbers as a
//! person's locale writes them are the caller's.

/// What to say about a Codex folder. `U` is the reading found in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CodexStatus<U> {
    /// Transcript reading is off, so no quota can be found.
    TranscriptsOff,
    /// The folder is being read for the first time.
    Reading,
    Found(U),
    /// The read ended with nothing dated.
    None,
}

/// A reading already shown stays while a newer one is read; with none yet, the page says it is
/// still reading rather than that there is nothing to find.
pub fn codex_status<U>(reads_transcripts: bool, usage: Option<U>, loading: bool) -> CodexStatus<U> {
    if !reads_transcripts {
        return CodexStatus::TranscriptsOff;
    }
    if let Some(usage) = usage {
        return CodexStatus::Found(usage);
    }
    if loading {
        CodexStatus::Reading
    } else {
        CodexStatus::None
    }
}

/// The note a Codex folder shows in place of a reading, or `None` when it shows one.
pub const fn codex_note<U>(status: &CodexStatus<U>) -> Option<&'static str> {
    match status {
        CodexStatus::TranscriptsOff => Some("Transcript reading is off in General settings."),
        CodexStatus::Reading => Some("Reading this profile’s transcripts…"),
        CodexStatus::Found(_) => None,
        CodexStatus::None => Some("No dated quota found in observed chats in this profile."),
    }
}

/// The note a Claude folder shows in place of a reading, or `None` when it shows one: only the
/// default folder has a quota to show.
pub const fn claude_note(is_default_folder: bool, has_reading: bool) -> Option<&'static str> {
    if !is_default_folder {
        Some("Claude quota is available for the default profile.")
    } else if has_reading {
        None
    } else {
        Some("No quota recorded for the default profile.")
    }
}

/// What is left of a window at the reading, in percent. Writing it with at most one decimal
/// place, as the person's locale does, is the caller's.
pub fn remaining_percent(used_percentage: f64) -> f64 {
    100.0 - used_percentage
}

pub const TITLE: &str = "Usage by profile";
pub const REFRESH: &str = "Refresh";
pub const PROFILE_NOTE: &str =
    "Each profile is a local agent folder. Its last reading may belong to a previous sign-in.";
pub const FIVE_HOURS: &str = "5 hours";
pub const SEVEN_DAYS: &str = "7 days";
pub const RENEWAL_UNKNOWN: &str = "Renewal unknown";
