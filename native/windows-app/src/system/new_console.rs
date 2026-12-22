//! A program started in a console of its own.
//!
//! `std::process::Command` hands a child this process's own standard handles whenever it has any,
//! and a copy of the app started from a script has them: the program then read the script's input
//! in the new console, found it at its end and left at once (Measured on Windows 10.0.22621).
//! `CreateProcessW` with no handles named gives it the new console's.

use std::ffi::{OsStr, OsString};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{FromRawHandle, OwnedHandle};
use std::path::Path;
use std::ptr;

use windows_sys::Win32::System::Threading::{
    CREATE_NEW_CONSOLE, CREATE_UNICODE_ENVIRONMENT, CreateProcessW, PROCESS_INFORMATION,
    STARTUPINFOW,
};

/// Starts `program` with `words` in a new console, drawn by whichever terminal the person has
/// chosen, in `folder` and with `environment` alone. The words go into a command line as they are,
/// so only plain ones are taken.
///
/// # Errors
///
/// When a word is not plain, or Windows does not start the program.
pub fn open_console(
    program: &Path,
    words: &[&str],
    environment: Vec<(OsString, OsString)>,
    folder: Option<&Path>,
) -> std::io::Result<()> {
    let plain = |word: &&str| {
        !word.is_empty()
            && word
                .chars()
                .all(|letter| letter.is_ascii_alphanumeric() || "-_.".contains(letter))
    };
    if !words.iter().all(plain) {
        return Err(std::io::Error::other("a word that may not be typed"));
    }
    let application = with_nul(program.as_os_str());
    // A path holds no quotation mark, so this is all the quoting it needs.
    let mut line = OsString::from("\"");
    line.push(program);
    line.push("\"");
    for word in words {
        line.push(" ");
        line.push(word);
    }
    let mut line = with_nul(&line);
    let block = environment_block(environment);
    let folder = folder.map(|folder| with_nul(folder.as_os_str()));
    let startup = STARTUPINFOW {
        cb: u32::try_from(size_of::<STARTUPINFOW>()).unwrap_or_default(),
        ..Default::default()
    };
    let mut started = PROCESS_INFORMATION::default();
    // SAFETY: every text ends in a NUL and outlives the call, the command line is writable, the
    // block ends in two NULs and is named as UTF-16, and both structures are this function's own.
    let made = unsafe {
        CreateProcessW(
            application.as_ptr(),
            line.as_mut_ptr(),
            ptr::null(),
            ptr::null(),
            0,
            CREATE_NEW_CONSOLE | CREATE_UNICODE_ENVIRONMENT,
            block.as_ptr().cast(),
            folder.as_ref().map_or(ptr::null(), Vec::as_ptr),
            &raw const startup,
            &raw mut started,
        )
    };
    if made == 0 {
        return Err(std::io::Error::last_os_error());
    }
    // SAFETY: the call succeeded, so both handles are open and nobody else's to close.
    unsafe {
        drop(OwnedHandle::from_raw_handle(started.hProcess));
        drop(OwnedHandle::from_raw_handle(started.hThread));
    }
    Ok(())
}

fn with_nul(text: &OsStr) -> Vec<u16> {
    text.encode_wide().chain([0]).collect()
}

/// `name=value` after `name=value`, each ended by a NUL and the whole by one more, in the order
/// of the names Windows asks for.
fn environment_block(mut environment: Vec<(OsString, OsString)>) -> Vec<u16> {
    environment.sort_by_key(|(name, _)| name.to_ascii_uppercase());
    let mut block: Vec<u16> = environment
        .iter()
        .flat_map(|(name, value)| {
            name.encode_wide()
                .chain([u16::from(b'=')])
                .chain(value.encode_wide())
                .chain([0])
        })
        .collect();
    if block.is_empty() {
        block.push(0);
    }
    block.push(0);
    block
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_environment_is_written_in_the_order_of_its_names() {
        let pair = |name: &str, value: &str| (OsString::from(name), OsString::from(value));
        let block = environment_block(vec![pair("b", "2"), pair("A", "1")]);
        assert_eq!(String::from_utf16(&block).unwrap(), "A=1\0b=2\0\0");
        assert_eq!(environment_block(Vec::new()), [0, 0]);
    }

    #[test]
    fn a_word_that_would_need_quoting_starts_nothing() {
        let program = Path::new(r"C:\Windows\System32\cmd.exe");
        for word in ["", "a b", "a&b", "a\"b"] {
            assert!(open_console(program, &["attach", word], Vec::new(), None).is_err());
        }
    }
}
