//! Windows' own Color dialog, as Swift's editor opens `NSColorPanel` from a colour well. It opens
//! with the colour mixer shown, so a person may type the three numbers, and the sixteen colours a
//! person adds to its set are kept for as long as the app runs, as the panel keeps its swatches.
//!
//! Like the file dialogs it runs its own message loop until it is answered, so the shell calls it
//! from a thread of its own. It has no alpha: a colour is three bytes.

use std::sync::{Mutex, PoisonError};

use windows_sys::Win32::UI::Controls::Dialogs::{
    CC_ANYCOLOR, CC_FULLOPEN, CC_RGBINIT, CHOOSECOLORW, ChooseColorW,
};

use crate::colour_ref::{colour_ref, rgb_of};

/// White, sixteen times: the set a person adds colours to, empty at the start.
static CUSTOM: Mutex<[u32; 16]> = Mutex::new([0x00FF_FFFF; 16]);

/// The colour a person chose, red, green and blue, or nothing when they cancelled. `owner` is the
/// window the dialog belongs to, by its number; `initial` is the colour it opens on.
pub fn choose_colour(owner: isize, initial: [u8; 3]) -> Option<[u8; 3]> {
    let mut custom = *CUSTOM.lock().unwrap_or_else(PoisonError::into_inner);
    let mut dialog = CHOOSECOLORW {
        lStructSize: u32::try_from(size_of::<CHOOSECOLORW>()).ok()?,
        hwndOwner: owner as _,
        rgbResult: colour_ref(initial),
        lpCustColors: custom.as_mut_ptr(),
        Flags: CC_RGBINIT | CC_FULLOPEN | CC_ANYCOLOR,
        ..Default::default()
    };
    // SAFETY: `lpCustColors` names the sixteen colours the call reads and writes, on this
    // thread's stack until the call returns.
    let chosen = unsafe { ChooseColorW(&raw mut dialog) } != 0;
    *CUSTOM.lock().unwrap_or_else(PoisonError::into_inner) = custom;
    chosen.then(|| rgb_of(dialog.rgbResult))
}
