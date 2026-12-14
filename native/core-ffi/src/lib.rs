//! The C interface the Swift app calls `agent-watch-core` through.
//!
//! The core forbids `unsafe` (ADR-0030), and a C interface cannot be written without it, so every
//! `unsafe` of the bridge lives here. Bytes cross in both directions: the caller lends its input
//! for the length of a call, and a result is a buffer Rust allocated, which only
//! `aw_bytes_free` may release.

#![cfg_attr(not(test), deny(clippy::undocumented_unsafe_blocks))]

use std::panic::{AssertUnwindSafe, catch_unwind};

use agent_watch_core::engine_bridge::{self, EngineBridge};
use agent_watch_core::wire::HookIngressRequest;

mod event;

/// A buffer Rust allocated and hands to the caller. Release it with `aw_bytes_free`, once.
#[repr(C)]
pub struct AWBytes {
    pub ptr: *mut u8,
    pub len: usize,
    pub cap: usize,
}

pub const AW_OK: i32 = 0;
/// The core read the call and answered nothing: bytes that are not a request, or an argument it
/// does not read. Every refusal of every entry point, not only of a request.
pub const AW_REFUSED: i32 = 1;
/// A panic is caught here rather than left to abort the process; the caller treats it like any
/// other failure, so monitoring stays fail-open.
pub const AW_PANIC: i32 = 2;
pub const AW_BAD_ARGUMENT: i32 = 3;

/// Reads a hook request the way the app reads one from its socket, and writes it back as the
/// core writes a request: its JSON, then a line feed.
///
/// # Safety
///
/// `message` points at `len` readable bytes, or is null with `len` zero. `out` points at
/// writable memory for one `AWBytes`; it is written only when the result is `AW_OK`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn aw_request_normalize(
    message: *const u8,
    len: usize,
    out: *mut AWBytes,
) -> i32 {
    // SAFETY: the caller's promise is this function's own.
    unsafe {
        answer(message, len, out, |input| {
            HookIngressRequest::from_message(input)
                .ok()
                .and_then(|request| request.to_message().ok())
        })
    }
}

/// Reads a hook request as the app reads one off its socket — the schema version checked, the
/// payload redacted again, the text beside it sanitised — and writes the event it reports, or
/// why it reports none, as JSON (`event::answer`).
///
/// # Safety
///
/// As for `aw_request_normalize`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn aw_request_to_event(
    message: *const u8,
    len: usize,
    out: *mut AWBytes,
) -> i32 {
    // SAFETY: as above.
    unsafe { answer(message, len, out, event::from_request) }
}

/// Reads a hook request and writes the event its payload reports, taken as it stands: no
/// schema check, no redaction, no sanitising. What the normalizer alone makes of a payload, for
/// the Swift tests that pin it down.
///
/// # Safety
///
/// As for `aw_request_normalize`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn aw_payload_to_event(
    message: *const u8,
    len: usize,
    out: *mut AWBytes,
) -> i32 {
    // SAFETY: as above.
    unsafe { answer(message, len, out, event::from_payload) }
}

/// Answers one question that needs no state: a rule of the core asked through JSON
/// (`engine_bridge::query`), such as the block a session is in.
///
/// # Safety
///
/// As for `aw_request_normalize`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn aw_core_call(message: *const u8, len: usize, out: *mut AWBytes) -> i32 {
    // SAFETY: as above.
    unsafe { answer(message, len, out, engine_bridge::query) }
}

/// Answers one question about bytes the caller read, such as the tail of a transcript
/// (`engine_bridge::query_about`). The bytes travel beside the question, as they lie in the
/// file: they need not be text, nor end on a whole character.
///
/// # Safety
///
/// `message` and `out` as for `aw_request_normalize`. `bytes` points at `bytes_len` readable
/// bytes, or is null with `bytes_len` zero.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn aw_core_read(
    message: *const u8,
    len: usize,
    bytes: *const u8,
    bytes_len: usize,
    out: *mut AWBytes,
) -> i32 {
    if bytes.is_null() && bytes_len != 0 {
        return AW_BAD_ARGUMENT;
    }
    let bytes: &[u8] = if bytes_len == 0 {
        &[]
    } else {
        // SAFETY: the caller promises `bytes_len` readable bytes at `bytes` for this call.
        unsafe { std::slice::from_raw_parts(bytes, bytes_len) }
    };
    // SAFETY: as for `aw_request_normalize`.
    unsafe {
        answer(message, len, out, |question| {
            engine_bridge::query_about(question, bytes)
        })
    }
}

/// A session engine the caller holds between calls (`engine_bridge`). Create it with
/// `aw_engine_new`, drive it with `aw_engine_call`, release it with `aw_engine_free`.
pub struct AWEngine(EngineBridge);

