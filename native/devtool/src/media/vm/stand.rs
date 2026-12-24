//! Prepare the reusable camera desktop. Only the explicitly requested VM commands use the account.
use super::*;
use serde_json::{Value, json};
use std::io::Write;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Instant;

const ITEM: &str = "agent-watch-vm-claude-token";
const AUTH_DB: &str = "/Users/admin/Library/Application Support/com.apple.TCC/TCC.db";
const SHELL_ENV: &str = r#"path=(~/.local/bin /opt/homebrew/bin $path)
export DISABLE_AUTOUPDATER=1 CLAUDE_CODE_DISABLE_FEEDBACK_SURVEY=1
CLAUDE_CODE_OAUTH_TOKEN=$(security find-generic-password -s agent-watch-vm-claude-token -w 2>/dev/null) && export CLAUDE_CODE_OAUTH_TOKEN
"#;
const SHELL_RC: &str = "PROMPT='%~ %# '\n";
fn input(vm: &str, path: &str, data: &[u8]) -> R {
    let mut child = io(command("tart", &["exec", "-i", vm, "tee", path])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn())?;
    io(child
        .stdin
        .take()
        .ok_or("Missing guest stdin")?
        .write_all(data))?;
    if io(child.wait())?.success() {
        Ok(())
    } else {
        Err(format!("Cannot write {path} in {vm}"))
    }
}
pub(super) fn token(vm: &str) -> R {
    // The two security tools communicate through pipes. No token in arguments, output or the shared folder.
    // Another keychain item, `service` or `service/account`, when its token is already on this Mac.
    let item = std::env::var("AW_CLAUDE_TOKEN_ITEM")
        .ok()
        .filter(|item| !item.is_empty())
        .unwrap_or_else(|| ITEM.into());
    let (service, name) = item.split_once('/').unwrap_or((&item, ""));
    let mut query = vec!["find-generic-password", "-s", service, "-w"];
    if !name.is_empty() {
        query.splice(1..1, ["-a", name]);
    }
    let mut source = io(command("/usr/bin/security", &query)
        .stdout(Stdio::piped())
        .spawn())?;
    let script = r#"IFS= read -r t && [[ -n $t && $t != *[^A-Za-z0-9_.~+/=-]* ]] && print -r -- "add-generic-password -U -a admin -s agent-watch-vm-claude-token -w $t" | /usr/bin/security -i >/dev/null 2>&1"#;
    let result = check(
        command("tart", &["exec", "-i", vm, "/bin/zsh", "-c", script])
            .stdin(source.stdout.take().ok_or("Missing pipe")?),
    );
    let read = io(source.wait())?;
    if !read.success() {
        return Err("Recording account is unavailable; see vm.md".into());
    }
    result?;
    if !silent(&mut guest(
        vm,
        &["security", "find-generic-password", "-s", ITEM],
    )) {
        return Err("Recording account was not installed in the guest".into());
    }
    Ok(())
}
fn edit_json(path: &std::path::Path, edit: impl FnOnce(&mut Value)) -> R {
    use std::os::unix::fs::OpenOptionsExt;
    let mut value = match fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| e.to_string())?,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => json!({}),
        Err(err) => return Err(err.to_string()),
    };
    edit(&mut value);
    let temp = path.with_extension(format!("new-{}", stamp()));
    let mut file = io(fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(&temp))?;
    serde_json::to_writer_pretty(&mut file, &value).map_err(|e| e.to_string())?;
    io(file.flush())?;
    io(fs::rename(temp, path))
}
fn configure(vm: &str, args: &[&str]) -> R {
    let mut cmd = vec!["vm", "configure-guest"];
    cmd.extend_from_slice(args);
    check(&mut media(vm, &cmd))
}
pub(super) fn configure_guest(args: &[&str]) -> R {
    if capture(&mut command("sysctl", &["-n", "kern.hv_vmm_present"]))?.as_str() != "1"
        || !PathBuf::from(SHARE).is_dir()
    {
        return Err("Configuration requires the mounted disposable recording guest".into());
    }
    let home = PathBuf::from(env::var_os("HOME").ok_or("Missing HOME")?);
    let profile = home.join(".claude.json");
    match args {
        ["setup", version] => {
            edit_json(&home.join(".claude/settings.json"), |v| {
                v["spinnerVerbs"] =
                    json!({"mode":"replace","verbs":["Working","Thinking","Reading"]});
                v["spinnerTipsEnabled"] = false.into();
                v["preferredNotifChannel"] = "notifications_disabled".into();
                // The default footer was “auto mode on” (measured on Claude Code 2.1.294).
                v["permissions"]["defaultMode"] = "default".into();
            })?;
            edit_json(&profile, |v| {
                v["hasCompletedOnboarding"] = true.into();
                v["lastOnboardingVersion"] = (*version).into();
                v["lastReleaseNotesSeen"] = (*version).into();
                v["theme"] = "dark".into();
                v["autoUpdates"] = false.into();
                v["numStartups"] = 10.into();
                for key in [
                    "hasTrustDialogAccepted",
                    "hasClaudeMdExternalIncludesApproved",
                    "hasClaudeMdExternalIncludesWarningShown",
                ] {
                    v["projects"][REPO][key] = true.into();
                }
            })
        }
        [action @ ("scrub" | "clear-starts")] => edit_json(&profile, |v| {
            let keys: &[&str] = if *action == "scrub" {
                &[
                    "oauthAccount",
                    "userID",
                    "anonymousId",
                    "claudeCodeFirstTokenDate",
                ]
            } else {
                // Leftover starts count as failed attempts to use the fullscreen renderer (measured on Claude Code 2.1.294).
                &["fullscreenBootStrikes", "fullscreenBootPending"]
            };
            if let Some(obj) = v.as_object_mut() {
                for &key in keys {
                    obj.remove(key);
                }
            }
        }),
        _ => Err("Invalid recording guest operation".into()),
    }
}
fn scrub(vm: &str) -> R {
    const ITEM_NOT_FOUND: i32 = (-25300_i32) & 255;
    for operation in ["delete-generic-password", "find-generic-password"] {
        let status = io(guest(vm, &["security", operation, "-s", ITEM])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status())?;
        if status.code() != Some(ITEM_NOT_FOUND)
            && (operation == "find-generic-password" || !status.success())
        {
            return Err(format!(
                "Cannot confirm the recording account was removed from {vm}: {operation} returned {status}"
            ));
        }
    }
    configure(vm, &["scrub"])
}
/// Whether the stand may hold the recording account. Locked while the account goes in or out, so
/// that a signal does not remove it before the import has finished writing it.
static ACCOUNT: Mutex<bool> = Mutex::new(false);

