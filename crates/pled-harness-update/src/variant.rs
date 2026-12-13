//! Which release variant this build is and updates to.
//!
//! A Linux or macOS binary is built once per variant and knows its own from the
//! build (`PLED_BUILD_VARIANT`). A Windows binary is the same executable for every
//! machine of its CPU class, so the CPU decides: `windows-v3` with AVX2, else the
//! baseline `windows-v2` (the same check the Linux installer makes from
//! `/proc/cpuinfo` before it picks a build).

/// The variant a build updates as.
///
/// Every OS but Windows keeps the build's variant. A Windows `dev` build stays
/// `dev`, like a source build on Linux: it is never replaced by a download.
pub fn variant_for(build: &str, is_windows: bool, avx2: bool) -> &str {
    if !is_windows || build == "dev" {
        return build;
    }
    windows_variant_for(avx2)
}

/// The Windows build for a CPU: `windows-v3` with AVX2, else the baseline `windows-v2`.
pub fn windows_variant_for(avx2: bool) -> &'static str {
    if avx2 { "windows-v3" } else { "windows-v2" }
}

/// [`windows_variant_for`] this CPU: the build the Windows installer puts on it, whatever
/// the installer's own build is.
pub fn windows_variant() -> &'static str {
    windows_variant_for(avx2())
}

/// [`variant_for`] for the running build.
pub fn own_variant(build: &'static str) -> &'static str {
    variant_for(build, cfg!(windows), avx2())
}

#[cfg(target_arch = "x86_64")]
fn avx2() -> bool {
    std::is_x86_feature_detected!("avx2")
}

#[cfg(not(target_arch = "x86_64"))]
fn avx2() -> bool {
    false
}
