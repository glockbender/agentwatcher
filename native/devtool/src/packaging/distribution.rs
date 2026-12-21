use super::*;
use serde_json::Value;
use std::io::Write;

const REPO: &str = "glockbender/agentwatcher";
const SPARKLE_VERSION: &str = "2.10.0";
const SPARKLE_SHA256: &str = "c2bf58aa8387266ac179357b1415d6f2635f044da8be41042af32425dae6da0c";

fn digest(file: &Path) -> Result<String> {
    let text = output(cmd("shasum").args(["-a", "256"]).arg(file))?;
    text.split_whitespace()
        .next()
        .map(str::to_owned)
        .ok_or_else(|| "shasum returned no checksum".into())
}

fn download(url: &str, file: &Path) -> Result {
    run_cmd(
        cmd("curl")
            .args([
                "--fail",
                "--silent",
                "--show-error",
                "--location",
                "--user-agent",
                "AgentWatch",
                "--output",
            ])
            .arg(file)
            .arg(url),
    )
}

pub(super) fn sparkle_tools(root: &Path) -> Result<PathBuf> {
    if !io(
        fs::read_to_string(root.join("Package.swift")),
        &root.join("Package.swift"),
    )?
    .contains(&format!("exact: \"{SPARKLE_VERSION}\""))
    {
        return Err(format!(
            "update the Sparkle tools pin to match Package.swift (expected {SPARKLE_VERSION})"
        ));
    }
    let cache = root
        .join(".build")
        .join(format!("sparkle-tools-{SPARKLE_VERSION}"));
    let executable = cache.join("bin/sign_update");
    use std::os::unix::fs::PermissionsExt;
    let installed = || {
        fs::metadata(&executable).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    };
    if !installed() {
        let staging = scratch(cache.parent().unwrap())?;
        let archive_name = format!("Sparkle-{SPARKLE_VERSION}.tar.xz");
        let archive = staging.join(&archive_name);
        download(
            &format!(
                "https://github.com/sparkle-project/Sparkle/releases/download/{SPARKLE_VERSION}/{archive_name}"
            ),
            &archive,
        )?;
        if digest(&archive)? != SPARKLE_SHA256 {
            return Err(format!(
                "{archive_name} does not match its published checksum"
            ));
        }
        let unpacked = staging.join("tools");
        dirs(&unpacked)?;
        run_cmd(
            cmd("tar")
                .arg("-xf")
                .arg(&archive)
                .arg("-C")
                .arg(&unpacked)
                .arg("bin"),
        )?;
        // Concurrent builds can share the completed cache.
        if !installed() {
            let renamed = fs::rename(&unpacked, &cache);
            if !installed() {
                io(renamed, &cache)?;
                return Err(format!("missing executable at {}", executable.display()));
            }
        }
        trash(&staging)?;
    }
    Ok(cache.join("bin"))
}

fn release_version(tag: &str) -> Result<&str> {
    let version = tag.strip_prefix('v').unwrap_or(tag);
    // The tag becomes part of local paths and of the public update URL.
    if version.is_empty()
        || !version.starts_with(|c: char| c.is_ascii_digit())
        || !version
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b".+-".contains(&c))
    {
        return Err(format!("invalid release version {tag:?}"));
    }
    Ok(version)
}

fn public_url(tag: &str, zip: &str) -> String {
    format!("https://github.com/{REPO}/releases/download/{tag}/{zip}")
}

fn checksum(staging: &Path, name: &str) -> Result {
    let checksum = digest(&staging.join(name))?;
    let path = staging.join(format!("{name}.sha256"));
    io(fs::write(&path, format!("{checksum}  {name}\n")), &path)
}

fn verify_signature(root: &Path, key: &str, archive: &Path, signature: &str) -> Result {
    run_cmd(
        cmd("swift")
            .arg(root.join("scripts/eddsa-verify.swift"))
            .arg(key)
            .arg(archive)
            .arg(signature),
    )
}

