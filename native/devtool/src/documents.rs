use std::collections::BTreeMap;
use std::fs;
use std::path::{Component, Path};
use std::process::Command;

type Files = BTreeMap<String, String>;

macro_rules! re {
    ($pattern:literal) => {{
        static PATTERN: std::sync::LazyLock<regex::Regex> =
            std::sync::LazyLock::new(|| regex::Regex::new($pattern).unwrap());
        &*PATTERN
    }};
}

mod checks;
mod measurements;
#[cfg(test)]
mod tests;

fn frozen(name: &str) -> bool {
    name.starts_with("docs/research/") || name.starts_with("docs/articles/")
}

fn slug(heading: &str) -> String {
    re!(r"[^\w\- ]")
        .replace_all(&heading.trim().to_lowercase(), "")
        .replace(' ', "-")
}

fn heading(line: &str) -> Option<(usize, &str)> {
    let caps = re!(r"^(#+)\s+(.*?)\s*#*\s*$").captures(line)?;
    Some((caps[1].len(), caps.get(2)?.as_str()))
}

fn numbered_anchor(seen: &mut BTreeMap<String, usize>, title: &str) -> String {
    let base = slug(title);
    let count = seen.entry(base.clone()).or_default();
    let anchor = if *count == 0 {
        base
    } else {
        format!("{base}-{count}")
    };
    *count += 1;
    anchor
}

fn source_files() -> Result<Files, String> {
    let mut git = Command::new("git");
    git.args(["ls-files", "-z", "--cached"]);
    if let Some(index) = std::env::var_os("AGENT_WATCH_VERIFY_INDEX") {
        git.env("GIT_INDEX_FILE", index);
    } else {
        git.args(["--others", "--exclude-standard"]);
    }
    let list = git.output().map_err(|e| e.to_string())?;
    if !list.status.success() {
        return Err(String::from_utf8_lossy(&list.stderr).into_owned());
    }
    let mut files = Files::new();
    for name in list
        .stdout
        .split(|c| *c == 0)
        .filter_map(|s| std::str::from_utf8(s).ok())
    {
        let path = Path::new(name);
        if !matches!(
            path.extension().and_then(|s| s.to_str()),
            Some("md" | "swift" | "rs" | "py" | "sh" | "yml" | "plist")
        ) {
            continue;
        }
        match fs::read_to_string(path) {
            Ok(text) => {
                files.insert(name.into(), text.replace("\r\n", "\n").replace('\r', "\n"));
            }
            // Listed by git and deleted in the working tree. A file that is there and is not text
            // is an error: a check that skipped it would call it clean.
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("{name}: {e}")),
        }
    }
    Ok(files)
}

/// What is wrong with the list of the README's clips. The half that records them reads the
/// list, and it builds on Unix alone; elsewhere the check says that it left them out.
#[cfg(unix)]
fn readme_clips() -> Option<String> {
    crate::media::check_readme_assets(Path::new(".")).err()
}

#[cfg(not(unix))]
fn readme_clips() -> Option<String> {
    eprintln!("check-docs: the README's clips are not checked on this system");
    None
}

fn finish(errors: Vec<String>) -> Result<(), String> {
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors.join("\n"))
    }
}

pub fn run(command: &str, args: &[String]) -> Result<(), String> {
    match (command, args) {
        ("check-docs", []) => {
            let files = source_files()?;
            let mut problems: Vec<_> = checks::CHECKS
                .iter()
                .flat_map(|check| check(&files))
                .collect();
            problems.extend(readme_clips());
            finish(problems)
        }
        ("check-troubleshooting", []) => {
            let read = |p| fs::read_to_string(p).map_err(|e| format!("{p}: {e}"));
            finish(
                checks::troubleshooting(&read("TROUBLESHOOTING.md")?, &read("README.md")?)
                    .into_iter()
                    .map(|message| format!("TROUBLESHOOTING.md: {message}"))
                    .collect(),
            )
        }
        ("measurements", args) if args.is_empty() || args == ["--check"] => {
            let (rows, mut errors) = measurements::collect(&source_files()?);
            let text = measurements::render(rows);
            if args.is_empty() {
                fs::write(measurements::OUTPUT, text).map_err(|e| e.to_string())?;
            } else if fs::read_to_string(measurements::OUTPUT).map_err(|e| e.to_string())? != text {
                errors.push(format!(
                    "{} is stale; run `task measurements`",
                    measurements::OUTPUT
                ));
            }
            finish(errors)
        }
        _ => Err(format!("invalid arguments for {command}: {args:?}")),
    }
}
