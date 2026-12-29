//! Global allocator tuning (`mimalloc` v3) and trim-hook registration.

#[cfg(feature = "mimalloc")]
const MI_OPTION_ARENA_EAGER_COMMIT: libmimalloc_sys::mi_option_t = 4;
#[cfg(feature = "mimalloc")]
const MI_OPTION_PURGE_DELAY: libmimalloc_sys::mi_option_t = 15;

#[cfg(feature = "mimalloc")]
fn collect_mimalloc() {
    // SAFETY: `mi_collect(true)` forces collection/purge of freed pages and is
    // safe to call concurrently from any thread.
    unsafe {
        libmimalloc_sys::mi_collect(true);
    }
}

/// Configure mimalloc v3 to purge freed pages promptly instead of retaining
/// peak arenas, and register its trim hook with `pled-harness-sys`.
///
/// Must run at the very start of `main()`, before threads or runtimes spawn.
/// Explicit `MIMALLOC_*` environment variables take precedence.
pub fn init() {
    #[cfg(feature = "mimalloc")]
    {
        // Guard against option-index drift between mimalloc v2 and v3.
        debug_assert_eq!(libmimalloc_sys::_mi_option_last, 47);

        // mimalloc's C constructor runs before Rust `main()`, so use
        // `mi_option_set` (not `mi_option_set_default`) while preserving
        // explicit environment variable overrides.
        if std::env::var_os("MIMALLOC_PURGE_DELAY").is_none() {
            // SAFETY: valid v3 option index; called single-threaded at startup.
            unsafe {
                libmimalloc_sys::mi_option_set(MI_OPTION_PURGE_DELAY, 0);
            }
        }
        if std::env::var_os("MIMALLOC_ARENA_EAGER_COMMIT").is_none() {
            // SAFETY: valid v3 option index; called single-threaded at startup.
            unsafe {
                libmimalloc_sys::mi_option_set(MI_OPTION_ARENA_EAGER_COMMIT, 0);
            }
        }
        pled_harness_sys::memory::register_allocator_trim(collect_mimalloc);
    }
}

#[cfg(all(test, feature = "mimalloc"))]
mod tests {
    use super::*;

    #[test]
    fn mimalloc_v3_options_apply() {
        assert_eq!(libmimalloc_sys::_mi_option_last, 47);
        init();
        if std::env::var_os("MIMALLOC_PURGE_DELAY").is_none() {
            assert_eq!(
                unsafe { libmimalloc_sys::mi_option_get(MI_OPTION_PURGE_DELAY) },
                0
            );
        }
        if std::env::var_os("MIMALLOC_ARENA_EAGER_COMMIT").is_none() {
            assert_eq!(
                unsafe { libmimalloc_sys::mi_option_get(MI_OPTION_ARENA_EAGER_COMMIT) },
                0
            );
        }
    }
}
