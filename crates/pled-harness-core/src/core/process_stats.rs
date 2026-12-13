//! Resident memory and thread count of this process for `DebugStats`. Linux reads `/proc`;
//! macOS asks the kernel through `proc_pidinfo(PROC_PIDTASKINFO)`; Windows asks
//! `GetProcessMemoryInfo` and a thread snapshot. Elsewhere both are 0.

/// Resident set size in kB from a `/proc/self/status` text (`VmRSS:  1234 kB`).
#[cfg(any(target_os = "linux", test))]
pub(crate) fn parse_vm_rss_kb(status: &str) -> u64 {
    status
        .lines()
        .find_map(|l| l.strip_prefix("VmRSS:"))
        .and_then(|rest| rest.split_whitespace().next())
        .and_then(|n| n.parse().ok())
        .unwrap_or(0)
}

#[cfg(target_os = "linux")]
pub(crate) fn rss_kb() -> u64 {
    std::fs::read_to_string("/proc/self/status")
        .map(|s| parse_vm_rss_kb(&s))
        .unwrap_or(0)
}

/// OS threads of this process (tokio workers plus blocking pool).
#[cfg(target_os = "linux")]
pub(crate) fn thread_count() -> usize {
    std::fs::read_dir("/proc/self/task")
        .map(|d| d.count())
        .unwrap_or(0)
}

#[cfg(target_os = "macos")]
fn task_info() -> Option<libc::proc_taskinfo> {
    // SAFETY: `proc_taskinfo` is plain-old-data; `proc_pidinfo` writes at most `size`
    // bytes into it and returns the number of bytes written (or <= 0 on failure).
    unsafe {
        let mut info: libc::proc_taskinfo = std::mem::zeroed();
        let size = std::mem::size_of::<libc::proc_taskinfo>() as libc::c_int;
        let written = libc::proc_pidinfo(
            libc::getpid(),
            libc::PROC_PIDTASKINFO,
            0,
            (&raw mut info).cast::<libc::c_void>(),
            size,
        );
        (written == size).then_some(info)
    }
}

#[cfg(target_os = "macos")]
pub(crate) fn rss_kb() -> u64 {
    task_info().map_or(0, |i| i.pti_resident_size / 1024)
}

#[cfg(target_os = "macos")]
pub(crate) fn thread_count() -> usize {
    task_info().map_or(0, |i| usize::try_from(i.pti_threadnum).unwrap_or(0))
}

/// Working set of this process in kB (`GetProcessMemoryInfo`).
#[cfg(windows)]
pub(crate) fn rss_kb() -> u64 {
    use windows_sys::Win32::System::ProcessStatus::{
        GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS,
    };
    use windows_sys::Win32::System::Threading::GetCurrentProcess;

    let mut counters = PROCESS_MEMORY_COUNTERS {
        cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32,
        ..Default::default()
    };
    // SAFETY: the pseudo-handle is valid, `counters` is the struct `cb` declares, and a
    // failed call writes nothing usable (the return is checked).
    let ok = unsafe { GetProcessMemoryInfo(GetCurrentProcess(), &mut counters, counters.cb) };
    if ok == 0 {
        return 0;
    }
    u64::try_from(counters.WorkingSetSize)
        .unwrap_or(u64::MAX)
        .div_ceil(1024)
}

/// Threads of this process, counted from a Toolhelp thread snapshot.
#[cfg(windows)]
pub(crate) fn thread_count() -> usize {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
    };
    use windows_sys::Win32::System::Threading::GetCurrentProcessId;

    let pid = unsafe { GetCurrentProcessId() };
    // SAFETY: a snapshot handle is checked against INVALID_HANDLE_VALUE and always closed;
    // each entry struct is sized as the API expects before it is filled.
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0);
        if snapshot == windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE {
            return 0;
        }
        let mut entry = THREADENTRY32 {
            dwSize: std::mem::size_of::<THREADENTRY32>() as u32,
            ..Default::default()
        };
        let mut count = 0usize;
        let mut more = Thread32First(snapshot, &mut entry) != 0;
        while more {
            if entry.th32OwnerProcessID == pid {
                count += 1;
            }
            more = Thread32Next(snapshot, &mut entry) != 0;
        }
        CloseHandle(snapshot);
        count
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
pub(crate) fn rss_kb() -> u64 {
    0
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
pub(crate) fn thread_count() -> usize {
    0
}
