//! Shared runtime state, FFI panic guards, and bounded linear-memory readers.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::slice;
use std::sync::Mutex;

use crate::handles::HandleSlab;
use crate::ops::{PairSession, ResumeSession, WasmTransport};

pub struct RuntimeState {
    pub result: Vec<u8>,
    pub last_error: Vec<u8>,
    pub pairs: HandleSlab<PairSession>,
    pub resumes: HandleSlab<ResumeSession>,
    pub transports: HandleSlab<WasmTransport>,
}

impl RuntimeState {
    pub const fn new() -> Self {
        Self {
            result: Vec::new(),
            last_error: Vec::new(),
            pairs: HandleSlab::new(),
            resumes: HandleSlab::new(),
            transports: HandleSlab::new(),
        }
    }
}

static STATE: Mutex<RuntimeState> = Mutex::new(RuntimeState::new());

pub fn with_state<R>(f: impl FnOnce(&mut RuntimeState) -> R) -> R {
    let mut guard = STATE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    f(&mut guard)
}

pub fn set_result(bytes: Vec<u8>) {
    with_state(|state| {
        state.last_error.clear();
        state.result = bytes;
    });
}

pub fn set_error(message: impl Into<String>) {
    let msg = message.into();
    with_state(|state| {
        state.result.clear();
        state.last_error = msg.into_bytes();
    });
}

pub fn clear_buffers() {
    with_state(|state| {
        state.result.clear();
        state.last_error.clear();
    });
}

/// # Safety
/// Caller must guarantee `ptr` is valid for reads of `len` bytes when `len > 0`.
pub unsafe fn read_slice<'a>(ptr: *const u8, len: usize) -> Result<&'a [u8], String> {
    if len == 0 {
        return Ok(&[]);
    }
    if ptr.is_null() {
        return Err("null pointer with non-zero length".to_string());
    }
    // SAFETY: Checked non-null and caller guarantees allocation covers `len` bytes.
    Ok(unsafe { slice::from_raw_parts(ptr, len) })
}

/// # Safety
/// Caller must guarantee `ptr` is valid for reads of `len` bytes when `len > 0`.
pub unsafe fn read_utf8<'a>(ptr: *const u8, len: usize) -> Result<&'a str, String> {
    // SAFETY: Forwarded precondition.
    let bytes = unsafe { read_slice(ptr, len)? };
    std::str::from_utf8(bytes).map_err(|_| "input is not valid UTF-8".to_string())
}

pub fn guard_status(f: impl FnOnce() -> Result<(), String>) -> i32 {
    match catch_unwind(AssertUnwindSafe(f)) {
        Ok(Ok(())) => 0,
        Ok(Err(err)) => {
            set_error(err);
            -1
        }
        Err(_) => {
            set_error("unexpected panic inside wasm module");
            -1
        }
    }
}

pub fn guard_code(f: impl FnOnce() -> Result<i32, String>) -> i32 {
    match catch_unwind(AssertUnwindSafe(f)) {
        Ok(Ok(code)) => code,
        Ok(Err(err)) => {
            set_error(err);
            -1
        }
        Err(_) => {
            set_error("unexpected panic inside wasm module");
            -1
        }
    }
}

pub fn guard_handle(f: impl FnOnce() -> Result<u32, String>) -> u32 {
    match catch_unwind(AssertUnwindSafe(f)) {
        Ok(Ok(handle)) => handle,
        Ok(Err(err)) => {
            set_error(err);
            0
        }
        Err(_) => {
            set_error("unexpected panic inside wasm module");
            0
        }
    }
}