/// A new, empty session engine, or null when it could not be made.
#[unsafe(no_mangle)]
pub extern "C" fn aw_engine_new() -> *mut AWEngine {
    catch_unwind(|| Box::into_raw(Box::new(AWEngine(EngineBridge::new()))))
        .unwrap_or(std::ptr::null_mut())
}

/// Runs one command on the engine and writes its answer (`engine_bridge`). A command that
/// cannot be read, or that panics, leaves the engine as it was.
///
/// # Safety
///
/// `engine` came from `aw_engine_new`, has not been released, and is used by one thread at a
/// time. `message` and `out` as for `aw_request_normalize`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn aw_engine_call(
    engine: *mut AWEngine,
    message: *const u8,
    len: usize,
    out: *mut AWBytes,
) -> i32 {
    // SAFETY: the caller promises the engine is live and not used elsewhere during the call.
    let Some(engine) = (unsafe { engine.as_mut() }) else {
        return AW_BAD_ARGUMENT;
    };
    // SAFETY: as for `aw_request_normalize`.
    unsafe { answer(message, len, out, |input| engine.0.call(input)) }
}

/// Releases an engine. A null engine is ignored.
///
/// # Safety
///
/// `engine` came from `aw_engine_new` and has not been released before.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn aw_engine_free(engine: *mut AWEngine) {
    if !engine.is_null() {
        // SAFETY: the engine is a box this library leaked.
        drop(unsafe { Box::from_raw(engine) });
    }
}

/// Checks the arguments of one call, runs its work under `guarded`, and hands the bytes out.
///
/// # Safety
///
/// `message` points at `len` readable bytes, or is null with `len` zero. `out` points at
/// writable memory for one `AWBytes`; it is written only when the result is `AW_OK`.
unsafe fn answer(
    message: *const u8,
    len: usize,
    out: *mut AWBytes,
    work: impl FnOnce(&[u8]) -> Option<Vec<u8>>,
) -> i32 {
    if out.is_null() || (message.is_null() && len != 0) {
        return AW_BAD_ARGUMENT;
    }
    let input: &[u8] = if len == 0 {
        &[]
    } else {
        // SAFETY: the caller promises `len` readable bytes at `message` for this call.
        unsafe { std::slice::from_raw_parts(message, len) }
    };
    match guarded(|| work(input)) {
        Ok(bytes) => {
            let mut bytes = std::mem::ManuallyDrop::new(bytes);
            // SAFETY: the caller promises `out` is writable.
            unsafe {
                out.write(AWBytes {
                    ptr: bytes.as_mut_ptr(),
                    len: bytes.len(),
                    cap: bytes.capacity(),
                });
            }
            AW_OK
        }
        Err(status) => status,
    }
}

/// Runs the work of one call and turns its outcome into the status the caller reads. A panic
/// escaping an `extern "C"` function aborts the whole process, the app included (measured on
/// macOS 27.2 with Rust 1.98.1), so every exported function that runs core work goes through
/// here (ADR-0032); `aw_engine_new` catches its own, and the two that only free memory run none.
fn guarded(work: impl FnOnce() -> Option<Vec<u8>>) -> Result<Vec<u8>, i32> {
    match catch_unwind(AssertUnwindSafe(work)) {
        Ok(Some(bytes)) => Ok(bytes),
        Ok(None) => Err(AW_REFUSED),
        Err(_) => Err(AW_PANIC),
    }
}

