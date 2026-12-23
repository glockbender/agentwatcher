use crate::levels::{Level, Operation};
use serde::Deserialize;
use serde_json::{Value, json};
use std::path::Path;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Arguments {
    pub repository: String,
    #[serde(default = "default_remote")]
    pub remote: String,
    pub destination: String,
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default, deserialize_with = "source_argument")]
    pub source: Option<String>,
    #[serde(default)]
    pub force: bool,
    #[serde(default)]
    pub delete: bool,
}

fn source_argument<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<String>, D::Error> {
    String::deserialize(deserializer).map(Some)
}

fn default_remote() -> String {
    "origin".into()
}

pub fn valid_text(text: &str) -> bool {
    !text.is_empty() && !text.chars().any(|c| c.is_control() || rearranges(c))
}

/// Whether a character breaks a line or turns the writing direction, so that a window would show
/// a name or a reason otherwise than it is: U+2028, U+2029 and the bidirectional controls.
fn rearranges(c: char) -> bool {
    matches!(
        c,
        '\u{061C}'
            | '\u{200E}'
            | '\u{200F}'
            | '\u{2028}'..='\u{202E}'
            | '\u{2066}'..='\u{2069}'
    )
}

/// Whether a branch, named without `refs/heads/`, is one every rule protects. Letter case is
/// ignored: a disk that ignores it keeps `Main` and `main` in one file.
pub fn main_branch(branch: &str) -> bool {
    branch.eq_ignore_ascii_case("main") || branch.eq_ignore_ascii_case("master")
}

pub fn valid_oid(oid: &str) -> bool {
    matches!(oid.len(), 40 | 64)
        && oid
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

pub fn repository_name(url: &str) -> Result<String, String> {
    if !valid_text(url) || url.starts_with('-') {
        return Err("The push URL is not supported.".into());
    }
    let (path, local) = if let Some((scheme, rest)) = url.split_once("://") {
        if !matches!(scheme, "https" | "ssh" | "file") || rest.contains(['?', '#']) {
            return Err(
                "Only HTTPS, SSH and local file URLs without query or fragment are supported."
                    .into(),
            );
        }
        let (authority, path) = rest
            .split_once('/')
            .ok_or("The URL needs a repository path.")?;
        if scheme == "file" {
            if !authority.is_empty() {
                return Err("Only local file URLs are supported.".into());
            }
        } else {
            let host = if let Some((user, host)) = authority.split_once('@') {
                if scheme != "ssh" || user.is_empty() || user.contains(':') {
                    return Err("Use a push URL without embedded credentials.".into());
                }
                host
            } else {
                authority
            };
            if host.is_empty()
                || !host
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b".-:[]".contains(&b))
            {
                return Err("The push URL needs a valid host.".into());
            }
        }
        let bytes = path.as_bytes();
        let mut decoded = Vec::new();
        let mut index = 0;
        while index < bytes.len() {
            if bytes[index] == b'%' {
                let hex = path
                    .get(index + 1..index + 3)
                    .ok_or("Invalid URL escape.")?;
                decoded.push(u8::from_str_radix(hex, 16).map_err(|_| "Invalid URL escape.")?);
                index += 3;
            } else {
                decoded.push(bytes[index]);
                index += 1;
            }
        }
        let decoded = String::from_utf8(decoded).map_err(|_| "Invalid URL text.")?;
        // On Windows a `file` URL holds a drive path, `file:///C:/work/repo.git`; anything else
        // is a network share or a path on whichever drive is current.
        if scheme == "file" && cfg!(windows) && reading(&decoded, true) != Reading::Local {
            return Err("A file URL needs a drive path such as file:///C:/repo.git.".into());
        }
        (decoded, scheme == "file")
    } else if reading(url, cfg!(windows)) == Reading::Unsupported {
        return Err("Use an absolute local path on this computer or an HTTPS/SSH push URL.".into());
    } else if local_path(url) {
        (url.to_owned(), true)
    } else if let Some((host, path)) = url.split_once(':') {
        if host.is_empty()
            || path.is_empty()
            || path.contains(':')
            || !host
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b".-_@".contains(&b))
        {
            return Err("The SSH destination is not supported.".into());
        }
        (path.to_owned(), false)
    } else {
        return Err("Use an absolute local path or an HTTPS/SSH push URL.".into());
    };
    if !valid_text(&path) {
        return Err("The repository path contains control characters.".into());
    }
    let path = path.trim_end_matches(if local && cfg!(windows) {
        &['/', '\\'][..]
    } else {
        &['/'][..]
    });
    let path = path.strip_suffix(".git").unwrap_or(path);
    let name = if local {
        Path::new(path)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("")
    } else {
        path.trim_start_matches('/')
    };
    if matches!(name, "" | "." | "..") {
        return Err("The URL does not identify a repository.".into());
    }
    Ok(name.into())
}

