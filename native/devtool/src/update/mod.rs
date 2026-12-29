//! Run the Sparkle acceptance suite in a disposable macOS guest.
mod guest;
mod server;
use crate::machine::*;
use crate::packaging::signing::{Certificate, Identity, Keychain};
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
    thread,
    time::Duration,
};

fn replace_plist(plist: &Path, key: &str, value: &str) -> R {
    checked(cmd("plutil", &["-replace", key, "-string", value]).arg(plist))
}
fn sign(app: &Path, identity: &Identity) -> R {
    checked(identity.sign().arg(app))?;
    checked(cmd("codesign", &["--verify", "--strict"]).arg(app))
}
fn feed(name: &str, mode: &str, signature: &str, share: &Path, changelog: &Path) -> R {
    let url = format!("http://127.0.0.1:8123/zip/{mode}/AgentWatch-0.9.2.zip");
    let out = io(fs::File::create(
        share.join(format!("serve/feeds/{name}.xml")),
    ))?;
    checked(
        cmd(
            env::current_exe().map_err(|e| e.to_string())?,
            &["appcast", "0.9.2", &url, signature, at(changelog)?],
        )
        .stdout(out),
    )
}

fn local_build(run: &Run) -> R {
    let Run { work, share, .. } = run;
    let exe = io(env::current_exe())?;
    let build = run.bundle("AGENT_WATCH_TEST_UPDATE_BUNDLE")?;
    let update_key = |folder: &Path| -> R<String> {
        mkdir(folder)?;
        output(
            Command::new("swift")
                .arg("scripts/update-test/testkey.swift")
                .arg(folder),
        )
    };
    let other_key = work.join("other-key");
    let (public, other_public) = (update_key(work)?, update_key(&other_key)?);
    // As the releases are signed, with a certificate of this run alone.
    let certificate = Certificate::new("Agent Watch Test", 2)?;
    let keychain = Keychain::holding(&certificate.archive, &certificate.password)?;
    let own = keychain.identity(&certificate.hash);
    for (kind, version, identity, public) in [
        ("old", "0.9.0", &own, &public),
        // 0.10.0 and everything before it.
        ("old-ad-hoc", "0.9.0", &Identity::ad_hoc(), &public),
        ("new", "0.9.2", &own, &public),
        // From somebody who has the certificate alone, not the key the updates are signed with.
        ("other-key", "0.9.2", &own, &other_public),
    ] {
        let app = share.join(kind).join("AgentWatch.app");
        checked(Command::new("ditto").arg(&build).arg(&app))?;
        let plist = app.join("Contents/Info.plist");
        for key in ["CFBundleShortVersionString", "CFBundleVersion"] {
            replace_plist(&plist, key, version)?;
        }
        replace_plist(&plist, "SUPublicEDKey", public)?;
        sign(&app, identity)?;
    }
    let zip = share.join("serve/AgentWatch-0.9.2.zip");
    let other_zip = share.join("serve/other-key.zip");
    for (kind, zip) in [("new", &zip), ("other-key", &other_zip)] {
        checked(
            cmd("ditto", &["-c", "-k", "--keepParent"])
                .arg(share.join(kind).join("AgentWatch.app"))
                .arg(zip),
        )?;
    }
    let signer = PathBuf::from(output(&mut cmd(&exe, &["sparkle-tools"]))?).join("sign_update");
    let key = work.join("private.key");
    let signed = |key: &Path, zip: &Path| {
        output(Command::new(&signer).arg("--ed-key-file").arg(key).arg(zip))
    };
    let signature = signed(&key, &zip)?;
    let other_signature = signed(&other_key.join("private.key"), &other_zip)?;
    let other = work.join("other");
    io(fs::write(&other, b"not the archive"))?;
    let wrong = output(
        Command::new(&signer)
            .arg("--ed-key-file")
            .arg(&key)
            .arg("-p")
            .arg(other),
    )?;
    let length = io(fs::metadata(&zip))?.len();
    let wrong = format!("sparkle:edSignature=\"{wrong}\" length=\"{length}\"");
    let changelog = work.join("CHANGELOG.md");
    io(fs::write(&changelog, include_str!("changes.md.in")))?;
    for (name, mode, sig) in [
        ("good", "ok", &signature),
        ("drop", "drop", &signature),
        ("stall", "stall", &signature),
        ("error", "error", &signature),
        ("badsig", "ok", &wrong),
        ("other-key", "other-key", &other_signature),
    ] {
        feed(name, mode, sig, share, &changelog)?;
    }
    Ok(())
}

pub(super) fn host(args: &[String]) -> R {
    let args: Vec<_> = args.iter().map(String::as_str).collect();
    let (from, masquerade) = match args.as_slice() {
        [] => (None, None),
        ["--from", v] => (Some(*v), None),
        ["--from", v, "--as", old] => (Some(*v), Some(*old)),
        _ => return Err("Usage: e2e-update [--from TAG [--as OLDER_VERSION]]".into()),
    };
    let run = Run::new("agent-watch-update-test")?;
    let Run { work, share, .. } = &run;
    for dir in ["serve/feeds", "old", "new"] {
        mkdir(&share.join(dir))?;
    }
    let mut published = None;
    if let Some(tag) = from {
        let release = output(&mut cmd(
            "gh",
            &[
                "release",
                "view",
                "--repo",
                "glockbender/agentwatcher",
                "--json",
                "tagName",
                "--jq",
                ".tagName",
            ],
        ))?;
        if release == tag && masquerade.is_none() {
            return Err(format!(
                "{tag} is already the latest release; supply --as to test an update"
            ));
        }
        let archive = format!("AgentWatch-{}.zip", tag.trim_start_matches('v'));
        checked(
            cmd(
                "gh",
                &[
                    "release",
                    "download",
                    tag,
                    "--repo",
                    "glockbender/agentwatcher",
                    "--pattern",
                    &archive,
                    "--dir",
                ],
            )
            .arg(work),
        )?;
        checked(
            cmd("ditto", &["-x", "-k"])
                .arg(work.join(&archive))
                .arg(share.join("old")),
        )?;
        if let Some(version) = masquerade {
            let app = share.join("old/AgentWatch.app");
            for key in ["CFBundleVersion", "CFBundleShortVersionString"] {
                replace_plist(&app.join("Contents/Info.plist"), key, version)?;
            }
            sign(&app, &Identity::ad_hoc())?;
        }
        published = Some(release.trim_start_matches('v').to_owned());
    } else {
        local_build(&run)?;
    }
    for kind in ["old", "old-ad-hoc"] {
        let app = share.join(kind).join("AgentWatch.app");
        if app.exists() {
            checked(
                cmd("ditto", &["-c", "-k", "--keepParent"])
                    .arg(app)
                    .arg(share.join(format!("{kind}.zip"))),
            )?;
        }
    }
    let mut args = vec!["update-guest"];
    if let Some(version) = &published {
        args.extend(["published", version]);
    }
    run.in_machine("aw-update", &args, None, Duration::from_secs(900))?;
    run.passed()
}

pub(super) fn run_guest(args: &[String]) -> R {
    guest::run(args)
}
