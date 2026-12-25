//! Windows sampler: machine memory from `GlobalMemoryStatusEx`, a tree's memory
//! as the working sets of its Job Object's processes (`GetProcessMemoryInfo`),
//! disk space from `GetDiskFreeSpaceExW` (`sampler.rs`). Working set is
//! Windows' resident set, so the numbers mean what Linux's RSS sums do.

use std::os::windows::io::AsRawHandle;
use std::path::Path;

use windows_sys::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows_sys::Win32::System::Threading::{PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_VM_READ};

use super::sampler::{HostSample, ResourceSampler, TreeRoot, TreeSample, disk_space};

const ACCESS: u32 = PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_VM_READ;

/// `(total, available)` physical memory in bytes.
pub fn host_memory() -> Option<(u64, u64)> {
    let mut status = MEMORYSTATUSEX {
        dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    // SAFETY: `status` carries its own size, the call's only contract.
    if unsafe { GlobalMemoryStatusEx(&mut status) } == 0 {
        return None;
    }
    Some((
        status.ullTotalPhys,
        status.ullAvailPhys.min(status.ullTotalPhys),
    ))
}

/// Working set of a process opened with [`ACCESS`].
fn working_set(process: &impl AsRawHandle) -> Option<u64> {
    let mut counters = PROCESS_MEMORY_COUNTERS {
        cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32,
        ..Default::default()
    };
    // SAFETY: a valid process handle and the struct whose size `cb` gives.
    let ok = unsafe { GetProcessMemoryInfo(process.as_raw_handle(), &mut counters, counters.cb) };
    (ok != 0).then_some(counters.WorkingSetSize as u64)
}

pub struct WindowsSampler;

impl ResourceSampler for WindowsSampler {
    fn supported(&self) -> bool {
        true
    }

    fn host(&self, spool_dir: &Path) -> Option<HostSample> {
        let (total, available) = host_memory()?;
        let disk = disk_space(spool_dir);
        Some(HostSample {
            total,
            available,
            // Windows reports commit and page file use, not swapped-out bytes.
            swap_used: 0,
            disk_free: disk.map(|d| d.free),
            disk_total: disk.map(|d| d.total),
        })
    }

    fn trees(&self, roots: &[TreeRoot]) -> Vec<TreeSample> {
        roots
            .iter()
            .filter_map(|root| {
                let sizes: Vec<u64> = crate::job::task_job(root.pgid)?
                    .members(ACCESS)
                    .iter()
                    .filter_map(|(_, process)| working_set(process))
                    .collect();
                (!sizes.is_empty()).then(|| TreeSample {
                    id: root.id.clone(),
                    rss: sizes.iter().fold(0, |sum, size| sum.saturating_add(*size)),
                    started: root.started,
                    protected: root.protected,
                })
            })
            .collect()
    }
}

#[cfg(test)]
#[path = "windows_tests.rs"]
mod windows_tests;
