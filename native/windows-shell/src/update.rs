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

use agent_watch_core::JsonValue;
use agent_watch_core::changelog::{logical_lines, unseen};
use agent_watch_core::widget_settings::SettingWrite;
use agent_watch_windows::update_feed::{FeedRefusal, SIGNATURE_SUFFIX, verify};
use slint::{ComponentHandle, ModelRc, StyledText, Timer, VecModel};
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

/// The settings key of the version a person chose to skip: the checks the app makes by itself say
/// nothing of it, as Sparkle's `SUSkippedVersion` on macOS. A newer one is offered again.
const SKIPPED_VERSION: &str = "skippedUpdateVersion";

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
const SKIP: &str = "Skip This Version";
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
    /// A check is under way; a second press waits for it.
    checking: bool,
    /// The check under way answers a person's press: Check Now pressed during one of the app's own
    /// makes that one answer.
    asked: bool,
    download: Option<Download>,
    timer: Timer,
}

/// The download under way. Velopack holds a lock for as long as one runs, so a cancelled one is
/// let run out, and a second cannot start beside it.
#[derive(Debug, PartialEq, Eq)]
struct Download {
    version: String,
    /// False once cancelled: it is not installed when it ends.
    wanted: bool,
    /// Another version was asked for meanwhile: its download starts when this one ends.
    then_next: bool,
}

/// What an Install does about the download.
#[derive(Debug, PartialEq, Eq)]
enum Begin {
    Start,
    /// One is running: this version's, which is wanted again, or another's, which goes first.
    Wait,
}

/// What a download that ended leads to.
#[derive(Debug, PartialEq, Eq)]
enum Ended {
    Install,
    Next,
    Nothing,
}

impl Download {
    fn begin(running: &mut Option<Self>, version: &str) -> Begin {
        if let Some(download) = running {
            download.wanted = download.version == version;
            download.then_next = !download.wanted;
            return Begin::Wait;
        }
        *running = Some(Self {
            version: version.to_owned(),
            wanted: true,
            then_next: false,
        });
        Begin::Start
    }

    /// Whether a person waits for it, or for the one that follows it.
    const fn is_awaited(&self) -> bool {
        self.wanted || self.then_next
    }

    fn cancel(running: &mut Option<Self>) {
        if let Some(download) = running {
            download.wanted = false;
            download.then_next = false;
        }
    }

    fn end(running: &mut Option<Self>) -> Ended {
        match running.take() {
            Some(download) if download.wanted => Ended::Install,
            Some(download) if download.then_next => Ended::Next,
            _ => Ended::Nothing,
        }
    }
}

thread_local! {
    static UPDATER: std::cell::RefCell<Option<Updater>> = const { std::cell::RefCell::new(None) };
}