/// How Git reads a push URL without a scheme.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Reading {
    /// A path on this computer.
    Local,
    /// `host:path`, or nothing Git accepts.
    Host,
    /// Not a path the checks accept, though Git for Windows may read it as one: a drive-relative
    /// path such as `C:repo.git`, a path on the current drive such as `/repo.git`, a network
    /// share such as `//server/share/repo.git`, or a drive path Windows would not take as it is.
    Unsupported,
}

/// Git for Windows reads a drive letter and a colon as the start of a path, where Git elsewhere
/// reads the host `C`, but only when Windows accepts the rest as a path: otherwise it dials the
/// host `C` too. `windows` says which Git asks, so both readings are tested everywhere.
fn reading(url: &str, windows: bool) -> Reading {
    let bytes = url.as_bytes();
    if windows && matches!(bytes, [letter, b':', ..] if letter.is_ascii_alphabetic()) {
        let rest = &url[2..];
        if rest.starts_with(['/', '\\'])
            && !rest.contains(['<', '>', ':', '"', '|', '?', '*'])
            && !rest.split(['/', '\\']).any(windows_changes_name)
        {
            Reading::Local
        } else {
            Reading::Unsupported
        }
    } else if windows && url.starts_with('/') {
        Reading::Unsupported
    } else if url.starts_with('/') {
        Reading::Local
    } else {
        Reading::Host
    }
}

/// Whether Windows reads the file name `name` as something else: a device such as `NUL` or
/// `COM1`, whatever its extension, or a name ending in a dot or a space, which it drops.
pub fn windows_changes_name(name: &str) -> bool {
    const DEVICES: [&str; 4] = ["CON", "PRN", "AUX", "NUL"];
    let stem = name.split('.').next().unwrap_or_default().trim_end();
    let numbered = |prefix: &str| {
        stem.get(..3)
            .is_some_and(|start| start.eq_ignore_ascii_case(prefix))
            && stem[3..].chars().count() == 1
            && stem[3..]
                .chars()
                .all(|c| c.is_ascii_digit() || "¹²³".contains(c))
    };
    name.ends_with(['.', ' '])
        || DEVICES
            .iter()
            .any(|device| stem.eq_ignore_ascii_case(device))
        || numbered("COM")
        || numbered("LPT")
}

/// Whether the push URL, without a scheme, is a path on this computer.
fn local_path(url: &str) -> bool {
    reading(url, cfg!(windows)) == Reading::Local
}