fn appcast(root: &Path, app: &Path, archive: &Path, version: &str, file: &Path) -> Result<bool> {
    let Some(private_key) = std::env::var_os("SPARKLE_PRIVATE_KEY").filter(|v| !v.is_empty())
    else {
        eprintln!("warning: no SPARKLE_PRIVATE_KEY, skipping appcast.xml");
        return Ok(false);
    };
    let key = plist(&app.join("Contents/Info.plist"), "SUPublicEDKey")?;
    let tools = sparkle_tools(root)?;
    let mut signer = cmd(tools.join("sign_update"))
        .args(["--ed-key-file", "-"])
        .arg(archive)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .map_err(|e| e.to_string())?;
    let written = signer
        .stdin
        .take()
        .unwrap()
        .write_all(private_key.as_encoded_bytes());
    drop(private_key);
    let signed = signer.wait_with_output().map_err(|e| e.to_string())?;
    written.map_err(|e| format!("writing to Sparkle signing tool: {e}"))?;
    if !signed.status.success() {
        return Err(format!("Sparkle signing tool returned {}", signed.status));
    }
    let attrs = String::from_utf8(signed.stdout).map_err(|e| e.to_string())?;
    let signature = attrs
        .split_once("edSignature=\"")
        .and_then(|(_, s)| s.split_once('"'))
        .ok_or("missing Sparkle EdDSA signature")?
        .0;
    verify_signature(root, &key, archive, signature)?;
    let url = public_url(&format!("v{version}"), &format!("AgentWatch-{version}.zip"));
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let xml = output(cmd(exe).args(["appcast", version, &url, attrs.trim()]))?;
    io(fs::write(file, format!("{xml}\n")), file)?;
    Ok(true)
}

pub(super) fn release(root: &Path) -> Result {
    let dist = root.join("dist");
    let version = plist(
        &root.join("Resources/Info.plist"),
        "CFBundleShortVersionString",
    )?;
    release_version(&version)?;
    let identity = std::env::var("AGENT_WATCH_RELEASE_IDENTITY")
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "-".into());
    if identity == "-" {
        eprintln!(
            "warning: building an ad-hoc signed release. See docs/distribution.md for quarantine handling. Set AGENT_WATCH_RELEASE_IDENTITY for a Developer ID signature."
        );
    }
    let app = bundle::Settings {
        dev: false,
        git: true,
        identity: Some(identity),
    }
    .build(root, "release", None)?;
    let staging = scratch(&dist)?;
    let zip = format!("AgentWatch-{version}.zip");
    let archive = staging.join(&zip);
    run_cmd(
        cmd("ditto")
            .args(["-c", "-k", "--keepParent"])
            .arg(&app)
            .arg(&archive),
    )?;
    checksum(&staging, &zip)?;
    let unpacked = staging.join("unpacked");
    run_cmd(cmd("ditto").args(["-x", "-k"]).arg(&archive).arg(&unpacked))?;
    run_cmd(
        cmd("codesign")
            .args(["--verify", "--strict"])
            .arg(unpacked.join("AgentWatch.app")),
    )?;
    let has_appcast = appcast(root, &app, &archive, &version, &staging.join("appcast.xml"))?;
    let dmg = format!("AgentWatch-{version}.dmg");
    let image_root = staging.join("image");
    dirs(&image_root)?;
    run_cmd(
        cmd("ditto")
            .arg(&app)
            .arg(image_root.join("AgentWatch.app")),
    )?;
    io(
        std::os::unix::fs::symlink("/Applications", image_root.join("Applications")),
        &image_root,
    )?;
    run_cmd(
        cmd("hdiutil")
            .args(["create", "-quiet", "-volname", "Agent Watch", "-srcfolder"])
            .arg(image_root)
            .args(["-format", "UDZO"])
            .arg(staging.join(&dmg)),
    )?;
    checksum(&staging, &dmg)?;
    run_cmd(
        cmd("codesign")
            .args(["--verify", "--strict", "--verbose=1"])
            .arg(&app),
    )?;
    println!("Gatekeeper verdict");
    let _gatekeeper = cmd("spctl")
        .args(["--assess", "--type", "execute", "--verbose=4"])
        .arg(&app)
        .status()
        .map_err(|e| e.to_string())?;
    let mut artifacts = vec![format!("{zip}.sha256"), zip, format!("{dmg}.sha256"), dmg];
    if has_appcast {
        artifacts.push("appcast.xml".into());
    } else {
        trash(&dist.join("appcast.xml"))?;
    }
    for file in artifacts {
        let path = dist.join(&file);
        io(fs::rename(staging.join(&file), &path), &path)?;
        println!("{}", path.display());
    }
    trash(&staging)
}

struct Release {
    tag: String,
    assets: Value,
    draft_access: bool,
}