/// Lets the updater and its window go, at the app's end.
pub fn close() {
    drop(UPDATER.take());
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
            checking: false,
            asked: false,
            download: None,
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
    // Not beside a download a person waits for: the window shows it, and comes forward if asked.
    let downloading = UPDATER.with(|updater| {
        let updater = updater.borrow();
        let updater = updater.as_ref()?;
        let awaited = updater.download.as_ref().is_some_and(Download::is_awaited);
        awaited.then(|| updater.window.as_ref().map(ComponentHandle::clone_strong))
    });
    if let Some(window) = downloading {
        if let Some(window) = window.filter(|_| asked) {
            crate::bring_forward(&window);
        }
        return;
    }
    let manager = UPDATER.with(|updater| {
        let mut updater = updater.borrow_mut();
        let updater = updater.as_mut()?;
        if updater.checking {
            updater.asked |= asked;
            return None;
        }
        updater.checking = true;
        updater.asked = asked;
        updater.manager.clone()
    });
    let Some(manager) = manager else {
        return;
    };
    std::thread::spawn(move || {
        let answer = manager.check_for_updates();
        let running = manager.get_current_version_as_string();
        let _ = slint::invoke_from_event_loop(move || {
            let (asked, downloading) = UPDATER.with(|updater| {
                let mut updater = updater.borrow_mut();
                updater.as_mut().map_or((false, false), |updater| {
                    updater.checking = false;
                    let downloading = updater.download.as_ref();
                    (
                        std::mem::take(&mut updater.asked),
                        downloading.is_some_and(Download::is_awaited),
                    )
                })
            });
            // Install was pressed while this check ran: the window shows the download.
            if downloading {
                return;
            }
            match answer {
                Ok(UpdateCheck::UpdateAvailable(info)) => {
                    if asked || skipped() != Some(info.TargetFullRelease.Version.clone()) {
                        offer(*info, &running, asked);
                    }
                }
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

/// What went wrong, in the words a person can act on: the feed's refusal as it is, anything else
/// as Sparkle's general sentence.
fn failure_text(error: &Error, general: &str) -> String {
    match error {
        Error::Other(text) => text.clone(),
        _ => general.to_owned(),
    }
}

/// The window, made on first use.
fn window() -> Option<UpdateWindow> {
    UPDATER.with(|updater| {
        let mut updater = updater.borrow_mut();
        let updater = updater.as_mut()?;
        if updater.window.is_none() {
            let window = UpdateWindow::new().ok()?;
            window.set_window_title(WINDOW_TITLE.into());
            window.set_later_text(LATER.into());
            window.set_skip_text(SKIP.into());
            window.set_install_text(INSTALL.into());
            window.set_cancel_text(CANCEL.into());
            window.set_ok_text(OK.into());
            window.on_later(later);
            window.on_skip(skip);
            window.on_ok(put_away);
            window.on_open_link(|address| {
                // The notes are signed with the feed; still, only a web page is opened from them.
                if address.starts_with("https://") {
                    crate::system::open_address(&address);
                }
            });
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

/// The window offering `info`, with what changed since `running`; brought forward only for a person
/// who asked, not over what they are doing.
fn offer(info: UpdateInfo, running: &str, asked: bool) {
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
    if asked {
        crate::bring_forward(&window);
    } else {
        let _ = window.show();
    }
}

/// The changelog's lines as the window sets them, shaped as `ChangelogText` shapes them on macOS:
/// a version with its date and a section's name in bold, a bullet as `•`, and inside a line code,
/// emphasis and links as Markdown has them.
fn note_lines(text: &str) -> Vec<NoteLine> {
    logical_lines(text)
        .into_iter()
        .filter(|line| !line.is_empty())
        .enumerate()
        .map(|(index, line)| {
            let (text, heading, space) = if let Some(version) = line.strip_prefix("## ") {
                let version = version.replace(['[', ']'], "").replace(" - ", " — ");
                (version, true, 14.0)
            } else if let Some(section) = line.strip_prefix("### ") {
                (section.to_owned(), true, 6.0)
            } else if let Some(item) = line.strip_prefix("- ").or_else(|| line.strip_prefix("* ")) {
                (format!("• {item}"), false, 3.0)
            } else {
                (line, false, 3.0)
            };
            // A line Slint's Markdown does not take is shown as it is written.
            let styled = StyledText::from_markdown(&text)
                .unwrap_or_else(|_| StyledText::from_plain_text(&text));
            NoteLine {
                text: if heading { text } else { read_aloud(&text) }.into(),
                styled,
                heading,
                space: if index == 0 { 0.0 } else { space },
            }
        })
        .collect()
}

/// A line without the marks of its Markdown, for a screen reader: Slint gives the reader no text
/// of a styled line.
fn read_aloud(line: &str) -> String {
    let mut text = String::new();
    let mut rest = line;
    while let Some((before, link)) = rest.split_once('[') {
        text.push_str(before);
        rest = match link.split_once("](") {
            Some((name, after)) if !name.contains(['[', ']']) => {
                text.push_str(name);
                after.split_once(')').map_or("", |(_, after)| after)
            }
            _ => {
                text.push('[');
                link
            }
        };
    }
    text.push_str(rest);
    text.replace("**", "").replace('`', "")
}

/// One message and OK: the answer to a check a person asked for.
fn tell(heading: &str, detail: &str) {
    let Some(window) = window() else {
        return;
    };
    window.set_stage(2);
    window.set_heading(heading.into());
    window.set_detail(detail.into());
    crate::bring_forward(&window);
}

/// The version a person chose to skip, as the settings file names it.
fn skipped() -> Option<String> {
    crate::setting_text(SKIPPED_VERSION).filter(|version| !version.is_empty())
}

fn set_skipped(version: &str) {
    crate::write_settings(&[SettingWrite {
        key: SKIPPED_VERSION,
        value: JsonValue::string(version),
    }]);
}

/// Skip This Version: not offered again by the checks the app makes by itself.
fn skip() {
    let offered = UPDATER.with(|updater| {
        let updater = updater.borrow();
        let info = updater.as_ref()?.offered.as_ref()?;
        Some(info.TargetFullRelease.Version.clone())
    });
    put_away();
    if let Some(version) = offered {
        set_skipped(&version);
    }
}

/// Remind Me Later: a version skipped before and offered by Check Now is one to remind of again.
fn later() {
    put_away();
    if skipped().is_some() {
        set_skipped("");
    }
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
            Download::cancel(&mut updater.download);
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
        if updater.download.as_ref().is_some_and(Download::is_awaited) {
            return None;
        }
        let info = updater.offered.clone()?;
        let manager = updater.manager.clone()?;
        let begin = Download::begin(&mut updater.download, &info.TargetFullRelease.Version);
        Some((manager, info, begin))
    });
    let Some((manager, info, begin)) = started else {
        return;
    };
    if let Some(window) = window() {
        window.set_stage(1);
        window.set_heading(DOWNLOADING_HEADING.into());
        window.set_detail(slint::SharedString::new());
        window.set_progress(0.0);
    }
    if begin == Begin::Wait {
        return;
    }
    std::thread::spawn(move || {
        let (progress, heard) = channel::<i16>();
        let reporter = std::thread::spawn(move || {
            for percent in heard {
                let _ = slint::invoke_from_event_loop(move || {
                    let wanted = UPDATER.with(|updater| {
                        updater
                            .borrow()
                            .as_ref()
                            .and_then(|updater| updater.download.as_ref())
                            .is_some_and(|download| download.wanted)
                    });
                    if let Some(window) = window().filter(|_| wanted) {
                        window.set_progress(f32::from(percent) / 100.0);
                    }
                });
            }
        });
        let downloaded = manager.download_updates(&info, Some(progress));
        let _ = reporter.join();
        let _ = slint::invoke_from_event_loop(move || {
            let ended = UPDATER.with(|updater| {
                updater
                    .borrow_mut()
                    .as_mut()
                    .map_or(Ended::Nothing, |updater| {
                        Download::end(&mut updater.download)
                    })
            });
            if ended == Ended::Nothing {
                return;
            }
            if ended == Ended::Next {
                install();
                return;
            }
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
                ("0.8.0 — 2026-12-20".to_owned(), true),
                ("Added".to_owned(), true),
                ("• One. Two.".to_owned(), false),
            ]
        );
    }

    #[test]
    fn a_line_shows_its_emphasis_code_and_links_without_the_marks() {
        let lines = note_lines("- **Settings** and `cmd`. ([How](https://example.com/a#b))");
        assert_eq!(lines[0].text, "• Settings and cmd. (How)");
        let expected =
            StyledText::from_markdown("• **Settings** and `cmd`. ([How](https://example.com/a#b))");
        assert_eq!(Ok(&lines[0].styled), expected.as_ref());
    }

    /// Every line of the file the feed carries, so that none falls back to its raw marks.
    #[test]
    fn the_whole_changelog_is_markdown_the_window_can_set() {
        for line in logical_lines(include_str!("../../../CHANGELOG.md")) {
            let line = line.trim_start_matches(['#', '-', ' ']);
            assert!(StyledText::from_markdown(line).is_ok(), "{line}");
            if line.starts_with(|first: char| first.is_ascii_uppercase()) {
                assert!(!read_aloud(line).contains("]("), "{line}");
            }
        }
    }

    /// Cancel, then Install again while the first download still runs: Velopack would refuse a
    /// second beside it.
    #[test]
    fn an_install_pressed_again_waits_for_the_download_that_runs() {
        let mut running = None;
        assert_eq!(Download::begin(&mut running, "0.8.1"), Begin::Start);
        assert!(running.as_ref().is_some_and(Download::is_awaited));
        Download::cancel(&mut running);
        assert!(!running.as_ref().is_some_and(Download::is_awaited));
        assert_eq!(Download::begin(&mut running, "0.8.1"), Begin::Wait);
        assert_eq!(Download::end(&mut running), Ended::Install);

        assert_eq!(Download::begin(&mut running, "0.8.1"), Begin::Start);
        Download::cancel(&mut running);
        assert_eq!(Download::begin(&mut running, "0.8.2"), Begin::Wait);
        assert!(running.as_ref().is_some_and(Download::is_awaited));
        assert_eq!(Download::end(&mut running), Ended::Next);

        assert_eq!(Download::begin(&mut running, "0.8.2"), Begin::Start);
        Download::cancel(&mut running);
        assert_eq!(Download::end(&mut running), Ended::Nothing);
        assert_eq!(running, None);
    }

    #[test]
    fn the_release_asks_github_by_plain_address() {
        assert!(is_address(FEED) || option_env!("AGENT_WATCH_UPDATE_FEED").is_some());
        let options = options(Some(FEED_TIMEOUT));
        assert_eq!(options.TimeoutMilliseconds, 30_000);
        assert_eq!(options.Headers[0].Value, "AgentWatch");
    }
}
