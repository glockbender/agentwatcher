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

void aw_bytes_free(AWBytes bytes);

#endif
