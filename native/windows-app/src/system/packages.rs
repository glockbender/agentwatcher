//! Where an installed package lies, asked of the package manager by the package's family: the
//! folder under `WindowsApps` that no listing of that folder may reach.

use std::ffi::OsString;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::PathBuf;

use windows_sys::Win32::Foundation::{ERROR_INSUFFICIENT_BUFFER, ERROR_SUCCESS};
use windows_sys::Win32::Storage::Packaging::Appx::{
    GetPackagePathByFullName, GetPackagesByPackageFamily,
};

/// The folder of the account's package of `family`, such as `Claude_pzs8sxrjxfjjc`, or none when
/// the account has no package of that family. Of several, the first the package manager names.
pub fn package_folder(family: &str) -> Option<PathBuf> {
    let family: Vec<u16> = std::ffi::OsStr::new(family)
        .encode_wide()
        .chain(Some(0))
        .collect();
    let mut count = 0u32;
    let mut length = 0u32;
    // SAFETY: the family is a NUL-terminated wide string; with null buffers the call only writes
    // the two counts it needs.
    let status = unsafe {
        GetPackagesByPackageFamily(
            family.as_ptr(),
            &raw mut count,
            std::ptr::null_mut(),
            &raw mut length,
            std::ptr::null_mut(),
        )
    };
    if status != ERROR_INSUFFICIENT_BUFFER || count == 0 || length == 0 {
        return None;
    }
    let mut names = vec![std::ptr::null_mut::<u16>(); count as usize];
    let mut buffer = vec![0u16; length as usize];
    // SAFETY: `names` holds `count` pointers and `buffer` `length` characters, the sizes the
    // first call asked for; the call fills them and points each name into `buffer`.
    let status = unsafe {
        GetPackagesByPackageFamily(
            family.as_ptr(),
            &raw mut count,
            names.as_mut_ptr(),
            &raw mut length,
            buffer.as_mut_ptr(),
        )
    };
    if status != ERROR_SUCCESS || count == 0 {
        return None;
    }
    let full_name = *names.first()?;
    let mut path_length = 0u32;
    // SAFETY: `full_name` points at a NUL-terminated name inside `buffer`, which lives to the end
    // of the function; with a null path the call only writes the length it needs.
    let status =
        unsafe { GetPackagePathByFullName(full_name, &raw mut path_length, std::ptr::null_mut()) };
    if status != ERROR_INSUFFICIENT_BUFFER || path_length == 0 {
        return None;
    }
    let mut path = vec![0u16; path_length as usize];
    // SAFETY: as above, with `path` holding the `path_length` characters the call asked for.
    let status =
        unsafe { GetPackagePathByFullName(full_name, &raw mut path_length, path.as_mut_ptr()) };
    if status != ERROR_SUCCESS {
        return None;
    }
    let name = path.split(|&unit| unit == 0).next().unwrap_or_default();
    Some(PathBuf::from(OsString::from_wide(name)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_family_the_account_lacks_has_no_folder() {
        assert_eq!(
            package_folder("AgentWatch.NoSuchPackage_0000000000000"),
            None
        );
    }
}