impl Release {
    fn load(tag: Option<&str>) -> Result<Self> {
        if let Some(tag) = tag {
            release_version(tag)?;
        }
        let text = match tag {
            Some(tag) => output(cmd("gh").args([
                "release",
                "view",
                tag,
                "--repo",
                REPO,
                "--json",
                "tagName,assets",
            ]))?,
            None => output(cmd("curl").args([
                "--fail",
                "--silent",
                "--show-error",
                "--user-agent",
                "AgentWatch",
                &format!("https://api.github.com/repos/{REPO}/releases/latest"),
            ]))?,
        };
        let value: Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
        let release_tag = value[if tag.is_some() { "tagName" } else { "tag_name" }]
            .as_str()
            .ok_or("GitHub response has no release tag")?;
        if tag.is_some_and(|t| t != release_tag) {
            return Err("GitHub returned another release".into());
        }
        release_version(release_tag)?;
        if !value["assets"].is_array() {
            return Err("GitHub response has no release assets".into());
        }
        Ok(Self {
            tag: release_tag.into(),
            assets: value["assets"].clone(),
            draft_access: tag.is_some(),
        })
    }

    fn has(&self, name: &str) -> bool {
        self.assets
            .as_array()
            .is_some_and(|assets| assets.iter().any(|asset| asset["name"] == name))
    }

    fn fetch(&self, dir: &Path, name: &str) -> Result<bool> {
        let Some(asset) = self
            .assets
            .as_array()
            .unwrap()
            .iter()
            .find(|asset| asset["name"] == name)
        else {
            return Ok(false);
        };
        if self.draft_access {
            run_cmd(
                cmd("gh")
                    .args([
                        "release",
                        "download",
                        &self.tag,
                        "--repo",
                        REPO,
                        "--pattern",
                        name,
                        "--dir",
                    ])
                    .arg(dir),
            )?;
        } else {
            let url = asset["browser_download_url"]
                .as_str()
                .ok_or("GitHub response has no asset URL")?;
            download(url, &dir.join(name))?;
        }
        Ok(true)
    }
}

fn feed_field(feed: &Path, field: &str) -> Result<String> {
    output(
        cmd("xmllint")
            .args([
                "--nonet",
                "--xpath",
                &format!("string(/rss/channel/item[1]/{field})"),
            ])
            .arg(feed),
    )
}

fn inspect(root: &Path, work: &Path, release: &Release) -> Result {
    let version = release_version(&release.tag)?;
    let name = format!("AgentWatch-{version}.zip");
    let sum_name = format!("{name}.sha256");
    for required in [&name, &sum_name] {
        if !release.fetch(work, required)? {
            return Err(format!("{} lacks {required}", release.tag));
        }
    }
    let archive = work.join(&name);
    let sum_file = work.join(sum_name);
    let expected = io(fs::read_to_string(&sum_file), &sum_file)?;
    let checksum = digest(&archive)?;
    if expected.split_whitespace().collect::<Vec<_>>() != [checksum.as_str(), name.as_str()] {
        return Err(format!("{name} does not match its checksum file"));
    }
    let unpacked = work.join("unpacked");
    run_cmd(cmd("ditto").args(["-x", "-k"]).arg(&archive).arg(&unpacked))?;
    let app = unpacked.join("AgentWatch.app");
    run_cmd(cmd("codesign").args(["--verify", "--strict"]).arg(&app))?;
    if plist(
        &app.join("Contents/Info.plist"),
        "CFBundleShortVersionString",
    )? != version
    {
        return Err(format!("archive version does not match {}", release.tag));
    }
    println!("Verified {name}, its checksum, bundle signature and version.");
    inspect_windows(root, work, release, version)?;
    if !release.fetch(work, "appcast.xml")? {
        println!("This release has no Sparkle update feed.");
        return Ok(());
    }
    let feed = work.join("appcast.xml");
    // Installed Macs take whatever the feed offers: a second item or enclosure, such as a
    // Windows file, would be offered to them too.
    for (what, xpath) in [
        ("item", "count(/rss/channel/item)"),
        ("enclosure", "count(//enclosure)"),
    ] {
        let count = output(
            cmd("xmllint")
                .args(["--nonet", "--xpath", xpath])
                .arg(&feed),
        )?;
        if count != "1" {
            return Err(format!(
                "the Sparkle feed has {count} {what}s, not the Mac zip's one"
            ));
        }
    }
    let ns = "http://www.andymatuschak.org/xml-namespaces/sparkle";
    if feed_field(
        &feed,
        &format!("*[local-name()='version' and namespace-uri()='{ns}']"),
    )? != version
        || feed_field(&feed, "enclosure/@url")? != public_url(&release.tag, &name)
        || feed_field(&feed, "enclosure/@length")?
            != io(fs::metadata(&archive), &archive)?.len().to_string()
    {
        return Err(
            "Sparkle feed version, download URL or archive length does not match the release"
                .into(),
        );
    }
    let signature = feed_field(
        &feed,
        &format!("enclosure/@*[local-name()='edSignature' and namespace-uri()='{ns}']"),
    )?;
    verify_signature(
        root,
        &plist(&root.join("Resources/Info.plist"), "SUPublicEDKey")?,
        &archive,
        &signature,
    )?;
    println!("Verified the Sparkle update feed and archive signature.");
    Ok(())
}

