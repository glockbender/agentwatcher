//! Finding out that a newer build exists, and putting it in place: on macOS Sparkle's work, here
//! Velopack's (ADR-0046), with the window Sparkle would draw drawn here (`ui/update_window.slint`).
//!
//! What stays as on macOS:
//!
//! - **Nothing about the person leaves the machine.** The feed is a file in the latest GitHub
//!   release, asked for by its plain address: no version, no install id — Velopack's own
//!   `HttpSource` would add both — and every request introduces the app as `AgentWatch`.
//! - **One setting decides whether it looks by itself**, the General page's: a few seconds after
//!   the start, then once a day while the app runs.
//! - **The list of changes is the part of `CHANGELOG.md` the person has not seen**: the feed
//!   carries the whole file and the core's `changelog::unseen` cuts it.
//! - **An update is taken only when the feed is signed with the key built into the app**
//!   (ADR-0057): Velopack checks each package against the SHA-256 the feed names, so the feed's
//!   signature is what proves the package came from here.
//!
//! A copy Velopack did not install — a build run from `target\` — has nothing to update: the
//! General page's group is greyed there, as macOS greys it in a development build.

use std::path::Path;
use std::sync::mpsc::{Sender, channel};
use std::time::Duration;

use agent_watch_core::changelog::{logical_lines, unseen};
use agent_watch_windows::update_feed::{FeedRefusal, SIGNATURE_SUFFIX, verify};
use slint::{ComponentHandle, ModelRc, Timer, VecModel};
use velopack::bundle::Manifest;
use velopack::sources::{FileSource, HttpSource, UpdateSource};
use velopack::{
    Error, HttpHeader, HttpOptions, UpdateCheck, UpdateInfo, UpdateManager, UpdateOptions,
    VelopackAsset, VelopackAssetFeed,
};

use crate::ui::{NoteLine, UpdateWindow};

/// Where the feed and its packages are: the latest release on GitHub. A build made with
/// `AGENT_WATCH_UPDATE_FEED` set takes that instead — an address, or a folder for a test in
/// Windows Sandbox — and `AGENT_WATCH_FEED_KEY` the key its feed is signed with. The release is
/// built with neither.
const FEED: &str = match option_env!("AGENT_WATCH_UPDATE_FEED") {
    Some(feed) => feed,
    None => "https://github.com/glockbender/agentwatcher/releases/latest/download/",
};

/// A build for a test of installing and updating, made with a feed of its own: like a debug
/// build it opens the settings window when started with `--settings`, which is how
/// `update-check.ps1` reaches Check Now.
pub const IS_TEST_BUILD: bool = option_env!("AGENT_WATCH_UPDATE_FEED").is_some();

/// The public half of the owner's key, as `agent-watch-feed-key public` prints it, from
/// `feed-key.pub` beside the package's manifest: one line, and an empty file while there is no key
/// yet. A file rather than a literal, so `release.ps1` and the Mac's release probe read the key
/// without parsing this source.
const FEED_KEY: &str = match option_env!("AGENT_WATCH_FEED_KEY") {
    Some(key) => key,
    None => include_str!("../feed-key.pub").trim_ascii(),
};

/// How every request introduces the app: its name, not its version (Swift's `AppUpdate`).
const USER_AGENT: &str = "AgentWatch";

/// How long the feed may take; a package may take as long as it takes.
const FEED_TIMEOUT: Duration = Duration::from_secs(30);

/// How long after the start the first check waits, so it does not compete with what the person
/// started the app for, and how often it looks again while the app runs.
const FIRST_CHECK: Duration = Duration::from_secs(5);
const CHECK_INTERVAL: Duration = Duration::from_hours(24);

// The words, as Sparkle's window says them on macOS.
const WINDOW_TITLE: &str = "Software Update";
const AVAILABLE_HEADING: &str = "A new version of Agent Watch is available!";
const DOWNLOADING_HEADING: &str = "Downloading update…";
const UP_TO_DATE_HEADING: &str = "You’re up-to-date!";
const ERROR_HEADING: &str = "Update Error!";
const CHECK_FAILED: &str =
    "An error occurred in retrieving update information. Please try again later.";
const INSTALL_FAILED: &str =
    "An error occurred while downloading or installing the update. Please try again later.";
const LATER: &str = "Remind Me Later";
const INSTALL: &str = "Install Update";
const CANCEL: &str = "Cancel";
const OK: &str = "OK";

