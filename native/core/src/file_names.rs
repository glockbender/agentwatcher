//! What Windows does with a file's name and a path's spelling, as rules over text: the names it
//! reserves, and the plain spelling of a path it resolved. The shells and the sender ask the disk;
//! the rules are here, so that two places that compare paths spell them alike.

use std::borrow::Cow;

/// The device names a file name may not begin with on Windows, compared without regard to
/// letter case: Windows' list, the superscript digits included. Windows 10.0.22621 writes
/// `CON.json` and the rest as files (Measured on Windows 10.0.22621); Microsoft's naming rules
/// reserve them with any extension on earlier Windows, and a themes folder may travel.
const DEVICE_NAMES: [&str; 30] = [
    "CON",
    "PRN",
    "AUX",
    "NUL",
    "COM0",
    "COM1",
    "COM2",
    "COM3",
    "COM4",
    "COM5",
    "COM6",
    "COM7",
    "COM8",
    "COM9",
    "COM\u{b9}",
    "COM\u{b2}",
    "COM\u{b3}",
    "LPT0",
    "LPT1",
    "LPT2",
    "LPT3",
    "LPT4",
    "LPT5",
    "LPT6",
    "LPT7",
    "LPT8",
    "LPT9",
    "LPT\u{b9}",
    "LPT\u{b2}",
    "LPT\u{b3}",
];

/// Whether `base`, a name before its first dot with trailing spaces dropped, is a device's.
pub(crate) fn is_device_name(base: &str) -> bool {
    DEVICE_NAMES
        .iter()
        .any(|device| device.eq_ignore_ascii_case(base))
}

/// Whether Windows reads the file name `name` as something else: a device such as `NUL` or
/// `COM1`, whatever its extension, or a name ending in a dot or a space, which it drops.
pub fn read_as_another_name(name: &str) -> bool {
    let base = name.split('.').next().unwrap_or_default().trim_end();
    name.ends_with(['.', ' ']) || is_device_name(base)
}

/// The length a path's plain spelling stays under, Windows' old limit: past it only the
/// verbatim spelling opens the file.
const PLAIN_LIMIT: usize = 260;

/// `resolved`, a path as Windows resolves it (`std::fs::canonicalize`: `\\?\C:\…` or
/// `\\?\UNC\server\share\…`), in the plain spelling a person, Git and PowerShell write —
/// `C:\…` or `\\server\share\…` — where that spelling names the same file: under the old length
/// limit, with backslashes only, and with no component Windows would read as another name. Any
/// other path is given back as it is.
///
/// The one spelling of a resolved folder: the app compares and the sender hashes what this
/// answers, so a folder is one label on both sides.
pub fn plain_spelling(resolved: &str) -> Cow<'_, str> {
    let plain = if let Some(share) = resolved.strip_prefix(r"\\?\UNC\") {
        Cow::Owned(format!(r"\\{share}"))
    } else if let Some(rest) = resolved.strip_prefix(r"\\?\") {
        let drive =
            matches!(rest.as_bytes(), [letter, b':', b'\\', ..] if letter.is_ascii_alphabetic());
        if !drive {
            return Cow::Borrowed(resolved);
        }
        Cow::Borrowed(rest)
    } else {
        return Cow::Borrowed(resolved);
    };
    let changed = plain
        .trim_start_matches('\\')
        .split('\\')
        .skip(1)
        .enumerate()
        .any(|(index, name)| (name.is_empty() && index > 0) || read_as_another_name(name));
    if plain.len() >= PLAIN_LIMIT || plain.contains('/') || changed {
        Cow::Borrowed(resolved)
    } else {
        plain
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_resolved_path_is_spelled_plainly_where_the_plain_form_names_the_same_file() {
        assert_eq!(plain_spelling(r"\\?\C:\Work\repo"), r"C:\Work\repo");
        assert_eq!(plain_spelling(r"\\?\C:\"), r"C:\");
        assert_eq!(
            plain_spelling(r"\\?\UNC\server\share\repo"),
            r"\\server\share\repo"
        );
        assert_eq!(plain_spelling(r"C:\Work"), r"C:\Work");
        assert_eq!(plain_spelling("/Users/me/work"), "/Users/me/work");
        for kept in [
            r"\\?\Volume{0b1c}\Work",
            r"\\?\C:\Work\trailing.",
            r"\\?\C:\Work\space \x",
            r"\\?\C:\Work\NUL.txt",
            r"\\?\C:\Work\com1",
            r"\\?\C:\Work/with slash",
            r"\\?\C:\Work\\double",
        ] {
            assert_eq!(plain_spelling(kept), kept);
        }
        let long = format!(r"\\?\C:\{}", "a".repeat(PLAIN_LIMIT));
        assert_eq!(plain_spelling(&long), long);
        let under = format!(r"\\?\C:\{}", "a".repeat(PLAIN_LIMIT - 4));
        assert_eq!(plain_spelling(&under), &under[4..]);
    }

    #[test]
    fn a_name_windows_reads_as_another_is_known() {
        for name in [
            "NUL",
            "nul.txt",
            "COM1",
            "lpt\u{b9}.log",
            "CON .json",
            "trailing.",
            "space ",
        ] {
            assert!(read_as_another_name(name), "{name}");
        }
        for name in ["CONSOLE", "COM10", "a.b", "NULL", ".git"] {
            assert!(!read_as_another_name(name), "{name}");
        }
    }
}