/// Whether the push URL names a repository on this computer, as a path or a `file` URL.
pub fn on_this_computer(url: &str) -> bool {
    local_path(url) || url.starts_with("file:///")
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Risk {
    PushBranch,
    ProtectedBranch,
    ForceUpdate,
    DeleteBranch,
    DeleteProtectedBranch,
    DeleteTag,
}

pub struct Plan {
    pub repository: String,
    pub git_directory: String,
    pub remote: String,
    pub url: String,
    pub name: String,
    pub destination: String,
    pub source: String,
    pub new: String,
    pub old: String,
    pub delete: bool,
    pub operation: Operation,
    pub risks: Vec<Risk>,
    /// How many windows the operation needs. `Level::Name` for every operation the branch
    /// types do not govern, which is what those operations always asked for.
    pub level: Level,
    /// The branch type that chose the level, shown to the person and in a refusal.
    pub branch_type: Option<String>,
    /// The Windows confirmation window takes input a program made (ADR-0037), as the rules file
    /// said when the operation was prepared.
    pub window_accepts_program_input: bool,
    pub reason: Option<String>,
    pub remote_options: Vec<String>,
    pub command: Vec<String>,
}

pub fn quote(text: &str) -> String {
    if !text.is_empty()
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_@%+=:,./-".contains(&b))
    {
        text.into()
    } else {
        format!("'{}'", text.replace('\'', "'\"'\"'"))
    }
}

/// One word for PowerShell: `'…'` is read literally there, with a quote doubled. PowerShell
/// takes the typographic quotes `‘ ’ ‚ ‛` for `'` as well, so they are doubled too. A word stays
/// bare only when PowerShell passes it on unchanged: no `,` `;` `@` `$` braces or backtick, and no
/// dash before anything but letters — Windows PowerShell splits `-a.b` at the dot.
pub fn quote_powershell(text: &str) -> String {
    let plain = |b: u8| b.is_ascii_alphanumeric() || b"_./\\:=".contains(&b);
    let bare = match text.as_bytes() {
        [] => false,
        [b'-', rest @ ..] => !rest.is_empty() && rest.iter().all(u8::is_ascii_alphabetic),
        bytes => bytes.iter().copied().all(plain),
    };
    if bare {
        text.into()
    } else {
        let mut quoted = String::from("'");
        for c in text.chars() {
            quoted.push(c);
            if matches!(c, '\'' | '\u{2018}' | '\u{2019}' | '\u{201A}' | '\u{201B}') {
                quoted.push(c);
            }
        }
        quoted.push('\'');
        quoted
    }
}

/// The command a person runs by hand: in a POSIX shell, or in PowerShell on Windows, where a
/// quoted program needs the call operator.
fn manual_command(words: &[String], windows: bool) -> String {
    if windows {
        let words: Vec<_> = words.iter().map(|word| quote_powershell(word)).collect();
        format!("& {}", words.join(" "))
    } else {
        let words: Vec<_> = words.iter().map(|word| quote(word)).collect();
        words.join(" ")
    }
}

impl Plan {
    /// One window whose button runs the operation; there is no step with the repository name.
    pub fn single_click(&self) -> bool {
        self.level == Level::Click
    }

    pub fn stopped(&self, reason: &str) -> Value {
        json!({"status":"not_pushed", "message":format!("{reason} Do not retry automatically. The user may run the command in a terminal."), "repository":self.name, "manual_command":manual_command(&self.command, cfg!(windows))})
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urls_and_quoted_commands() {
        for url in [
            "git@example.invalid:owner/project.git",
            "https://example.invalid/owner/project.git",
            "ssh://git@example.invalid/owner/project.git",
        ] {
            assert_eq!(repository_name(url).unwrap(), "owner/project");
        }
        for url in [
            "ext::bad command",
            "https://user@host/project",
            "ssh://u:p@host/p",
            "https://host/p?token=x",
            "https://host/p#fragment",
            "relative",
            "file://remote/p",
            "https://host/p%0a",
        ] {
            assert!(repository_name(url).is_err(), "{url}");
        }
        assert_eq!(quote("a'b $()"), "'a'\"'\"'b $()'");
    }

    /// A window shows these texts, so nothing in one may break its line or turn its direction.
    #[test]
    fn a_text_that_would_look_otherwise_in_a_window_is_refused() {
        for c in "\u{61C}\u{200E}\u{200F}\u{2028}\u{2029}\u{202A}\u{202E}\u{2066}\u{2069}\n\u{7F}"
            .chars()
        {
            assert!(!valid_text(&format!("a{c}b")), "{c:?}");
            assert!(
                repository_name(&format!("https://host/a{c}b")).is_err(),
                "{c:?}"
            );
        }
        for text in ["ветка/обычная", "עברית", "👩\u{200D}💻", "a b"] {
            assert!(valid_text(text), "{text}");
        }
    }

    #[test]
    fn the_manual_command_is_quoted_for_the_shell_of_its_system() {
        let words: Vec<String> = [
            r"C:\Program Files\Git\cmd\git.exe",
            "-C",
            r"C:\work\it's here",
            "-c",
            "remote.origin.pushurl=",
            "--porcelain",
            "--force-with-lease=refs/heads/main:",
            "--",
            "origin",
            "a,b@c$d",
            "x’;Write-Output INJECTED;’",
            "",
        ]
        .map(String::from)
        .to_vec();
        assert_eq!(
            manual_command(&words, true),
            r"& 'C:\Program Files\Git\cmd\git.exe' -C 'C:\work\it''s here' -c remote.origin.pushurl= '--porcelain' '--force-with-lease=refs/heads/main:' '--' origin 'a,b@c$d' 'x’’;Write-Output INJECTED;’’' ''"
        );
        assert_eq!(
            manual_command(&words, false),
            r#"'C:\Program Files\Git\cmd\git.exe' -C 'C:\work\it'"'"'s here' -c remote.origin.pushurl= --porcelain --force-with-lease=refs/heads/main: -- origin 'a,b@c$d' 'x’;Write-Output INJECTED;’' ''"#
        );
    }

    #[test]
    fn a_drive_letter_is_a_path_only_to_git_for_windows() {
        for (url, windows, unix) in [
            ("/work/repo.git", Reading::Unsupported, Reading::Local),
            ("C:/work/nul/repo.git", Reading::Unsupported, Reading::Host),
            (
                "C:/work/COM1.txt/repo.git",
                Reading::Unsupported,
                Reading::Host,
            ),
            (
                r"C:\work\name.\repo.git",
                Reading::Unsupported,
                Reading::Host,
            ),
            (
                r"C:\work\name \repo.git",
                Reading::Unsupported,
                Reading::Host,
            ),
            (r"C:\work\a|b.git", Reading::Unsupported, Reading::Host),
            ("C:/work/a:b.git", Reading::Unsupported, Reading::Host),
            ("C:/work/console/repo.git", Reading::Local, Reading::Host),
            ("C:/work/repo.git", Reading::Local, Reading::Host),
            (r"C:\work\repo.git", Reading::Local, Reading::Host),
            ("c:/work/repo.git", Reading::Local, Reading::Host),
            ("C:repo.git", Reading::Unsupported, Reading::Host),
            (
                "//server/share/repo.git",
                Reading::Unsupported,
                Reading::Local,
            ),
            (
                "git@example.invalid:owner/project.git",
                Reading::Host,
                Reading::Host,
            ),
            ("example.invalid:project.git", Reading::Host, Reading::Host),
        ] {
            assert_eq!(reading(url, true), windows, "{url} on Windows");
            assert_eq!(reading(url, false), unix, "{url} elsewhere");
        }
    }

    #[test]
    fn a_local_destination_is_named_by_its_folder() {
        let urls: &[&str] = if cfg!(windows) {
            &[
                r"C:\work\destination.git",
                "C:/work/destination.git/",
                r"C:\work\destination\",
                r"C:\work\destination.git\",
                "file:///C:/work/destination.git",
            ]
        } else {
            &[
                "/work/destination.git",
                "/work/destination.git/",
                "/work/destination/",
                "file:///work/destination.git",
            ]
        };
        for url in urls {
            assert_eq!(repository_name(url).unwrap(), "destination", "{url}");
        }
        let refused: &[&str] = if cfg!(windows) {
            &[
                "C:repo.git",
                "//server/share/repo.git",
                r"\\server\share\repo.git",
                "file:////server/share/repo.git",
                "file:///repo.git",
                "file:///C:/work/nul/repo.git",
            ]
        } else {
            &["relative/repo.git"]
        };
        for url in refused {
            assert!(repository_name(url).is_err(), "{url}");
        }
    }
}
