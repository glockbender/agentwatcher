//! The Win32 half of a file chosen by a person: Windows' own Open and Save dialogs, as Swift
//! opens `NSOpenPanel` and `NSSavePanel` for a theme's import and export.
//!
//! The dialog runs its own message loop until it is answered, so the shell calls it from a
//! thread of its own rather than from inside a callback of its window's loop; the window that
//! owns the dialog is disabled while it is open, from that thread, as Windows does for an owner.

use std::ffi::OsString;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};

use windows_sys::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
use windows_sys::Win32::UI::Controls::Dialogs::{
    GetOpenFileNameW, GetSaveFileNameW, OFN_EXPLORER, OFN_FILEMUSTEXIST, OFN_HIDEREADONLY,
    OFN_NOCHANGEDIR, OFN_OVERWRITEPROMPT, OFN_PATHMUSTEXIST, OPENFILENAMEW,
};

/// The longest path the dialog may answer, in UTF-16 units: Windows' long-path limit.
const LONGEST: usize = 32_768;

/// The filter both dialogs show: JSON files, as Swift's `allowedContentTypes = [.json]`.
const JSON_FILTER: &str = "JSON (*.json)\0*.json\0";

/// The file a person chose to open, or nothing when they cancelled. `owner` is the window the
/// dialog belongs to, by its number; `title` is what the dialog asks.
pub fn choose_file_to_open(owner: isize, title: &str) -> Option<PathBuf> {
    ask(
        owner,
        title,
        None,
        OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_HIDEREADONLY,
        false,
    )
}

/// Where a person chose to save, or nothing when they cancelled: `suggested` is the name the
/// dialog offers, and Windows itself asks before a file there is replaced. An empty `title`
/// leaves the dialog's own.
pub fn choose_file_to_save(owner: isize, title: &str, suggested: &str) -> Option<PathBuf> {
    ask(
        owner,
        title,
        Some(suggested),
        OFN_OVERWRITEPROMPT | OFN_PATHMUSTEXIST | OFN_HIDEREADONLY,
        true,
    )
}

/// The folder a person chose, or nothing when they cancelled: Windows' folder browser in its
/// newer form, folders of the file system only, as Swift's `NSOpenPanel` with
/// `canChooseDirectories` for an agent's other folder and a repository. Its `Folder` field takes
/// a path typed or pasted, as the path field of `NSOpenPanel` does after Shift-Command-G.
pub fn choose_folder(owner: isize, title: &str) -> Option<PathBuf> {
    use windows_sys::Win32::System::Com::CoTaskMemFree;
    use windows_sys::Win32::UI::Shell::{
        BIF_EDITBOX, BIF_NEWDIALOGSTYLE, BIF_RETURNONLYFSDIRS, BROWSEINFOW, SHBrowseForFolderW,
        SHGetPathFromIDListEx,
    };
    let title: Vec<u16> = title.encode_utf16().chain([0]).collect();
    let mut name = vec![0_u16; LONGEST];
    let info = BROWSEINFOW {
        hwndOwner: owner as _,
        pszDisplayName: name.as_mut_ptr(),
        lpszTitle: title.as_ptr(),
        ulFlags: BIF_NEWDIALOGSTYLE | BIF_RETURNONLYFSDIRS | BIF_EDITBOX,
        ..Default::default()
    };
    // SAFETY: as in `ask`: the newer dialog wants an apartment on this thread.
    let initialized =
        unsafe { CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32) } >= 0;
    // SAFETY: `info` names buffers above that outlive the call; the display-name buffer is far
    // longer than the MAX_PATH the call writes into it.
    let list = unsafe { SHBrowseForFolderW(&raw const info) };
    let mut path = vec![0_u16; LONGEST];
    let found = !list.is_null()
        // SAFETY: `list` is the item the dialog answered, and `path` holds `LONGEST` units.
        && unsafe {
            SHGetPathFromIDListEx(list, path.as_mut_ptr(), u32::try_from(LONGEST).ok()?, 0)
        } != 0;
    if !list.is_null() {
        // SAFETY: the dialog's item is the caller's to free, once, with the task allocator.
        unsafe { CoTaskMemFree(list.cast()) };
    }
    if initialized {
        // SAFETY: pairs the successful `CoInitializeEx` above, on the same thread.
        unsafe { CoUninitialize() };
    }
    if !found {
        return None;
    }
    let length = path
        .iter()
        .position(|unit| *unit == 0)
        .unwrap_or(path.len());
    let path = PathBuf::from(OsString::from_wide(path.get(..length)?));
    path.is_absolute().then_some(path)
}

fn ask(
    owner: isize,
    title: &str,
    suggested: Option<&str>,
    flags: u32,
    save: bool,
) -> Option<PathBuf> {
    let wide = |text: &str| -> Vec<u16> { text.encode_utf16().chain([0]).collect() };
    let filter = wide(JSON_FILTER);
    let title = wide(title);
    let extension = wide("json");
    let mut file = vec![0_u16; LONGEST];
    for (slot, unit) in file.iter_mut().zip(
        suggested
            .unwrap_or_default()
            .encode_utf16()
            .take(LONGEST - 1),
    ) {
        *slot = unit;
    }
    let mut dialog = OPENFILENAMEW {
        lStructSize: u32::try_from(size_of::<OPENFILENAMEW>()).ok()?,
        hwndOwner: owner as _,
        lpstrFilter: filter.as_ptr(),
        nFilterIndex: 1,
        lpstrFile: file.as_mut_ptr(),
        nMaxFile: u32::try_from(LONGEST).ok()?,
        // No title of its own: the dialog's, "Open" or "Save As".
        lpstrTitle: if title.len() > 1 {
            title.as_ptr()
        } else {
            std::ptr::null()
        },
        lpstrDefExt: extension.as_ptr(),
        // The process's working folder stays where it was, whatever folder the person visits.
        Flags: flags | OFN_EXPLORER | OFN_NOCHANGEDIR,
        ..Default::default()
    };
    // SAFETY: a plain call on this thread; the dialog's shell parts want an apartment, and one
    // already there of another kind is left as it is.
    let initialized =
        unsafe { CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32) } >= 0;
    // SAFETY: every pointer in `dialog` names a buffer above that outlives the call, the file
    // buffer as long as `nMaxFile` says.
    let chosen = unsafe {
        if save {
            GetSaveFileNameW(&raw mut dialog)
        } else {
            GetOpenFileNameW(&raw mut dialog)
        }
    } != 0;
    if initialized {
        // SAFETY: pairs the successful `CoInitializeEx` above, on the same thread.
        unsafe { CoUninitialize() };
    }
    if !chosen {
        return None;
    }
    let length = file
        .iter()
        .position(|unit| *unit == 0)
        .unwrap_or(file.len());
    let path = PathBuf::from(OsString::from_wide(file.get(..length)?));
    (path.as_os_str().encode_wide().next().is_some() && Path::new(&path).is_absolute())
        .then_some(path)
}
