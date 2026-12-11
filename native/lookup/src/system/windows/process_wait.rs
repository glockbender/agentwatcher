//! A wait on one process's end in the system's thread pool (`RegisterWaitForSingleObject`): no
//! thread of ours, and no limit of 64 objects per wait as with `WaitForMultipleObjects`.

use std::ffi::c_void;
use std::mem::ManuallyDrop;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};

use windows_sys::Win32::Foundation::{
    ERROR_INVALID_PARAMETER, GetLastError, HANDLE, INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::System::Threading::{
    INFINITE, OpenProcess, PROCESS_SYNCHRONIZE, RegisterWaitForSingleObject, UnregisterWaitEx,
    WT_EXECUTEONLYONCE,
};

/// What opening a process for its end said.
pub(crate) enum Opened {
    Open(OwnedHandle),
    /// No process has this number: error 87 `ERROR_INVALID_PARAMETER`, as for a number never
    /// used (measured on Windows 10.0.22621).
    Gone,
    /// The process is there and will not be opened, or the system said something else.
    Refused,
}

/// Opens a process with the one right a wait needs.
pub(crate) fn open(process_id: u32) -> Opened {
    // Number 0 is the idle process, which answers 87 as a gone one does.
    if process_id == 0 {
        return Opened::Refused;
    }
    // SAFETY: no pointer is passed; the result is checked before it is used.
    let raw = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, 0, process_id) };
    if raw.is_null() {
        // SAFETY: reads this thread's last error, set by the call above.
        return refusal(unsafe { GetLastError() });
    }
    // SAFETY: `raw` is an open process handle nobody else owns; `OwnedHandle` closes it.
    Opened::Open(unsafe { OwnedHandle::from_raw_handle(raw) })
}

/// What a failed opening means: only "no such process" is an end.
fn refusal(error: u32) -> Opened {
    if error == ERROR_INVALID_PARAMETER {
        Opened::Gone
    } else {
        Opened::Refused
    }
}

/// What a wait does when its process ends: it may hand back the wait itself, which is then let go
/// from inside its own callback.
type OnEnd = Box<dyn Fn() -> Option<ProcessWait> + Send + Sync>;

/// A registered wait. Dropping it from any thread but its own callback's waits for a callback
/// that is running to finish; the callback lets go of its own wait with `release_from_callback`.
pub(crate) struct ProcessWait {
    wait: HANDLE,
    // Kept open for as long as the wait is registered on it.
    process: OwnedHandle,
    on_end: *mut OnEnd,
}

// SAFETY: the wait handle and the process handle are kernel handles any thread may use; `on_end`
// is `Send + Sync` and is freed by exactly one thread, after its wait is unregistered.
unsafe impl Send for ProcessWait {}

impl ProcessWait {
    /// Registers `on_end` to run once, on a thread of the pool, when the process ends — at once
    /// when it has already ended.
    pub(crate) fn start(process: OwnedHandle, on_end: OnEnd) -> Option<Self> {
        let on_end = Box::into_raw(Box::new(on_end));
        let mut wait: HANDLE = std::ptr::null_mut();
        // SAFETY: `wait` is a live `HANDLE` to write to; the process handle is open and stays open
        // in the returned value; `on_end` stays allocated until the wait is unregistered, which
        // `Drop` and `release_from_callback` do before freeing it.
        let registered = unsafe {
            RegisterWaitForSingleObject(
                &raw mut wait,
                process.as_raw_handle(),
                Some(ended),
                on_end.cast_const().cast(),
                INFINITE,
                WT_EXECUTEONLYONCE,
            )
        };
        if registered == 0 {
            // SAFETY: nothing was registered, so nothing else holds the pointer.
            drop(unsafe { Box::from_raw(on_end) });
            return None;
        }
        Some(Self {
            wait,
            process,
            on_end,
        })
    }

    /// Lets go of the wait from inside its own callback, where waiting for the callback to finish
    /// would wait forever: the wait is unregistered without waiting and the callback's closure is
    /// freed, which the callback no longer touches once this is called.
    fn release_from_callback(self) {
        let this = ManuallyDrop::new(self);
        // SAFETY: the wait is registered. Without a completion event the call returns at once;
        // that it reports the running callback as pending is expected.
        unsafe { UnregisterWaitEx(this.wait, std::ptr::null_mut()) };
        // SAFETY: the wait will not call the closure again, and the running call has returned
        // from it; this is the only owner of the pointer.
        drop(unsafe { Box::from_raw(this.on_end) });
        // SAFETY: the process handle is moved out once; `this` is never used again.
        drop(unsafe { std::ptr::read(&raw const this.process) });
    }
}

impl Drop for ProcessWait {
    fn drop(&mut self) {
        // SAFETY: the wait is registered; `INVALID_HANDLE_VALUE` makes the call return only once
        // a callback that is running has returned, so the closure is no longer in use.
        unsafe { UnregisterWaitEx(self.wait, INVALID_HANDLE_VALUE) };
        // SAFETY: nothing runs the closure any more; this is the only owner of the pointer.
        drop(unsafe { Box::from_raw(self.on_end) });
    }
}

/// The pool's callback. It may not unwind: a panic out of it would end the process.
unsafe extern "system" fn ended(context: *mut c_void, _timed_out: bool) {
    // SAFETY: `context` is the `OnEnd` `start` registered, alive until its wait is let go of,
    // which happens below at the earliest.
    let on_end = unsafe { &*context.cast_const().cast::<OnEnd>() };
    let own = std::panic::catch_unwind(std::panic::AssertUnwindSafe(on_end))
        .ok()
        .flatten();
    match own {
        // Only this callback's own wait is let go of without waiting; any other is dropped,
        // which waits for its callback as everywhere else.
        Some(own) if own.on_end.cast::<c_void>() == context => own.release_from_callback(),
        other => drop(other),
    }
}

#[cfg(test)]
mod tests {
    use super::{Opened, refusal};

    /// 87 is a number without a process; 5, a process that will not open, and any other answer
    /// are not ends.
    #[test]
    fn only_a_missing_process_is_gone() {
        assert!(matches!(refusal(87), Opened::Gone));
        for error in [5, 6, 1314] {
            assert!(matches!(refusal(error), Opened::Refused), "{error}");
        }
    }
}