/// The feed as Velopack asks for it, with its signature checked before Velopack sees a byte.
struct SignedSource {
    /// Where a package is fetched from: the same place, by its plain name.
    packages: Box<dyn UpdateSource>,
}

impl SignedSource {
    fn new() -> Self {
        let packages: Box<dyn UpdateSource> = if is_address(FEED) {
            Box::new(HttpSource::new_with_options(FEED, options(None)))
        } else {
            Box::new(FileSource::new(FEED))
        };
        SignedSource { packages }
    }

    /// The bytes of `name` in the feed's place.
    fn fetch(name: &str) -> Result<String, Error> {
        if is_address(FEED) {
            let url = format!("{}/{name}", FEED.trim_end_matches('/'));
            velopack::download::download_url_as_string(&url, Some(&options(Some(FEED_TIMEOUT))))
        } else {
            Ok(std::fs::read_to_string(Path::new(FEED).join(name))?)
        }
    }
}

impl UpdateSource for SignedSource {
    fn get_release_feed(
        &self,
        channel: &str,
        _app: &Manifest,
        _staged_user_id: &str,
    ) -> Result<VelopackAssetFeed, Error> {
        let name = format!("releases.{channel}.json");
        let feed = Self::fetch(&name)?;
        let signature = Self::fetch(&format!("{name}{SIGNATURE_SUFFIX}"))?;
        verify(feed.as_bytes(), &signature, FEED_KEY)
            .map_err(|refusal| Error::Other(refusal.text().to_owned()))?;
        let feed: VelopackAssetFeed = serde_json::from_str(&feed)?;
        // Velopack falls back to SHA-1 where a package has no SHA-256; the signed feed must name
        // the stronger one for every package, or none of it is taken.
        if feed.Assets.iter().any(|asset| asset.SHA256.is_empty()) {
            return Err(Error::Other(FeedRefusal::Mismatch.text().to_owned()));
        }
        Ok(feed)
    }

    fn download_release_entry(
        &self,
        asset: &VelopackAsset,
        local_file: &Path,
        progress_sender: Option<Sender<i16>>,
    ) -> Result<(), Error> {
        self.packages
            .download_release_entry(asset, local_file, progress_sender)
    }
}

fn is_address(feed: &str) -> bool {
    feed.starts_with("https://") || feed.starts_with("http://")
}

fn options(timeout: Option<Duration>) -> HttpOptions {
    HttpOptions {
        Headers: vec![HttpHeader {
            Name: "User-Agent".to_owned(),
            Value: USER_AGENT.to_owned(),
        }],
        TimeoutMilliseconds: timeout.map_or(0, |timeout| {
            u64::try_from(timeout.as_millis()).unwrap_or(u64::MAX)
        }),
    }
}

/// The updater, while the app runs: Velopack's manager when Velopack installed this copy, the
/// window while it is open, and the timer of the checks it makes by itself.
pub struct Updater {
    manager: Option<UpdateManager>,
    window: Option<UpdateWindow>,
    /// The update the window offers, until it is installed or put off.
    offered: Option<UpdateInfo>,
    /// A check or a download is under way; a second press waits for it.
    busy: bool,
    /// Bumped by Cancel: a download that ends under an older number is not installed.
    attempt: u32,
    timer: Timer,
}

thread_local! {
    static UPDATER: std::cell::RefCell<Option<Updater>> = const { std::cell::RefCell::new(None) };
}

/// Before anything else in `main`: started by Velopack's installer or updater with one of its
/// own arguments, the copy does what it asks and exits. A downloaded update is applied only from
/// the update window, never by surprise at a start.
pub fn run_installer_hooks(on_install: fn(), on_uninstall: fn()) {
    velopack::VelopackApp::build()
        .set_auto_apply_on_startup(false)
        // An update too: the version before it may not have written what this one needs.
        .on_after_install_fast_callback(move |_| on_install())
        .on_after_update_fast_callback(move |_| on_install())
        // Within the minute Velopack gives the hook: the agents' files are a few small writes.
        .on_before_uninstall_fast_callback(move |_| on_uninstall())
        .run();
}

/// Makes the updater. Answers the running version, or nothing in a copy Velopack did not
/// install; `schedule` then starts the checks it makes by itself.
pub fn start() -> Option<String> {
    let options = UpdateOptions {
        // Only full packages are published: there are no deltas to try first.
        MaximumDeltasBeforeFallback: -1,
        ..UpdateOptions::default()
    };
    let manager = UpdateManager::new(SignedSource::new(), Some(options), None).ok();
    let version = manager
        .as_ref()
        .map(UpdateManager::get_current_version_as_string);
    UPDATER.with(|updater| {
        *updater.borrow_mut() = Some(Updater {
            manager,
            window: None,
            offered: None,
            busy: false,
            attempt: 0,
            timer: Timer::default(),
        });
    });
    version
}

