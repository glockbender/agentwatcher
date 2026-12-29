//! Small decisions shared by local checks and the release workflows.
use std::{env, fs, process::Command};

type R<T = ()> = Result<T, String>;
fn tag_version(tag: &str) -> R<&str> {
    tag.strip_prefix('v')
        .filter(|v| {
            v.starts_with(|c: char| c.is_ascii_digit())
                && v.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b".-+".contains(&b))
        })
        .ok_or_else(|| format!("Unexpected release tag {tag:?}"))
}
fn bundle_value(key: &str) -> R<String> {
    let output = Command::new("plutil")
        .args(["-extract", key, "raw", "-o", "-", "Resources/Info.plist"])
        .output()
        .map_err(|e| e.to_string())?;
    if !output.status.success() {
        return Err(format!("Missing {key} in Resources/Info.plist"));
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}
fn check_env(names: &[&str]) -> R {
    let missing: Vec<_> = names
        .iter()
        .filter(|n| env::var_os(n).is_none_or(|v| v.is_empty()))
        .copied()
        .collect();
    if missing.is_empty() {
        Ok(())
    } else {
        Err(format!("Missing release variables: {}", missing.join(", ")))
    }
}
fn status(c: &mut Command) -> R {
    let s = c.status().map_err(|e| e.to_string())?;
    if s.success() {
        Ok(())
    } else {
        Err(format!("{}: {s}", c.get_program().to_string_lossy()))
    }
}
fn draft(tag: &str) -> R {
    let version = tag_version(tag)?;
    let notes = fs::File::create("dist/notes.md").map_err(|e| e.to_string())?;
    let exe = env::current_exe().map_err(|e| e.to_string())?;
    status(
        Command::new(exe)
            .args(["release-notes", version])
            .stdout(notes),
    )?;
    let mut gh = Command::new("gh");
    gh.args([
        "release",
        "create",
        tag,
        "--draft",
        "--title",
        &format!("Agent Watch {version}"),
        "--notes-file",
        "dist/notes.md",
    ]);
    for extension in ["dmg", "dmg.sha256", "zip", "zip.sha256"] {
        gh.arg(format!("dist/AgentWatch-{version}.{extension}"));
    }
    status(gh.arg("dist/appcast.xml"))
}

pub(super) fn run(args: &[String]) -> R {
    let args: Vec<_> = args.iter().map(String::as_str).collect();
    match args.as_slice() {
        ["app-version", tag] => {
            let version = tag_version(tag)?;
            let bundle = bundle_value("CFBundleShortVersionString")?;
            if bundle != version {
                return Err(format!("Tag {tag} differs from bundle version {bundle}"));
            }
            super::notes::run("changelog", &["check".into(), version.into()])
        }
        ["app-signing"] => {
            check_env(&["SPARKLE_PRIVATE_KEY"])?;
            bundle_value("SUPublicEDKey")?;
            if bundle_value("SUVerifyUpdateBeforeExtraction")? != "true" {
                return Err("The certificate alone would prove an update (ADR-0078)".into());
            }
            #[cfg(unix)]
            super::packaging::signing::check_secrets(std::path::Path::new("."))?;
            Ok(())
        }
        ["draft", tag] => draft(tag),
        _ => Err("ci app-version TAG | app-signing | draft TAG".into()),
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn versions_stay_inside_the_artifact_folder() {
        assert_eq!(tag_version("v1.2.0-beta.1"), Ok("1.2.0-beta.1"));
        assert!(tag_version("v0/../../x").is_err());
        assert!(tag_version("1").is_err());
    }
}
