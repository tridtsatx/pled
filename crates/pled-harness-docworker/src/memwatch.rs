//! Resident memory of the worker, read by the parent while it waits.
//!
//! `RLIMIT_AS` is the cap on Linux, but macOS does not enforce it for `mmap`, so the parent
//! also polls the child's resident set and kills it above `WorkerLimits::rss_bytes`.
//! Windows is covered by the Job Object's memory limit, so it reports nothing here.

/// Resident set size of process `pid` in bytes; `None` where the platform offers no reading
/// or the process is gone.
pub(crate) fn rss_bytes(pid: u32) -> Option<u64> {
    imp::rss_bytes(pid)
}

/// Resident pages (second field) of a `/proc/<pid>/statm` text.
#[cfg(any(target_os = "linux", test))]
pub(crate) fn parse_statm_resident_pages(statm: &str) -> Option<u64> {
    statm.split_whitespace().nth(1)?.parse().ok()
}

#[cfg(target_os = "linux")]
mod imp {
    pub(super) fn rss_bytes(pid: u32) -> Option<u64> {
        let statm = std::fs::read_to_string(format!("/proc/{pid}/statm")).ok()?;
        let pages = super::parse_statm_resident_pages(&statm)?;
        // SAFETY: `sysconf` only reads a system constant.
        let page = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
        Some(pages.saturating_mul(u64::try_from(page).ok()?))
    }
}

#[cfg(target_os = "macos")]
mod imp {
    pub(super) fn rss_bytes(pid: u32) -> Option<u64> {
        let pid = libc::c_int::try_from(pid).ok()?;
        // SAFETY: `proc_taskinfo` is plain-old-data; `proc_pidinfo` writes at most `size`
        // bytes into it and returns the number of bytes written (<= 0 on failure).
        unsafe {
            let mut info: libc::proc_taskinfo = std::mem::zeroed();
            let size = std::mem::size_of::<libc::proc_taskinfo>() as libc::c_int;
            let written = libc::proc_pidinfo(
                pid,
                libc::PROC_PIDTASKINFO,
                0,
                (&raw mut info).cast::<libc::c_void>(),
                size,
            );
            (written == size).then_some(info.pti_resident_size)
        }
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
mod imp {
    pub(super) fn rss_bytes(_pid: u32) -> Option<u64> {
        None
    }
}

#[cfg(test)]
#[path = "memwatch_tests.rs"]
mod memwatch_tests;