/// The setting changed, or the app started: the checks it makes by itself follow it.
pub fn schedule(checks: bool) {
    UPDATER.with(|updater| {
        let updater = updater.borrow();
        let Some(updater) = updater.as_ref() else {
            return;
        };
        if !checks || updater.manager.is_none() {
            updater.timer.stop();
            return;
        }
        updater
            .timer
            .start(slint::TimerMode::SingleShot, FIRST_CHECK, || {
                check(false);
                UPDATER.with(|updater| {
                    if let Some(updater) = updater.borrow().as_ref() {
                        updater
                            .timer
                            .start(slint::TimerMode::Repeated, CHECK_INTERVAL, || check(false));
                    }
                });
            });
    });
}

/// The General page's Check Now, or a check of the app's own when `asked` is false: then only a
/// newer version is shown, and nothing is said when there is none or the feed is out of reach.
pub fn check(asked: bool) {
    let manager = UPDATER.with(|updater| {
        let mut updater = updater.borrow_mut();
        let updater = updater.as_mut()?;
        if updater.busy {
            return None;
        }
        updater.busy = true;
        updater.manager.clone()
    });
    let Some(manager) = manager else {
        return;
    };
    std::thread::spawn(move || {
        let answer = manager.check_for_updates();
        let running = manager.get_current_version_as_string();
        let _ = slint::invoke_from_event_loop(move || {
            set_busy(false);
            match answer {
                Ok(UpdateCheck::UpdateAvailable(info)) => offer(*info, &running),
                Ok(UpdateCheck::NoUpdateAvailable | UpdateCheck::RemoteIsEmpty) => {
                    if asked {
                        tell(
                            UP_TO_DATE_HEADING,
                            &format!(
                                "Agent Watch {running} is currently the newest version available."
                            ),
                        );
                    }
                }
                Err(error) => {
                    if asked {
                        tell(ERROR_HEADING, &failure_text(&error, CHECK_FAILED));
                    }
                }
            }
        });
    });
}

fn set_busy(busy: bool) {
    UPDATER.with(|updater| {
        if let Some(updater) = updater.borrow_mut().as_mut() {
            updater.busy = busy;
        }
    });
}

/// What went wrong, in the words a person can act on: the feed's refusal as it is, anything else
/// as Sparkle's general sentence.
fn failure_text(error: &Error, general: &str) -> String {
    match error {
        Error::Other(text) => text.clone(),
        _ => general.to_owned(),
    }
}

/// The window, made on first use and brought forward.
fn window() -> Option<UpdateWindow> {
    UPDATER.with(|updater| {
        let mut updater = updater.borrow_mut();
        let updater = updater.as_mut()?;
        if updater.window.is_none() {
            let window = UpdateWindow::new().ok()?;
            window.set_window_title(WINDOW_TITLE.into());
            window.set_later_text(LATER.into());
            window.set_install_text(INSTALL.into());
            window.set_cancel_text(CANCEL.into());
            window.set_ok_text(OK.into());
            window.on_later(put_away);
            window.on_ok(put_away);
            window.on_cancel(cancel);
            window.on_install(install);
            // Its close button is Remind Me Later, or Cancel while it downloads.
            window.window().on_close_requested(|| {
                cancel();
                slint::CloseRequestResponse::HideWindow
            });
            updater.window = Some(window);
        }
        updater.window.as_ref().map(ComponentHandle::clone_strong)
    })
}

/// The window offering `info`, with what changed since `running`.
fn offer(info: UpdateInfo, running: &str) {
    let offered = info.TargetFullRelease.Version.clone();
    let notes = unseen(&info.TargetFullRelease.NotesMarkdown, running, &offered)
        .map(|text| note_lines(&text))
        .unwrap_or_default();
    UPDATER.with(|updater| {
        if let Some(updater) = updater.borrow_mut().as_mut() {
            updater.offered = Some(info);
        }
    });
    let Some(window) = window() else {
        return;
    };
    window.set_stage(0);
    window.set_heading(AVAILABLE_HEADING.into());
    window.set_detail(
        format!(
            "Agent Watch {offered} is now available—you have {running}. Would you like to \
             download it now?"
        )
        .into(),
    );
    window.set_notes(ModelRc::new(VecModel::from(notes)));
    let _ = window.show();
}

