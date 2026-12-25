//! Raw C-ABI WebAssembly bindings for `pled-harness-remote-proto`.
//!
//! No `wasm-bindgen`, no `pled-harness-workspace-hack`. Strings and binary buffers pass through
//! linear memory via [`pled_alloc`] and [`pled_free`]; outputs and error strings are read from
//! [`pled_result_ptr`]/[`pled_result_len`] and [`pled_last_error_ptr`]/[`pled_last_error_len`].
//!
//! On `wasm32-unknown-unknown`, build with `RUSTFLAGS='--cfg getrandom_backend="custom"'` and
//! provide the imported `env.pled_getrandom(ptr, len) -> i32` function backed by
//! `crypto.getRandomValues`.

pub mod handles;
pub mod ops;
mod runtime;

use std::panic::catch_unwind;

use ops::{PairSession, ResumeSession};
use pled_harness_remote_proto::PROTOCOL_VERSION;
use runtime::{
    clear_buffers, guard_code, guard_handle, guard_status, read_slice, read_utf8, set_result,
    with_state,
};

/// Hard ceiling on single guest allocations initiated by the host via [`pled_alloc`].
const MAX_ALLOC_BYTES: usize = 16 * 1024 * 1024;

#[cfg(all(target_arch = "wasm32", getrandom_backend = "custom"))]
#[link(wasm_import_module = "env")]
unsafe extern "C" {
    fn pled_getrandom(ptr: *mut u8, len: usize) -> i32;
}

