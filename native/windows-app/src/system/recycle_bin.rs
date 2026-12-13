//! The Win32 half of `theme_files::delete_theme`'s bin: a file moved to the Recycle Bin, where it
//! can be put back, as Swift moves a theme's file to the Trash.

use std::io;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;

use windows_sys::Win32::UI::Shell::{
    FO_DELETE, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT, FOF_WANTNUKEWARNING,
    SHFILEOPSTRUCTW, SHFileOperationW,
};

/// Into the bin, with no question and no progress window — the page has asked already — but
/// with Windows' own warning when the file cannot go to the bin and would be gone for good: a
/// file on a drive with no bin, or larger than the bin holds.
#[expect(
    clippy::cast_possible_truncation,
    reason = "the flags are declared as u32 and all fit the u16 the structure holds"
)]
const FLAGS: u16 =
    (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_NOERRORUI | FOF_SILENT | FOF_WANTNUKEWARNING) as u16;

/// Moves `file` to the Recycle Bin. The path is made absolute first: the call deletes a file
/// named by a relative path for good, whatever the flags say.
///
/// # Errors
///
/// The call's code when it fails, and `Interrupted` when the person turned down the warning
/// that the file would be deleted for good.
pub fn move_to_recycle_bin(file: &Path) -> io::Result<()> {
    let absolute = std::path::absolute(file)?;
    // The call takes a list of paths, each ended by a zero and the list by another.
    let from: Vec<u16> = absolute.as_os_str().encode_wide().chain([0, 0]).collect();
    let mut operation = SHFILEOPSTRUCTW {
        wFunc: FO_DELETE,
        pFrom: from.as_ptr(),
        fFlags: FLAGS,
        ..Default::default()
    };
    // SAFETY: `from` is a double-zero-ended list that outlives the call; the rest is plain.
    let code = unsafe { SHFileOperationW(&raw mut operation) };
    if code != 0 {
        return Err(io::Error::other(format!(
            "Windows could not move the file to the Recycle Bin (code {code:#x})."
        )));
    }
    if operation.fAnyOperationsAborted != 0 {
        return Err(io::Error::new(
            io::ErrorKind::Interrupted,
            "The file was not deleted for good, so it stays.",
        ));
    }
    Ok(())
}
