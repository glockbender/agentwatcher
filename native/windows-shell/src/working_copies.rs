//! The Working Copies page, Swift's `WorktreeDiskView`: a repository chosen in Windows' folder
//! browser, its working copies scanned off the event loop by `worktree_report`, and the report
//! drawn in the core's words (`working_copies_page`). Nothing is cleaned: Windows cannot yet
//! tell that nobody uses a cache (ADR-0042).

use std::collections::{BTreeSet, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use agent_watch_core::session::SessionSnapshot;
use agent_watch_core::working_copies::{RemoteHistory, open_working_folders};
use agent_watch_core::working_copies_page as words;
use agent_watch_windows::worktree_report::{self, WorktreeDiskReport};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};

use crate::ui::{SettingsWindow, WorkingCopies, WorkingCopy, WorkingCopyFolder};

/// The longest a scan runs, as Swift's.
const SCAN_LIMIT: Duration = Duration::from_secs(60);
/// The file manager the folder buttons open: the one word of the page that is Windows'.
const SHOW_IN_EXPLORER: &str = "Show in Explorer";

#[derive(Default)]
pub struct WorkingCopiesPage {
    folder: Option<PathBuf>,
    progress: Option<&'static str>,
    report: Option<WorktreeDiskReport>,
    error: Option<String>,
    /// The copies unfolded, by folder: a new scan keeps them open.
    expanded: HashSet<PathBuf>,
}

impl WorkingCopiesPage {
    fn folder_chosen(&mut self, folder: PathBuf) {
        self.folder = Some(folder);
        self.report = None;
        self.error = None;
        self.expanded.clear();
    }

    fn toggle(&mut self, index: usize) {
        let Some(entry) = self
            .report
            .as_ref()
            .and_then(|report| report.worktrees.get(index))
        else {
            return;
        };
        if !self.expanded.remove(&entry.folder) {
            self.expanded.insert(entry.folder.clone());
        }
    }

    fn scanned(&mut self, answer: Result<WorktreeDiskReport, String>) {
        self.progress = None;
        match answer {
            Ok(report) => {
                self.report = Some(report);
                self.error = None;
            }
            Err(error) => {
                self.report = None;
                self.error = Some(error);
            }
        }
    }

    fn draw(&self, page: &WorkingCopies<'_>) {
        page.set_repository_title(words::REPOSITORY.into());
        let folder = self
            .folder
            .as_ref()
            .map_or_else(|| words::CHOOSE_FOLDER.into(), |folder| shown(folder));
        page.set_folder_button(button_text(&folder).into());
        page.set_folder_label(folder.into());
        page.set_scan_button(words::SCAN.into());
        page.set_can_scan(self.folder.is_some());
        page.set_busy(self.progress.is_some());
        page.set_progress(self.progress.unwrap_or_default().into());
        page.set_error(self.error.clone().unwrap_or_default().into());
        page.set_by_size(words::BY_SIZE.into());
        page.set_measured_title(words::MEASURED.into());
        page.set_measured_note(words::MEASURED_NOTE.into());
        page.set_owner_title(words::OWNER.into());
        page.set_local_work_title(words::LOCAL_WORK.into());
        page.set_no_folders(words::NO_FOLDERS.into());
        page.set_show_button(SHOW_IN_EXPLORER.into());
        page.set_copy_button(words::COPY_PATH.into());
        page.set_has_report(self.report.is_some());
        let Some(report) = &self.report else {
            page.set_copies(ModelRc::default());
            return;
        };
        page.set_measured_size(words::size_text(Some(report.measured_bytes())).into());
        let copies: Vec<WorkingCopy> = report
            .worktrees
            .iter()
            .map(|entry| {
                let folder_name = entry
                    .folder
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let (owner, evidence) = words::owner_text(entry.owner);
                let concerns: Vec<String> = entry
                    .concerns
                    .iter()
                    .map(|concern| concern.text())
                    .collect();
                WorkingCopy {
                    title: words::entry_title(entry.branch.as_deref(), &folder_name).into(),
                    path: shown(&entry.folder).into(),
                    summary: concerns.first().cloned().unwrap_or_default().into(),
                    size: words::size_text(entry.allocated_bytes).into(),
                    expanded: self.expanded.contains(&entry.folder),
                    owner: owner.into(),
                    owner_evidence: evidence.into(),
                    local_work: words::local_work_text(entry.changes).into(),
                    history: entry
                        .remote_history
                        .map(RemoteHistory::text)
                        .unwrap_or_default()
                        .into(),
                    concerns: strings(concerns),
                    folders: Rc::new(VecModel::from(
                        entry
                            .folders
                            .iter()
                            .map(|build| WorkingCopyFolder {
                                name: build
                                    .folder
                                    .file_name()
                                    .map(|name| name.to_string_lossy().into_owned())
                                    .unwrap_or_default()
                                    .into(),
                                size: words::size_text(build.allocated_bytes).into(),
                                evidence: build.evidence.into(),
                                concern: build.concern.clone().into(),
                                path: shown(&build.folder).into(),
                            })
                            .collect::<Vec<_>>(),
                    ))
                    .into(),
                }
            })
            .collect();
        page.set_copies(Rc::new(VecModel::from(copies)).into());
    }
}