fn account() -> MutexGuard<'static, bool> {
    ACCOUNT.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Runs `action` with the recording account in the stand. Only inside `then_stopped`, which takes
/// the account out when a signal ends the command.
fn with_account(action: impl FnOnce() -> R) -> R {
    let imported = {
        let mut held = account();
        *held = true;
        token(STAND)
    };
    let result = imported.and_then(|()| action());
    let mut held = account();
    let removed = scrub(STAND);
    *held = removed.is_err();
    both(removed, result)
}
/// Closes both terminals: Ghostty, and the Terminal that the image opens at every login.
pub(super) fn quit_terminals(vm: &str) -> R {
    for name in ["ghostty", "Terminal"] {
        let gone = || !silent(&mut guest(vm, &["pgrep", "-x", name]));
        if let Ok(pids) = capture(&mut guest(vm, &["pgrep", "-x", name])) {
            for pid in pids.lines() {
                check(&mut media(vm, &["aw", "quit", pid]))?
            }
            // With a program still running in a window, a terminal asks before it closes.
            if wait(3, gone).is_err() {
                let _ = check(&mut guest(vm, &["pkill", "-TERM", "-x", name]));
                wait(5, gone)?;
            }
        }
    }
    Ok(())
}
fn copy_app(m: &Machine, name: &str) -> R {
    let bundle = format!("/Applications/{name}.app");
    let plist = format!("{bundle}/Contents/Info.plist");
    let query = ["defaults", "read", &plist, "CFBundleShortVersionString"];
    let version = capture(&mut command(query[0], &query[1..]))?;
    if capture(&mut guest(STAND, &query)).ok().as_ref() == Some(&version) {
        return Ok(());
    }
    let zip = format!("{name}-{}.zip", stamp());
    check(command("ditto", &["-c", "-k", "--keepParent", &bundle]).arg(m.share.join(&zip)))?;
    if silent(&mut guest(STAND, &["test", "-e", &bundle])) {
        check(&mut guest(STAND, &["sudo", "trash", &bundle]))?;
    }
    check(&mut guest(
        STAND,
        &[
            "sudo",
            "ditto",
            "-x",
            "-k",
            &format!("{SHARE}/{zip}"),
            "/Applications",
        ],
    ))?;
    if name == "Claude" {
        check(&mut guest(
            STAND,
            &[
                "/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister",
                "-f",
                &bundle,
            ],
        ))?;
    }
    super::super::discard(&m.share.join(zip), &m.home)
}
/// The app that holds the program. Its signature covers the app's other files: the program copied
/// alone is killed at its start (measured on Claude Code 2.1.354).
fn app_around(program: &Path) -> R<&Path> {
    program
        .ancestors()
        .find(|path| path.extension().is_some_and(|e| e == "app"))
        .ok_or_else(|| format!("{} is not inside an app", program.display()))
}
/// Copies this Mac's Claude Code and returns its version.
fn copy_claude(m: &Machine, bin: &str) -> R<String> {
    let link = m.home.join(".local/bin/claude");
    // The link names the version; the program it leads to is inside an app with no version in its name.
    let version = io(fs::read_link(&link))?
        .file_name()
        .and_then(|x| x.to_str())
        .ok_or("Cannot identify Claude version")?
        .to_owned();
    let program = io(fs::canonicalize(&link))?;
    let app = app_around(&program)?;
    let parent = app.parent().ok_or("Claude is not in a folder")?;
    let inside = io(program.strip_prefix(parent).map_err(std::io::Error::other))?;
    let archive = format!("claude-{}.tar", stamp());
    check(
        command("tar", &["-cf"])
            .arg(m.share.join(&archive))
            .arg("-C")
            .arg(parent)
            .arg(app.file_name().ok_or("Claude has no app name")?),
    )?;
    let folder = format!("/Users/admin/.local/share/claude/versions/bundles/{version}");
    let copied = check(&mut guest(STAND, &["mkdir", "-p", &folder])).and_then(|()| {
        check(&mut guest(
            STAND,
            &["tar", "-C", &folder, "-xf", &format!("{SHARE}/{archive}")],
        ))
    });
    copied.and(io(fs::remove_file(m.share.join(archive))))?;
    check(&mut guest(
        STAND,
        &[
            "ln",
            "-sf",
            &format!("{folder}/{}", inside.display()),
            &format!("{bin}/claude"),
        ],
    ))?;
    Ok(version)
}
pub(super) fn prepare(m: &Machine) -> R {
    if !exists(STAND)? {
        check(&mut command("tart", &["clone", "aw-golden", STAND]))?
    }
    if !running(STAND)? {
        check(&mut command(
            "tart",
            &[
                "set",
                STAND,
                "--cpu",
                "8",
                "--memory",
                "16384",
                "--display",
                "1152x720pt",
            ],
        ))?
    }
    then_stopped(|| prepared(m))
}
fn prepared(m: &Machine) -> R {
    m.boot(STAND, false)?;
    m.checkout(STAND)?;
    m.screen(STAND)?;
    check(&mut media(
        STAND,
        &[
            "aw",
            "wallpaper",
            "/System/Library/Desktop Pictures/Solid Colors/Stone.png",
        ],
    ))?;
    check(&mut guest(
        STAND,
        &[
            "defaults",
            "write",
            "-g",
            "AppleInterfaceStyle",
            "-string",
            "Dark",
        ],
    ))?;
    check(&mut guest(
        STAND,
        &[
            "defaults",
            "write",
            "com.apple.dock",
            "autohide",
            "-bool",
            "true",
        ],
    ))?;
    // The image's desktop has widgets, and the weather names the town it is run in.
    check(&mut guest(
        STAND,
        &[
            "defaults",
            "write",
            "com.apple.WindowManager",
            "StandardHideWidgets",
            "-bool",
            "true",
        ],
    ))?;
    check(&mut guest(STAND, &["killall", "Dock"]))?;
    if !silent(&mut guest(
        STAND,
        &["/opt/homebrew/bin/brew", "list", "ffmpeg"],
    )) {
        check(&mut guest(
            STAND,
            &[
                "env",
                "HOMEBREW_NO_AUTO_UPDATE=1",
                "HOMEBREW_NO_ANALYTICS=1",
                "/opt/homebrew/bin/brew",
                "install",
                "--quiet",
                "ffmpeg",
            ],
        ))?
    }
    copy_app(m, "Ghostty")?;
    copy_app(m, "Claude")?;
    let config = "Library/Application Support/com.mitchellh.ghostty";
    let mut bytes = io(fs::read(m.home.join(config).join("config")))?;
    bytes.extend_from_slice(b"\nauto-update = off\n");
    check(&mut guest(
        STAND,
        &["mkdir", "-p", &format!("/Users/admin/{config}")],
    ))?;
    input(STAND, &format!("/Users/admin/{config}/config"), &bytes)?;
    let bin = "/Users/admin/.local/bin";
    check(&mut guest(
        STAND,
        &["mkdir", "-p", bin, "/Users/admin/.claude"],
    ))?;
    let version = copy_claude(m, bin)?;
    let task = env::split_paths(&env::var_os("PATH").unwrap_or_default())
        .map(|p| p.join("task"))
        .find(|p| p.is_file())
        .ok_or("Cannot find task")?;
    // Homebrew can install the source read-only. A second run replaces that copy.
    check(
        command("/bin/cp", &["-f"])
            .arg(task)
            .arg(m.share.join("task")),
    )?;
    check(&mut guest(
        STAND,
        &["cp", "-f", &format!("{SHARE}/task"), &format!("{bin}/task")],
    ))?;
    input(STAND, "/Users/admin/.zshenv", SHELL_ENV.as_bytes())?;
    input(STAND, "/Users/admin/.zshrc", SHELL_RC.as_bytes())?;
    check(&mut guest(STAND, &["touch", "/Users/admin/.hushlogin"]))?;
    configure(STAND, &["setup", &version])?;
    check(&mut guest(STAND, &["open", "-a", "Ghostty"]))?;
    thread::sleep(Duration::from_secs(6));
    quit_terminals(STAND)?;
    check(&mut media(STAND, &["aw", "clear-notifications"]))
}
fn stop() -> R {
    check(&mut command("tart", &["stop", STAND]))
        .map_err(|e| format!("{STAND} may still run, stop it with `tart stop {STAND}`: {e}"))
}
/// Runs `action` over the stand and stops it, also when the action failed or a signal ended the
/// command: a stand left running holds its memory, and `up` refuses to clone it. `tart run` is in a
/// process group of its own, so Ctrl-C alone does not reach it.
fn then_stopped(action: impl FnOnce() -> R) -> R {
    use signal_hook::{
        consts::{SIGHUP, SIGINT, SIGTERM},
        iterator::Signals,
    };
    let mut signals = Signals::new([SIGINT, SIGTERM, SIGHUP]).map_err(|e| e.to_string())?;
    let handle = signals.handle();
    let cleaner = thread::spawn(move || {
        if let Some(signal) = signals.forever().next() {
            // Kept until the exit, so that the command itself does not go on to stop the machine
            // before the account is out of it.
            let held = account();
            if *held && let Err(error) = scrub(STAND) {
                eprintln!("Guest cleanup: {error}");
            }
            if let Err(error) = stop() {
                eprintln!("{error}");
            }
            std::process::exit(128 + signal);
        }
    });
    let result = action();
    let stopped = stop();
    handle.close();
    cleaner.join().map_err(|_| "Guest cleanup thread stopped")?;
    both(result, stopped)
}
fn both(first: R, second: R) -> R {
    match (first, second) {
        (Err(first), Err(second)) => Err(format!("{first}\n{second}")),
        (first, second) => first.and(second),
    }
}
/// Claude's first start in the filmed checkout, as far as its input prompt. The login shell
/// supplies the recording account.
fn first_start() -> Command {
    guest(
        STAND,
        &[
            "zsh",
            "-lc",
            &format!("cd {REPO} && exec {TOOL} media first-start"),
        ],
    )
}
/// Has the owner answer, in the machine's window, what Claude asks about the settings of the
/// owner's organization.
fn trust_organization() -> R {
    if silent(&mut first_start()) {
        return Ok(());
    }
    println!(
        "If Claude asks about managed settings, choose “Yes, I trust these settings” in the VM"
    );
    check(&mut guest(
        STAND,
        &[
            "osascript",
            "-e",
            &format!(
                "tell application \"Ghostty\" to new window with configuration {{initial working directory:\"{REPO}\", initial input:\"claude\" & return}}"
            ),
        ],
    ))?;
    let trusted =
        wait_for_the_owner(|| silent(&mut first_start())).or_else(|_| check(&mut first_start()));
    // Ghostty would ask before it closes a window whose program still runs.
    let _ = check(&mut guest(STAND, &["pkill", "-TERM", "-x", "claude"]));
    trusted
}
/// Has the owner answer the question about recording the screen past the system's picker. macOS 26
/// asks it at the first recording and again after a month (measured on macOS 26.6.2).
fn allow_recording() -> R {
    // TERM for a recorder that the question holds before it listens to INT.
    let trial = format!(
        "cd {REPO}; export AW_MEDIA_REPO={REPO}; {TOOL} media aw record /tmp/trial.mov /tmp/trial.t0 & \
         p=$!; sleep 6; pkill -INT -x aw-media; sleep 3; pkill -TERM -x aw-media; wait $p"
    );
    let record = || check(&mut guest(STAND, &["zsh", "-lc", &trial]));
    let answered = || capture(&mut media(STAND, &["aw", "questions"])).is_ok_and(|q| q.is_empty());
    let first = record();
    if first.is_ok() && answered() {
        return Ok(());
    }
    println!("Allow tart-guest-agent to record the screen in the VM");
    wait_for_the_owner(answered)?;
    record().map_err(|e| format!("The VM still cannot record its screen: {e}"))
}
/// Up to twenty minutes by the clock, however long one try takes.
fn wait_for_the_owner(mut done: impl FnMut() -> bool) -> R {
    let deadline = Instant::now() + Duration::from_secs(20 * 60);
    while !done() {
        if Instant::now() > deadline {
            return Err("No answer in the VM for twenty minutes".into());
        }
        thread::sleep(Duration::from_secs(1));
    }
    Ok(())
}
pub(super) fn grant(m: &Machine) -> R {
    then_stopped(|| granted(m))
}
fn granted(m: &Machine) -> R {
    m.boot(STAND, true)?;
    m.checkout(STAND)?;
    m.screen(STAND)?;
    m.app(STAND)?;
    with_account(|| {
        println!("Allow tart-guest-agent to control Ghostty in the VM");
        check(&mut guest(STAND, &["open", "-a", "Ghostty"]))?;
        thread::sleep(Duration::from_secs(3));
        wait(300, || {
            silent(&mut guest(
                STAND,
                &[
                    "osascript",
                    "-e",
                    "tell application \"Ghostty\" to count windows",
                ],
            ))
        })?;
        trust_organization()?;
        configure(STAND, &["clear-starts"])?;
        quit_terminals(STAND)?;
        allow_recording()?;
        check(&mut media(STAND, &["stage", "up"]))?;
        println!("Allow Agent Watch to control Ghostty in the VM");
        let mut refused = false;
        let result = wait_for_the_owner(|| {
            let answer = capture(&mut guest(
                STAND,
                &[
                    "sqlite3",
                    AUTH_DB,
                    "select auth_value from access where client = 'com.glockbender.agentwatch' and indirect_object_identifier = 'com.mitchellh.ghostty'",
                ],
            ));
            refused = answer.as_deref() == Ok("0");
            if refused || answer.as_deref() == Ok("2") {
                return true;
            }
            // macOS takes the question back after two minutes without an answer: ask again.
            if capture(&mut media(STAND, &["aw", "questions"])).is_ok_and(|q| q.is_empty()) {
                let _ = check(&mut media(STAND, &["focus-asking-row"]));
            }
            false
        });
        check(&mut media(STAND, &["stage", "down"]))?;
        if refused {
            return Err("Agent Watch was refused control of Ghostty in the VM".into());
        }
        result
    })?;
    quit_terminals(STAND)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn claude_is_copied_with_the_app_around_it() {
        let app = Path::new("/h/versions/bundles/2.1.354@b8/claude.app");
        assert_eq!(app_around(&app.join("Contents/MacOS/claude")), Ok(app));
        assert!(app_around(Path::new("/h/versions/2.1.294")).is_err());
    }
}
