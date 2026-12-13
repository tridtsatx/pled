//! Allocated size of a file on Windows, and the reparse-point attribute.
//!
//! `std::fs::Metadata` gives the end of file, not the space a file takes:
//! sparse, compressed and cluster-rounded files differ. `FILE_STANDARD_INFO`
//! has the allocation size, which is what `du` reports, so the disk panel
//! matches Explorer and `du` on the same install.

/// `FILE_ATTRIBUTE_REPARSE_POINT`: set for symlinks, junctions and cloud
/// placeholders alike (OneDrive files are reparse points with no link inside).
#[cfg(windows)]
pub(crate) const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;

#[cfg(windows)]
pub(crate) use windows::*;

#[cfg(windows)]
mod windows {
    use std::path::Path;

    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES,
        FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, FILE_STANDARD_INFO, FileStandardInfo,
        GetFileInformationByHandleEx, OPEN_EXISTING,
    };

    /// The allocation size of `path`, or `None` when the file cannot be opened
    /// (locked, gone, a permission) and the caller falls back to its length.
    pub(crate) fn allocation_size(path: &Path) -> Option<u64> {
        use std::os::windows::ffi::OsStrExt;
        let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
        // Read attributes only: no data is opened, so a running exe or a locked
        // log still answers. Backup semantics opens directories too; a link is opened
        // itself, not what it points at, so it counts as itself like on Unix.
        // SAFETY: `wide` is NUL-terminated and outlives the call.
        let handle = unsafe {
            windows_sys::Win32::Storage::FileSystem::CreateFileW(
                wide.as_ptr(),
                FILE_READ_ATTRIBUTES,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                std::ptr::null(),
                OPEN_EXISTING,
                FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT,
                std::ptr::null_mut(),
            )
        };
        if handle == INVALID_HANDLE_VALUE {
            return None;
        }
        let mut info = FILE_STANDARD_INFO::default();
        // SAFETY: `handle` is valid and `info` is exactly what FileStandardInfo writes.
        let ok = unsafe {
            GetFileInformationByHandleEx(
                handle,
                FileStandardInfo,
                std::ptr::from_mut(&mut info).cast(),
                size_of::<FILE_STANDARD_INFO>() as u32,
            )
        };
        // SAFETY: the handle came from CreateFileW and is closed exactly once.
        unsafe { CloseHandle(handle) };
        (ok != 0).then(|| u64::try_from(info.AllocationSize).unwrap_or(0))
    }
}