/// The first version that ships for Windows too. From it on a release without the Windows files
/// would, once marked latest, leave every installed Windows copy without updates: the app reads
/// its feed from the latest release.
const WINDOWS_FROM: [u64; 3] = [0, 8, 0];

/// What `vpk pack` writes beside the release files that must stay out of the release
/// (`docs/distribution-windows.md`).
const WINDOWS_LEFT_OUT: [&str; 3] = ["AgentWatch-win-Portable.zip", "RELEASES", "assets.win.json"];

/// Where the public half of the Windows feed key is kept, as the Windows app is built with it.
const WINDOWS_FEED_KEY: &str = "native/windows-shell/feed-key.pub";

/// The release files of Windows: the installer, the package, the feed and its signature.
fn windows_assets(version: &str) -> [String; 4] {
    [
        format!("AgentWatch-{version}-windows-x64-Setup.exe"),
        format!("AgentWatch-{version}-full.nupkg"),
        "releases.win.json".into(),
        "releases.win.json.sig".into(),
    ]
}

/// Whether `version` is one that must carry the Windows files. A version whose numbers cannot be
/// read is held to it, so that a typo does not skip the check.
fn requires_windows(version: &str) -> bool {
    let numbers: Vec<Option<u64>> = version
        .split(['-', '+'])
        .next()
        .unwrap_or_default()
        .split('.')
        .map(|part| part.parse().ok())
        .collect();
    match numbers[..] {
        [Some(major), Some(minor), Some(patch)] => [major, minor, patch] >= WINDOWS_FROM,
        _ => true,
    }
}

/// Whether the Velopack feed describes exactly this release's package: one full package of
/// Agent Watch at this version, under its file name, with its size and SHA-256. The app takes
/// the package only by that SHA-256, so a feed without it, or with another, is refused.
fn check_windows_feed(
    feed: &[u8],
    version: &str,
    package: &str,
    sha256: &str,
    size: u64,
) -> Result {
    let value: Value =
        serde_json::from_slice(feed).map_err(|e| format!("releases.win.json is not JSON: {e}"))?;
    let assets = value["Assets"]
        .as_array()
        .ok_or("releases.win.json has no Assets")?;
    let [asset] = &assets[..] else {
        return Err(format!(
            "releases.win.json lists {} packages, not one",
            assets.len()
        ));
    };
    let field = |name: &str| asset[name].as_str().unwrap_or_default();
    let wrong = [
        ("PackageId", field("PackageId") == "AgentWatch"),
        ("Version", field("Version") == version),
        ("Type", field("Type") == "Full"),
        ("FileName", field("FileName") == package),
        ("SHA256", field("SHA256").eq_ignore_ascii_case(sha256)),
        ("Size", asset["Size"].as_u64() == Some(size)),
    ]
    .into_iter()
    .filter(|(_, right)| !right)
    .map(|(name, _)| name)
    .collect::<Vec<_>>();
    if wrong.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "releases.win.json does not match {package}: {}",
            wrong.join(", ")
        ))
    }
}

