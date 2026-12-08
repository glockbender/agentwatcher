// The C interface of native/core-ffi, written by hand: it must match native/core-ffi/src/lib.rs.
#ifndef AGENT_WATCH_CORE_FFI_H
#define AGENT_WATCH_CORE_FFI_H

#include <stddef.h>
#include <stdint.h>

// A buffer Rust allocated. Release it with aw_bytes_free, once.
typedef struct AWBytes {
    uint8_t *ptr;
    size_t len;
    size_t cap;
} AWBytes;

#define AW_OK 0
#define AW_NOT_A_REQUEST 1
#define AW_PANIC 2
#define AW_BAD_ARGUMENT 3

// Reads a hook request as the app reads one and writes it back as the core writes one. `out` is
// written only when the result is AW_OK.
int32_t aw_request_normalize(const uint8_t *message, size_t len, AWBytes *out);

// Reads a hook request as the app reads one off its socket and writes, as JSON, the event it
// reports or why it reports none: {"event": {...}} or {"refused": {"kind": ...}}. `out` is
// written only when the result is AW_OK.
int32_t aw_request_to_event(const uint8_t *message, size_t len, AWBytes *out);

// The same answer for the request's payload taken as it stands: no schema check, no redaction,
// no sanitising. For the tests that pin the normalizer down.
int32_t aw_payload_to_event(const uint8_t *message, size_t len, AWBytes *out);

// Answers one JSON question that needs no state, such as the block a session is in, with
// {"result": ...}. `out` is written only when the result is AW_OK.
int32_t aw_core_call(const uint8_t *message, size_t len, AWBytes *out);

// Answers one JSON question about `bytes` the caller read, such as a transcript's tail, with
// {"result": ...}. The bytes need not be text. `out` is written only when the result is AW_OK.
int32_t aw_core_read(const uint8_t *message, size_t len, const uint8_t *bytes, size_t bytes_len, AWBytes *out);

void aw_bytes_free(AWBytes bytes);

// A session engine the caller holds between calls; opaque.
typedef struct AWEngine AWEngine;

// A new, empty session engine, or NULL when it could not be made. Release it with
// aw_engine_free.
AWEngine *aw_engine_new(void);

// Runs one JSON command on the engine and writes the JSON answer. A command that cannot be read,
// or that panics, leaves the engine as it was. One thread at a time. `out` is written only when
// the result is AW_OK.
int32_t aw_engine_call(AWEngine *engine, const uint8_t *message, size_t len, AWBytes *out);

void aw_engine_free(AWEngine *engine);

#endif
