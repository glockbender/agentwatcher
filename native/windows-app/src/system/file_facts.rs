//! What the disk walk needs of one file or folder, read through a handle opened for its
//! attributes alone: the handle reads no data, waits on no other program's sharing, and, opened
//! on a reparse point itself, follows no link and fetches no cloud file.

use std::fs::OpenOptions;
use std::io;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::path::Path;

use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::Storage::FileSystem::{
    BY_HANDLE_FILE_INFORMATION, FILE_ATTRIBUTE_TAG_INFO, FILE_FLAG_BACKUP_SEMANTICS,
    FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE, FILE_SHARE_READ,
    FILE_SHARE_WRITE, FILE_STANDARD_INFO, FileAttributeTagInfo, FileStandardInfo,
    GetFileInformationByHandle, GetFileInformationByHandleEx,
};

/// One file's or folder's facts, as its own handle gives them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileFacts {
    pub attributes: u32,
    /// The reparse point's tag; 0 for an item that is none.
    pub reparse_tag: u32,
    /// The bytes the file system set aside for it.
    pub allocated: i64,
    pub links: u32,
    pub volume: u32,
    pub index: u64,
}

/// The facts of the item at `path` itself, not of what a link there points to.
pub fn file_facts(path: &Path) -> io::Result<FileFacts> {
    let file = OpenOptions::new()
        .access_mode(FILE_READ_ATTRIBUTES)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)?;
    let handle = file.as_raw_handle() as HANDLE;
    // SAFETY: the structure is plain data, for which all zeroes is a valid value.
    let mut general: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
    // SAFETY: the handle is open; `general` is a live structure of the type the call writes.
    if unsafe { GetFileInformationByHandle(handle, &raw mut general) } == 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: as above.
    let mut standard: FILE_STANDARD_INFO = unsafe { std::mem::zeroed() };
    // SAFETY: the handle is open; `standard` is live, and the size passed is its own.
    if unsafe {
        GetFileInformationByHandleEx(
            handle,
            FileStandardInfo,
            (&raw mut standard).cast(),
            u32::try_from(size_of::<FILE_STANDARD_INFO>()).map_err(io::Error::other)?,
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: as above.
    let mut tag: FILE_ATTRIBUTE_TAG_INFO = unsafe { std::mem::zeroed() };
    // SAFETY: the handle is open; `tag` is live, and the size passed is its own.
    if unsafe {
        GetFileInformationByHandleEx(
            handle,
            FileAttributeTagInfo,
            (&raw mut tag).cast(),
            u32::try_from(size_of::<FILE_ATTRIBUTE_TAG_INFO>()).map_err(io::Error::other)?,
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    Ok(FileFacts {
        attributes: general.dwFileAttributes,
        reparse_tag: tag.ReparseTag,
        allocated: standard.AllocationSize,
        links: general.nNumberOfLinks,
        volume: general.dwVolumeSerialNumber,
        index: (u64::from(general.nFileIndexHigh) << 32) | u64::from(general.nFileIndexLow),
    })
}