/// Custom `getrandom` v0.4 backend symbol required on `wasm32-unknown-unknown` when compiled
/// with `RUSTFLAGS='--cfg getrandom_backend="custom"'`.
#[cfg(all(target_arch = "wasm32", getrandom_backend = "custom"))]
#[unsafe(no_mangle)]
pub extern "Rust" fn __getrandom_v03_custom(
    dest: *mut u8,
    len: usize,
) -> Result<(), getrandom::Error> {
    if len == 0 {
        return Ok(());
    }
    if dest.is_null() {
        return Err(getrandom::Error::UNEXPECTED);
    }
    // SAFETY: `getrandom` passes a writable buffer of `len` bytes.
    let rc = unsafe { pled_getrandom(dest, len) };
    if rc == 0 {
        Ok(())
    } else {
        Err(getrandom::Error::UNEXPECTED)
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn pled_protocol_version() -> u32 {
    PROTOCOL_VERSION
}

#[unsafe(no_mangle)]
pub extern "C" fn pled_alloc(len: usize) -> *mut u8 {
    if len == 0 || len > MAX_ALLOC_BYTES {
        return std::ptr::null_mut();
    }
    let mut buf = vec![0u8; len].into_boxed_slice();
    let ptr = buf.as_mut_ptr();
    std::mem::forget(buf);
    ptr
}

/// # Safety
/// `ptr` and `len` must come from a matching [`pled_alloc`] call that has not yet been freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pled_free(ptr: *mut u8, len: usize) {
    if ptr.is_null() || len == 0 || len > MAX_ALLOC_BYTES {
        return;
    }
    // SAFETY: Caller supplies the exact pointer and length returned by `pled_alloc`.
    unsafe {
        let _ = Box::from_raw(std::ptr::slice_from_raw_parts_mut(ptr, len));
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn pled_result_ptr() -> *const u8 {
    with_state(|state| state.result.as_ptr())
}

#[unsafe(no_mangle)]
pub extern "C" fn pled_result_len() -> usize {
    with_state(|state| state.result.len())
}

#[unsafe(no_mangle)]
pub extern "C" fn pled_last_error_ptr() -> *const u8 {
    with_state(|state| state.last_error.as_ptr())
}

#[unsafe(no_mangle)]
pub extern "C" fn pled_last_error_len() -> usize {
    with_state(|state| state.last_error.len())
}

/// # Safety
/// `ptr` must be valid for reads of `len` bytes when `len > 0`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pled_validate_relay_url(ptr: *const u8, len: usize) -> i32 {
    guard_status(|| {
        // SAFETY: Forwarded precondition.
        let url = unsafe { read_utf8(ptr, len)? };
        ops::check_relay_url(url)?;
        clear_buffers();
        Ok(())
    })
}

/// # Safety
/// `ptr` must be valid for reads of `len` bytes when `len > 0`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pled_validate_remote_url(ptr: *const u8, len: usize) -> i32 {
    guard_status(|| {
        // SAFETY: Forwarded precondition.
        let url = unsafe { read_utf8(ptr, len)? };
        ops::check_remote_url(url)?;
        clear_buffers();
        Ok(())
    })
}

/// # Safety
/// `ptr` must be valid for reads of `len` bytes when `len > 0`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pled_parse_pairing_code(ptr: *const u8, len: usize) -> i32 {
    guard_status(|| {
        // SAFETY: Forwarded precondition.
        let code = unsafe { read_utf8(ptr, len)? };
        let parsed = ops::parse_pairing_code(code)?;
        let json = serde_json::to_vec(&parsed).map_err(|err| err.to_string())?;
        set_result(json);
        Ok(())
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn pled_generate_keypair() -> i32 {
    guard_status(|| {
        let pair = ops::generate_device_keypair()?;
        let json = serde_json::to_vec(&pair).map_err(|err| err.to_string())?;
        set_result(json);
        Ok(())
    })
}

/// # Safety
/// All pointer/length pairs must be valid for reads when their length is non-zero.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pled_pair_new(
    priv_ptr: *const u8,
    priv_len: usize,
    name_ptr: *const u8,
    name_len: usize,
    code_ptr: *const u8,
    code_len: usize,
    now_unix_secs: i64,
) -> u32 {
    guard_handle(|| {
        // SAFETY: Forwarded preconditions.
        let priv_hex = unsafe { read_utf8(priv_ptr, priv_len)? };
        // SAFETY: Forwarded preconditions.
        let name = unsafe { read_utf8(name_ptr, name_len)? };
        // SAFETY: Forwarded preconditions.
        let code = unsafe { read_utf8(code_ptr, code_len)? };
        let session = PairSession::new(priv_hex, name, code, now_unix_secs)?;
        with_state(|state| {
            state.last_error.clear();
            state
                .pairs
                .insert(session)
                .ok_or_else(|| "too many active pair sessions".to_string())
        })
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn pled_pair_first_msg(handle: u32) -> i32 {
    guard_status(|| {
        let msg = with_state(|state| {
            state
                .pairs
                .get_mut(handle)
                .map(|session| session.first_message().to_vec())
                .ok_or_else(|| "invalid pair session handle".to_string())
        })?;
        set_result(msg);
        Ok(())
    })
}

/// # Safety
/// `reply_ptr` must be valid for reads of `reply_len` bytes when `reply_len > 0`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pled_pair_handle_reply(
    handle: u32,
    reply_ptr: *const u8,
    reply_len: usize,
    now_ms: u64,
) -> u32 {
    guard_handle(|| {
        // SAFETY: Forwarded precondition.
        let reply = unsafe { read_slice(reply_ptr, reply_len)? };
        let session = with_state(|state| {
            state
                .pairs
                .remove(handle)
                .ok_or_else(|| "invalid pair session handle".to_string())
        })?;
        let (msg3, transport) = session.handle_host_reply(reply, now_ms)?;
        with_state(|state| {
            let transport_handle = state
                .transports
                .insert(transport)
                .ok_or_else(|| "too many active transports".to_string())?;
            state.last_error.clear();
            state.result = msg3;
            Ok(transport_handle)
        })
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn pled_pair_free(handle: u32) {
    let _ = catch_unwind(|| {
        with_state(|state| {
            let _ = state.pairs.remove(handle);
        });
    });
}

/// # Safety
/// All pointer/length pairs must be valid for reads when their length is non-zero.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pled_resume_new(
    priv_ptr: *const u8,
    priv_len: usize,
    host_pub_ptr: *const u8,
    host_pub_len: usize,
    room_ptr: *const u8,
    room_len: usize,
) -> u32 {
    guard_handle(|| {
        // SAFETY: Forwarded preconditions.
        let priv_hex = unsafe { read_utf8(priv_ptr, priv_len)? };
        // SAFETY: Forwarded preconditions.
        let host_pub_hex = unsafe { read_utf8(host_pub_ptr, host_pub_len)? };
        // SAFETY: Forwarded preconditions.
        let room_hex = unsafe { read_utf8(room_ptr, room_len)? };
        let session = ResumeSession::new(priv_hex, host_pub_hex, room_hex)?;
        with_state(|state| {
            state.last_error.clear();
            state
                .resumes
                .insert(session)
                .ok_or_else(|| "too many active resume sessions".to_string())
        })
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn pled_resume_first_msg(handle: u32) -> i32 {
    guard_status(|| {
        let msg = with_state(|state| {
            state
                .resumes
                .get_mut(handle)
                .map(|session| session.first_message().to_vec())
                .ok_or_else(|| "invalid resume session handle".to_string())
        })?;
        set_result(msg);
        Ok(())
    })
}

/// # Safety
/// `reply_ptr` must be valid for reads of `reply_len` bytes when `reply_len > 0`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pled_resume_handle_reply(
    handle: u32,
    reply_ptr: *const u8,
    reply_len: usize,
    now_ms: u64,
) -> u32 {
    guard_handle(|| {
        // SAFETY: Forwarded precondition.
        let reply = unsafe { read_slice(reply_ptr, reply_len)? };
        let session = with_state(|state| {
            state
                .resumes
                .remove(handle)
                .ok_or_else(|| "invalid resume session handle".to_string())
        })?;
        let (ready, transport) = session.handle_host_reply(reply, now_ms)?;
        with_state(|state| {
            let transport_handle = state
                .transports
                .insert(transport)
                .ok_or_else(|| "too many active transports".to_string())?;
            state.last_error.clear();
            state.result = ready;
            Ok(transport_handle)
        })
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn pled_resume_free(handle: u32) {
    let _ = catch_unwind(|| {
        with_state(|state| {
            let _ = state.resumes.remove(handle);
        });
    });
}

/// # Safety
/// `data_ptr` must be valid for reads of `data_len` bytes when `data_len > 0`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pled_transport_encrypt(
    handle: u32,
    data_ptr: *const u8,
    data_len: usize,
    now_ms: u64,
) -> i32 {
    guard_status(|| {
        // SAFETY: Forwarded precondition.
        let data = unsafe { read_slice(data_ptr, data_len)? };
        let packed = with_state(|state| {
            state
                .transports
                .get_mut(handle)
                .ok_or_else(|| "invalid transport handle".to_string())?
                .encrypt_stream_packed(data, now_ms)
        })?;
        set_result(packed);
        Ok(())
    })
}

/// # Safety
/// `frame_ptr` must be valid for reads of `frame_len` bytes when `frame_len > 0`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pled_transport_decrypt(
    handle: u32,
    frame_ptr: *const u8,
    frame_len: usize,
) -> i32 {
    guard_status(|| {
        // SAFETY: Forwarded precondition.
        let frame = unsafe { read_slice(frame_ptr, frame_len)? };
        let tagged = with_state(|state| {
            state
                .transports
                .get_mut(handle)
                .ok_or_else(|| "invalid transport handle".to_string())?
                .decrypt_frame_tagged(frame)
        })?;
        set_result(tagged);
        Ok(())
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn pled_transport_maybe_rekey(handle: u32, now_ms: u64) -> i32 {
    guard_code(|| {
        let frame = with_state(|state| {
            state
                .transports
                .get_mut(handle)
                .ok_or_else(|| "invalid transport handle".to_string())?
                .maybe_rekey(now_ms)
        })?;
        match frame {
            Some(bytes) => {
                set_result(bytes);
                Ok(1)
            }
            None => {
                clear_buffers();
                Ok(0)
            }
        }
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn pled_transport_free(handle: u32) {
    let _ = catch_unwind(|| {
        with_state(|state| {
            let _ = state.transports.remove(handle);
        });
    });
}