/// A folder as a person writes it on Windows: without the `\\?\` that a canonical path carries,
/// and with backslashes where Git wrote `/` (`git worktree list` says `C:/work/repo`). Explorer's
/// `/select,` finds nothing by a path with `/`.
fn shown(folder: &Path) -> String {
    let text = folder.to_string_lossy();
    text.strip_prefix(r"\\?\")
        .unwrap_or(&text)
        .replace('/', "\\")
}

/// The most characters the folder button shows. Its text is the whole path, as Swift's, and a
/// button as wide as a long path pushed the page past the window's edge, where macOS's button
/// cuts its own title.
const BUTTON_CHARACTERS: usize = 44;

/// The folder button's text: the path, or its end after `…` when it is longer than the button
/// holds, since the end names the repository.
fn button_text(path: &str) -> String {
    let count = path.chars().count();
    if count <= BUTTON_CHARACTERS {
        return path.to_owned();
    }
    let end: String = path.chars().skip(count - (BUTTON_CHARACTERS - 1)).collect();
    format!("\u{2026}{end}")
}

fn strings(lines: Vec<String>) -> ModelRc<SharedString> {
    Rc::new(VecModel::from(
        lines
            .into_iter()
            .map(SharedString::from)
            .collect::<Vec<_>>(),
    ))
    .into()
}

/// The folders the open sessions work in. Windows reads no other process's working folder
/// (ADR-0040), and a desktop chat's folder is not known either, so with any session open the
/// answer is that it is not known, and the report says so of every copy.
fn active_folders(sessions: &[SessionSnapshot]) -> Option<BTreeSet<PathBuf>> {
    open_working_folders(sessions, |_| None, |_| None)
}

/// A change of the page's state, then the page drawn again.
fn with_page(change: impl FnOnce(&mut WorkingCopiesPage)) {
    crate::APP.with(|app| {
        let mut app = app.borrow_mut();
        let Some(app) = app.as_mut() else {
            return;
        };
        change(&mut app.working_copies);
        if let Some(window) = &app.settings_window {
            app.working_copies.draw(&window.global::<WorkingCopies>());
        }
    });
}

/// The page opened from the sidebar: drawn as it was left.
pub fn opened() {
    with_page(|_| {});
}

fn choose_folder() {
    let owner = crate::settings_owner();
    std::thread::spawn(move || {
        let chosen = agent_watch_windows::choose_folder(owner.unwrap_or(0), words::REPOSITORY);
        if let Some(folder) = chosen {
            let _ = slint::invoke_from_event_loop(move || {
                with_page(|page| page.folder_chosen(folder));
            });
        }
    });
}

fn scan() {
    let mut asked = None;
    crate::APP.with(|app| {
        let app = app.borrow();
        let Some(app) = app.as_ref() else {
            return;
        };
        let sessions: Vec<SessionSnapshot> = app.engine.snapshots().values().cloned().collect();
        asked = app
            .working_copies
            .folder
            .clone()
            .filter(|_| app.working_copies.progress.is_none())
            .map(|folder| (folder, active_folders(&sessions)));
    });
    let Some((folder, active)) = asked else {
        return;
    };
    with_page(|page| {
        page.progress = Some(words::SCANNING);
        page.error = None;
    });
    std::thread::spawn(move || {
        let answer = worktree_report::scan(&folder, SCAN_LIMIT, active.as_ref())
            .map_err(|failure| failure.text().to_owned());
        let _ = slint::invoke_from_event_loop(move || {
            with_page(|page| page.scanned(answer));
        });
    });
}

/// `Show in Explorer`: the folder selected in its parent, as Finder shows it on macOS.
fn show(path: &str) {
    use std::os::windows::process::CommandExt;
    // Explorer reads its own command line: the path quoted after the comma, not the whole word.
    let _ = std::process::Command::new("explorer.exe")
        .raw_arg(format!("/select,\"{path}\""))
        .spawn();
}

pub fn wire(window: &SettingsWindow) {
    let page = window.global::<WorkingCopies>();
    page.on_choose_folder(choose_folder);
    page.on_scan(scan);
    page.on_toggle(|at| {
        with_page(|page| page.toggle(usize::try_from(at).unwrap_or(usize::MAX)));
    });
    page.on_show(|path| show(&path));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_is_shown_as_windows_writes_it() {
        assert_eq!(shown(Path::new(r"\\?\C:\work\repo")), r"C:\work\repo");
        assert_eq!(shown(Path::new(r"C:\work\repo")), r"C:\work\repo");
        assert_eq!(shown(Path::new("C:/work/repo")), r"C:\work\repo");
    }

    #[test]
    fn a_long_folder_keeps_its_end_on_the_button() {
        assert_eq!(button_text(r"C:\work\repo"), r"C:\work\repo");
        let long = r"C:\Users\someone\AppData\Local\Temp\agent-watch-settings-0123\wc-check";
        let text = button_text(long);
        assert_eq!(text.chars().count(), BUTTON_CHARACTERS);
        assert!(text.starts_with('\u{2026}') && text.ends_with(r"\wc-check"));
    }

    #[test]
    fn with_no_session_open_every_folder_is_known_to_be_free() {
        assert_eq!(active_folders(&[]), Some(BTreeSet::new()));
    }
}