/// The Windows half of a release, as installed Windows copies take it: the four files are there
/// and nothing `vpk` leaves out, the feed is signed by the key the app is built with, and it
/// names the package in the release by its size and SHA-256.
fn inspect_windows(root: &Path, work: &Path, release: &Release, version: &str) -> Result {
    if let Some(stray) = WINDOWS_LEFT_OUT.iter().find(|name| release.has(name)) {
        return Err(format!(
            "{} carries {stray}, which stays out of a release",
            release.tag
        ));
    }
    let names = windows_assets(version);
    let missing: Vec<&str> = names
        .iter()
        .filter(|name| !release.has(name))
        .map(String::as_str)
        .collect();
    if missing.len() == names.len() && !requires_windows(version) {
        println!("This release has no Windows files.");
        return Ok(());
    }
    if !missing.is_empty() {
        return Err(format!("{} lacks {}", release.tag, missing.join(", ")));
    }
    let key_file = root.join(WINDOWS_FEED_KEY);
    let key = io(fs::read_to_string(&key_file), &key_file)?;
    let key = key.trim_ascii();
    if key.is_empty() {
        return Err(format!(
            "{WINDOWS_FEED_KEY} holds no key, so the Windows feed's signature cannot be checked"
        ));
    }
    let [_, package, feed_name, signature] = &names;
    let windows = work.join("windows");
    dirs(&windows)?;
    for name in [package, feed_name, signature] {
        release.fetch(&windows, name)?;
    }
    let feed = windows.join(feed_name);
    let mut verify = cmd("rustup");
    verify
        .args([
            "run",
            "1.98.1",
            "cargo",
            "run",
            "--quiet",
            "--offline",
            "--locked",
        ])
        .arg("--manifest-path")
        .arg(root.join("native/windows-app/Cargo.toml"))
        .args(["--bin", "agent-watch-feed-key", "--", "verify", key])
        .arg(&feed);
    if std::env::var_os("CARGO_TARGET_DIR").is_none_or(|dir| dir.is_empty()) {
        verify.env("CARGO_TARGET_DIR", root.join(".build/devtool"));
    }
    output(&mut verify).map_err(|e| format!("the Windows feed's signature: {e}"))?;
    let package_file = windows.join(package);
    check_windows_feed(
        &io(fs::read(&feed), &feed)?,
        version,
        package,
        &digest(&package_file)?,
        io(fs::metadata(&package_file), &package_file)?.len(),
    )?;
    println!("Verified the Windows update feed, its signature and package.");
    Ok(())
}

pub(super) fn probe(root: &Path, tag: Option<&str>) -> Result {
    let release = Release::load(tag)?;
    let work = scratch(&std::env::temp_dir())?;
    println!("Checking {}", release.tag);
    inspect(root, &work, &release).map_err(|e| format!("{e}\nProbe files: {}", work.display()))?;
    trash(&work)
}

#[cfg(test)]
mod tests {
    use super::*;

    const PACKAGE: &str = "AgentWatch-0.7.91-full.nupkg";
    const SHA256: &str = "B776724FC3D0BD76957294E3FC5CF405631FCC550B9C73109B52649BE9FC0EE8";

    /// The feed `release.ps1` wrote for the 0.7.91 test build in Windows Sandbox, its notes cut.
    fn feed() -> String {
        format!(
            r##"{{"Assets":[{{"PackageId":"AgentWatch","Version":"0.7.91","Type":"Full","FileName":"{PACKAGE}","SHA1":"1A4E573219A4612CDFA2ED6C9FCA35575EBEDA05","SHA256":"{SHA256}","Size":13909776,"NotesMarkdown":"# Changelog","NotesHTML":"<h1>Changelog</h1>"}}]}}"##
        )
    }

    #[test]
    fn windows_files_are_required_from_the_first_release_that_ships_them() {
        for version in [
            "0.8.0",
            "0.8.1",
            "0.10.0",
            "1.0.0",
            "0.8.0-rc.1",
            "0.8",
            "next",
        ] {
            assert!(requires_windows(version), "{version}");
        }
        for version in ["0.7.0", "0.7.91", "0.6.1"] {
            assert!(!requires_windows(version), "{version}");
        }
    }

    #[test]
    fn the_feed_of_the_package_in_the_release_is_taken() {
        let sha256 = SHA256.to_ascii_lowercase();
        assert_eq!(
            check_windows_feed(feed().as_bytes(), "0.7.91", PACKAGE, &sha256, 13_909_776),
            Ok(())
        );
    }

    #[test]
    fn a_feed_of_another_package_names_what_differs() {
        assert_eq!(
            check_windows_feed(feed().as_bytes(), "0.8.0", PACKAGE, "00", 1),
            Err(format!(
                "releases.win.json does not match {PACKAGE}: Version, SHA256, Size"
            ))
        );
        let without_hash = feed().replace(&format!(r#""SHA256":"{SHA256}","#), "");
        assert!(
            check_windows_feed(
                without_hash.as_bytes(),
                "0.7.91",
                PACKAGE,
                SHA256,
                13_909_776
            )
            .is_err()
        );
    }

    #[test]
    fn a_feed_of_two_packages_or_none_is_refused() {
        let feed = feed();
        let asset = &feed[r#"{"Assets":["#.len()..feed.len() - 2];
        let two = format!(r#"{{"Assets":[{asset},{asset}]}}"#);
        assert_eq!(
            check_windows_feed(two.as_bytes(), "0.7.91", PACKAGE, SHA256, 13_909_776),
            Err("releases.win.json lists 2 packages, not one".into())
        );
        assert!(check_windows_feed(b"{}", "0.7.91", PACKAGE, SHA256, 1).is_err());
        assert!(check_windows_feed(b"not json", "0.7.91", PACKAGE, SHA256, 1).is_err());
    }
}
