//! Process-wide allocator trim registry so library crates can ask the binary's
//! allocator (e.g. mimalloc in `pled` / `pled-daemon`) to release freed pages
//! without linking against that allocator directly.

use std::sync::atomic::{AtomicPtr, Ordering};

static ALLOCATOR_TRIM: AtomicPtr<()> = AtomicPtr::new(std::ptr::null_mut());

/// Register the global allocator's page-purge callback (e.g. `mi_collect(true)`).
pub fn register_allocator_trim(hook: fn()) {
    ALLOCATOR_TRIM.store(hook as *mut (), Ordering::Release);
}

/// Ask both the registered Rust allocator hook (if any) and glibc's malloc
/// arenas (used by `dlopen`/Mesa/Vulkan/fontconfig on Linux GNU) to return
/// freed pages to the OS.
pub fn release_freed_memory() {
    let ptr = ALLOCATOR_TRIM.load(Ordering::Acquire);
    if !ptr.is_null() {
        // SAFETY: `ALLOCATOR_TRIM` is only written by `register_allocator_trim`
        // with a non-null `fn()` pointer coerced to `*mut ()`.
        let hook: fn() = unsafe { std::mem::transmute(ptr) };
        hook();
    }
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    // SAFETY: `malloc_trim(0)` is thread-safe and only releases unused pages.
    unsafe {
        libc::malloc_trim(0);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    static CALLS: AtomicUsize = AtomicUsize::new(0);

    fn test_hook() {
        CALLS.fetch_add(1, Ordering::Relaxed);
    }

    #[test]
    fn release_works_before_and_after_registration() {
        let prev = ALLOCATOR_TRIM.swap(std::ptr::null_mut(), Ordering::AcqRel);
        CALLS.store(0, Ordering::Relaxed);

        release_freed_memory();
        assert_eq!(CALLS.load(Ordering::Relaxed), 0);

        register_allocator_trim(test_hook);
        release_freed_memory();
        assert_eq!(CALLS.load(Ordering::Relaxed), 1);

        ALLOCATOR_TRIM.store(prev, Ordering::Release);
    }
}