/// The changelog's lines as the window sets them: headings bold and without their marks,
/// bullets as bullets.
fn note_lines(text: &str) -> Vec<NoteLine> {
    logical_lines(text)
        .into_iter()
        .map(|line| {
            let heading = line.trim_start_matches('#');
            if heading.len() < line.len() {
                NoteLine {
                    text: heading.trim().into(),
                    heading: true,
                }
            } else {
                let text = line
                    .strip_prefix("- ")
                    .map_or(line.clone(), |item| format!("• {item}"));
                NoteLine {
                    text: text.into(),
                    heading: false,
                }
            }
        })
        .collect()
}

/// One message and OK: the answer to a check a person asked for.
fn tell(heading: &str, detail: &str) {
    let Some(window) = window() else {
        return;
    };
    window.set_stage(2);
    window.set_heading(heading.into());
    window.set_detail(detail.into());
    let _ = window.show();
}

fn put_away() {
    UPDATER.with(|updater| {
        if let Some(updater) = updater.borrow_mut().as_mut() {
            updater.offered = None;
            if let Some(window) = &updater.window {
                let _ = window.hide();
            }
        }
    });
}

/// Cancel while it downloads, or the close button: the download that is under way is let run
/// out and not installed.
fn cancel() {
    UPDATER.with(|updater| {
        if let Some(updater) = updater.borrow_mut().as_mut() {
            updater.attempt = updater.attempt.wrapping_add(1);
            updater.busy = false;
        }
    });
    put_away();
}

/// Install Update: downloads the package, which Velopack checks against the signed feed's
/// SHA-256, then hands it to Velopack's `Update.exe`, which waits for this copy to quit, puts the
/// new version in place and starts it.
fn install() {
    let started = UPDATER.with(|updater| {
        let mut updater = updater.borrow_mut();
        let updater = updater.as_mut()?;
        if updater.busy {
            return None;
        }
        let info = updater.offered.clone()?;
        let manager = updater.manager.clone()?;
        updater.busy = true;
        Some((manager, info, updater.attempt))
    });
    let Some((manager, info, attempt)) = started else {
        return;
    };
    if let Some(window) = window() {
        window.set_stage(1);
        window.set_heading(DOWNLOADING_HEADING.into());
        window.set_detail(slint::SharedString::new());
        window.set_progress(0.0);
    }
    std::thread::spawn(move || {
        let (progress, heard) = channel::<i16>();
        let reporter = std::thread::spawn(move || {
            for percent in heard {
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(window) = window() {
                        window.set_progress(f32::from(percent) / 100.0);
                    }
                });
            }
        });
        let downloaded = manager.download_updates(&info, Some(progress));
        let _ = reporter.join();
        let _ = slint::invoke_from_event_loop(move || {
            let current = UPDATER.with(|updater| {
                updater
                    .borrow()
                    .as_ref()
                    .is_some_and(|updater| updater.attempt == attempt)
            });
            if !current {
                return;
            }
            set_busy(false);
            let applied = downloaded.and_then(|()| {
                manager.wait_exit_then_apply_updates(
                    &info.TargetFullRelease,
                    false,
                    true,
                    Vec::<String>::new(),
                )
            });
            match applied {
                // `Update.exe` waits for this process: quitting lets it go on.
                Ok(()) => {
                    let _ = slint::quit_event_loop();
                }
                Err(error) => tell(ERROR_HEADING, &failure_text(&error, INSTALL_FAILED)),
            }
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn headings_lose_their_marks_and_bullets_become_bullets() {
        let lines = note_lines("## [0.8.0] - 2026-12-20\n\n### Added\n\n- One.\n  Two.");
        let shown: Vec<(String, bool)> = lines
            .iter()
            .map(|line| (line.text.to_string(), line.heading))
            .collect();
        assert_eq!(
            shown,
            [
                ("[0.8.0] - 2026-12-20".to_owned(), true),
                (String::new(), false),
                ("Added".to_owned(), true),
                (String::new(), false),
                ("• One. Two.".to_owned(), false),
            ]
        );
    }

    #[test]
    fn the_release_asks_github_by_plain_address() {
        assert!(is_address(FEED) || option_env!("AGENT_WATCH_UPDATE_FEED").is_some());
        let options = options(Some(FEED_TIMEOUT));
        assert_eq!(options.TimeoutMilliseconds, 30_000);
        assert_eq!(options.Headers[0].Value, "AgentWatch");
    }
}
