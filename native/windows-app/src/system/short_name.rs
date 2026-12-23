//! The short name of a file or folder, `12A0~1`, which an NTFS disk may keep beside the long one.

use std::path::Path;

use windows_sys::Win32::Storage::FileSystem::GetShortPathNameW;

use super::wide;

/// The last part of `path` in its short form. A name the disk keeps no short form of comes back
/// as it is; `None` when the item is not there or cannot be asked.
pub(crate) fn short_name(path: &Path) -> Option<String> {
    let path = wide(path.to_str()?);
    // SAFETY: `path` ends in a zero; with no buffer the call only says how long one has to be.
    let needed = unsafe { GetShortPathNameW(path.as_ptr(), std::ptr::null_mut(), 0) };
    let mut buffer = vec![0_u16; usize::try_from(needed).ok().filter(|size| *size > 0)?];
    // SAFETY: `path` ends in a zero, and `buffer` is as long as the call is told.
    let written = unsafe { GetShortPathNameW(path.as_ptr(), buffer.as_mut_ptr(), needed) };
    let short = String::from_utf16(buffer.get(..usize::try_from(written).ok()?)?).ok()?;
    Some(Path::new(&short).file_name()?.to_str()?.to_owned())
}