/// Releases a buffer this library handed out. A null buffer is ignored.
///
/// # Safety
///
/// `bytes` came from this library and has not been released before.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn aw_bytes_free(bytes: AWBytes) {
    if !bytes.ptr.is_null() {
        // SAFETY: the buffer is a `Vec<u8>` this library leaked, with these parts.
        drop(unsafe { Vec::from_raw_parts(bytes.ptr, bytes.len, bytes.cap) });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn normalize(message: &[u8]) -> (i32, Vec<u8>) {
        let mut out = AWBytes {
            ptr: std::ptr::null_mut(),
            len: 0,
            cap: 0,
        };
        let status = unsafe { aw_request_normalize(message.as_ptr(), message.len(), &raw mut out) };
        let bytes = if status == AW_OK {
            let copy = unsafe { std::slice::from_raw_parts(out.ptr, out.len) }.to_vec();
            unsafe { aw_bytes_free(out) };
            copy
        } else {
            Vec::new()
        };
        (status, bytes)
    }

    #[test]
    fn a_request_comes_back_as_the_core_writes_it() {
        let message =
            br#"{"schemaVersion":1,"source":"codex","declaredEvent":"Stop","payload":{}}"#;
        let (status, bytes) = normalize(message);
        assert_eq!(status, AW_OK);
        assert_eq!(bytes.last(), Some(&b'\n'));
        assert_eq!(
            HookIngressRequest::from_message(&bytes).unwrap(),
            HookIngressRequest::from_message(message).unwrap()
        );
    }

    #[test]
    fn what_is_not_a_request_says_so() {
        assert_eq!(normalize(b"{").0, AW_REFUSED);
        assert_eq!(normalize(b"").0, AW_REFUSED);
    }

    #[test]
    fn a_panic_comes_back_as_a_status() {
        assert_eq!(guarded(|| panic!("the core broke")), Err(AW_PANIC));
    }

    #[test]
    fn a_null_argument_is_refused() {
        let mut out = AWBytes {
            ptr: std::ptr::null_mut(),
            len: 0,
            cap: 0,
        };
        assert_eq!(
            unsafe { aw_request_normalize(std::ptr::null(), 1, &raw mut out) },
            AW_BAD_ARGUMENT
        );
        assert_eq!(
            unsafe { aw_request_normalize(b"{}".as_ptr(), 2, std::ptr::null_mut()) },
            AW_BAD_ARGUMENT
        );
    }

    #[test]
    fn an_engine_answers_until_it_is_released() {
        let engine = aw_engine_new();
        assert!(!engine.is_null());
        let command = br#"{"op":"wasDismissed","id":"claude:s"}"#;
        let mut out = AWBytes {
            ptr: std::ptr::null_mut(),
            len: 0,
            cap: 0,
        };
        let status =
            unsafe { aw_engine_call(engine, command.as_ptr(), command.len(), &raw mut out) };
        assert_eq!(status, AW_OK);
        let answer = unsafe { std::slice::from_raw_parts(out.ptr, out.len) }.to_vec();
        unsafe { aw_bytes_free(out) };
        assert!(
            String::from_utf8(answer)
                .unwrap()
                .contains(r#""result":false"#)
        );
        let unread = b"{";
        let mut untouched = AWBytes {
            ptr: std::ptr::null_mut(),
            len: 0,
            cap: 0,
        };
        assert_eq!(
            unsafe { aw_engine_call(engine, unread.as_ptr(), unread.len(), &raw mut untouched) },
            AW_REFUSED
        );
        assert!(untouched.ptr.is_null(), "written only on AW_OK");
        unsafe { aw_engine_free(engine) };
    }

    #[test]
    fn a_rule_answers_without_an_engine() {
        let question = br#"{"op":"holdingPlaces","shownIDs":[],"ordered":[]}"#;
        let mut out = AWBytes {
            ptr: std::ptr::null_mut(),
            len: 0,
            cap: 0,
        };
        assert_eq!(
            unsafe { aw_core_call(question.as_ptr(), question.len(), &raw mut out) },
            AW_OK
        );
        let answer = unsafe { std::slice::from_raw_parts(out.ptr, out.len) }.to_vec();
        unsafe { aw_bytes_free(out) };
        assert_eq!(String::from_utf8(answer).unwrap(), r#"{"result":[]}"#);
        let unread = b"{";
        let mut untouched = AWBytes {
            ptr: std::ptr::null_mut(),
            len: 0,
            cap: 0,
        };
        assert_eq!(
            unsafe { aw_core_call(unread.as_ptr(), unread.len(), &raw mut untouched) },
            AW_REFUSED
        );
        assert!(untouched.ptr.is_null(), "written only on AW_OK");
    }

    #[test]
    fn a_reading_takes_its_bytes_beside_the_question() {
        let question = br#"{"op":"readOpening","source":"codex"}"#;
        let opening = b"{\"type\":\"session_meta\",\"payload\":{\"git\":{\"branch\":\"main\"}}}\n";
        let mut out = AWBytes {
            ptr: std::ptr::null_mut(),
            len: 0,
            cap: 0,
        };
        let status = unsafe {
            aw_core_read(
                question.as_ptr(),
                question.len(),
                opening.as_ptr(),
                opening.len(),
                &raw mut out,
            )
        };
        assert_eq!(status, AW_OK);
        let answer = unsafe { std::slice::from_raw_parts(out.ptr, out.len) }.to_vec();
        unsafe { aw_bytes_free(out) };
        assert!(
            String::from_utf8(answer)
                .unwrap()
                .contains(r#""gitBranch":"main""#)
        );
        let mut untouched = AWBytes {
            ptr: std::ptr::null_mut(),
            len: 0,
            cap: 0,
        };
        assert_eq!(
            unsafe {
                aw_core_read(
                    question.as_ptr(),
                    question.len(),
                    std::ptr::null(),
                    1,
                    &raw mut untouched,
                )
            },
            AW_BAD_ARGUMENT
        );
        assert!(untouched.ptr.is_null(), "written only on AW_OK");
    }

    #[test]
    fn a_null_engine_is_refused() {
        let mut out = AWBytes {
            ptr: std::ptr::null_mut(),
            len: 0,
            cap: 0,
        };
        assert_eq!(
            unsafe { aw_engine_call(std::ptr::null_mut(), std::ptr::null(), 0, &raw mut out) },
            AW_BAD_ARGUMENT
        );
        unsafe { aw_engine_free(std::ptr::null_mut()) };
    }
}
