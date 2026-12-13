//! Starting the daemon on Windows so it outlives the terminal that started it.
//!
//! - No console (`DETACHED_PROCESS`): closing the window or Ctrl-C there does not reach
//!   it, and the exec tasks' Ctrl-Break needs a daemon free to attach to their consoles.
//!   (`CREATE_NO_WINDOW` would be ignored next to it.)
//! - A process group of its own, and out of the terminal's job, which may kill its members
//!   when the terminal closes (Windows Terminal, IDEs, OpenSSH). A job that forbids
//!   breakaway denies the spawn; then the daemon starts inside it, with a warning.
//! - It inherits exactly its three stdio handles (`PROC_THREAD_ATTRIBUTE_HANDLE_LIST`).
//!   std's `Command` hands a child every inheritable handle of ours, and a client started
//!   from a pipe (an ssh session, an IDE task, `$(pled ...)`) holds that pipe's handles,
//!   often more than its stdio (cmd.exe hands down its own copies). A daemon holding them
//!   keeps the pipe open, and whoever reads it waits until the daemon exits.

use std::ffi::OsStr;
use std::fs::File;
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::AsRawHandle;
use std::path::Path;

use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_ACCESS_DENIED, HANDLE, HANDLE_FLAG_INHERIT, SetHandleInformation,
};
use windows_sys::Win32::System::Threading::{
    CREATE_BREAKAWAY_FROM_JOB, CREATE_NEW_PROCESS_GROUP, CREATE_UNICODE_ENVIRONMENT,
    CreateProcessW, DETACHED_PROCESS, DeleteProcThreadAttributeList, EXTENDED_STARTUPINFO_PRESENT,
    InitializeProcThreadAttributeList, LPPROC_THREAD_ATTRIBUTE_LIST,
    PROC_THREAD_ATTRIBUTE_HANDLE_LIST, PROCESS_INFORMATION, STARTF_USESTDHANDLES, STARTUPINFOEXW,
    UpdateProcThreadAttribute,
};

/// Start `exe args...` detached with stdin from `NUL` and stdout/stderr to the given files,
/// `env` added to (or replacing in) our environment. Returns the pid.
pub(crate) fn spawn(
    exe: &Path,
    args: &[&OsStr],
    env: Option<(&str, &OsStr)>,
    stdout: &File,
    stderr: &File,
) -> io::Result<u32> {
    let stdin = File::open("NUL")?;
    let handles: [HANDLE; 3] = [
        stdin.as_raw_handle(),
        stdout.as_raw_handle(),
        stderr.as_raw_handle(),
    ];
    for handle in handles {
        // SAFETY: a handle of a file this function holds open; only its flag changes.
        // The list below limits the inheritance to the daemon.
        if unsafe { SetHandleInformation(handle, HANDLE_FLAG_INHERIT, HANDLE_FLAG_INHERIT) } == 0 {
            return Err(io::Error::last_os_error());
        }
    }

    let mut command_line = Vec::new();
    quote_arg(&wide(exe.as_os_str()), &mut command_line);
    for arg in args {
        command_line.push(u16::from(b' '));
        quote_arg(&wide(arg), &mut command_line);
    }
    command_line.push(0);
    let application: Vec<u16> = wide(exe.as_os_str()).into_iter().chain([0]).collect();
    let environment = env.map(|(key, value)| environment_block(key, value));

    // Windows rejects a list that names a handle twice (stdout and stderr may be one file).
    let mut inherited = handles.to_vec();
    inherited.dedup();
    let mut attributes = AttributeList::with_handles(inherited)?;
    let flags = DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP | EXTENDED_STARTUPINFO_PRESENT;
    let flags = if environment.is_some() {
        flags | CREATE_UNICODE_ENVIRONMENT
    } else {
        flags
    };
    let mut create = |flags| {
        // SAFETY: zeroed POD structs filled below; every pointer (application name,
        // command line, environment block, attribute list and the handles it names)
        // outlives the call, and the command line is a mutable NUL-terminated copy.
        unsafe {
            let mut startup: STARTUPINFOEXW = std::mem::zeroed();
            startup.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
            startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
            startup.StartupInfo.hStdInput = handles[0];
            startup.StartupInfo.hStdOutput = handles[1];
            startup.StartupInfo.hStdError = handles[2];
            startup.lpAttributeList = attributes.ptr();
            let mut info: PROCESS_INFORMATION = std::mem::zeroed();
            let mut line = command_line.clone();
            let ok = CreateProcessW(
                application.as_ptr(),
                line.as_mut_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                1,
                flags,
                environment
                    .as_ref()
                    .map_or(std::ptr::null(), |block| block.as_ptr().cast()),
                std::ptr::null(),
                &startup.StartupInfo,
                &mut info,
            );
            if ok == 0 {
                return Err(io::Error::last_os_error());
            }
            CloseHandle(info.hThread);
            CloseHandle(info.hProcess);
            Ok(info.dwProcessId)
        }
    };
    match create(flags | CREATE_BREAKAWAY_FROM_JOB) {
        Err(error) if error.raw_os_error() == Some(ERROR_ACCESS_DENIED as i32) => {
            log::warn!(
                "the terminal's job does not allow breakaway; the daemon starts inside it \
                 and may exit when the terminal closes"
            );
            create(flags)
        }
        other => other,
    }
}

fn wide(text: &OsStr) -> Vec<u16> {
    text.encode_wide().collect()
}

/// Appends `arg` as one argument the way `CommandLineToArgvW` and the C runtime split a
/// command line: quoted when it has blanks or quotes, a quote escaped with a backslash,
/// and backslashes doubled only where they precede a quote.
pub(crate) fn quote_arg(arg: &[u16], out: &mut Vec<u16>) {
    let [space, tab, quote, backslash] = (*b" \t\"\\").map(u16::from);
    if !arg.is_empty() && !arg.iter().any(|&c| c == space || c == tab || c == quote) {
        out.extend_from_slice(arg);
        return;
    }
    out.push(quote);
    let mut backslashes = 0;
    for &c in arg {
        if c == backslash {
            backslashes += 1;
        } else {
            if c == quote {
                out.extend(std::iter::repeat_n(backslash, backslashes + 1));
            }
            backslashes = 0;
        }
        out.push(c);
    }
    out.extend(std::iter::repeat_n(backslash, backslashes));
    out.push(quote);
}

/// Our environment with `key` set to `value`, as a `CREATE_UNICODE_ENVIRONMENT` block:
/// `name=value\0` entries sorted by name (case-insensitively, as Windows expects) and a
/// final `\0`.
fn environment_block(key: &str, value: &OsStr) -> Vec<u16> {
    let mut vars: Vec<(Vec<u16>, Vec<u16>)> = std::env::vars_os()
        .filter(|(name, _)| !name.eq_ignore_ascii_case(key))
        .map(|(name, value)| (wide(&name), wide(&value)))
        .collect();
    vars.push((wide(OsStr::new(key)), wide(value)));
    vars.sort_by_cached_key(|(name, _)| String::from_utf16_lossy(name).to_uppercase());
    let mut block = Vec::new();
    for (name, value) in vars {
        block.extend(name);
        block.push(u16::from(b'='));
        block.extend(value);
        block.push(0);
    }
    block.push(0);
    block
}

/// A one-entry `PROC_THREAD_ATTRIBUTE_LIST` naming the handles the child inherits. It
/// holds the handle values, not the handles: the caller keeps those open while it is used.
struct AttributeList {
    /// `usize` units, so the buffer is pointer-aligned.
    buffer: Vec<usize>,
    /// The handle array the attribute points at; it must stay put until `CreateProcessW`.
    handles: Vec<HANDLE>,
}

impl AttributeList {
    fn with_handles(handles: Vec<HANDLE>) -> io::Result<Self> {
        let mut size = 0;
        // SAFETY: the documented size query: a null list fails and writes the size needed.
        unsafe { InitializeProcThreadAttributeList(std::ptr::null_mut(), 1, 0, &mut size) };
        let mut list = Self {
            buffer: vec![0; size.div_ceil(size_of::<usize>())],
            handles,
        };
        // SAFETY: a buffer of the size Windows asked for; the handle array is owned by
        // `list` and never resized, so the pointer stored in the attribute stays valid
        // while `list` lives.
        unsafe {
            if InitializeProcThreadAttributeList(list.ptr(), 1, 0, &mut size) == 0 {
                let error = io::Error::last_os_error();
                // Never initialized; `Drop` must not delete it.
                list.buffer.clear();
                return Err(error);
            }
            if UpdateProcThreadAttribute(
                list.ptr(),
                0,
                PROC_THREAD_ATTRIBUTE_HANDLE_LIST as usize,
                list.handles.as_ptr().cast(),
                size_of_val(list.handles.as_slice()),
                std::ptr::null_mut(),
                std::ptr::null(),
            ) == 0
            {
                let error = io::Error::last_os_error();
                DeleteProcThreadAttributeList(list.ptr());
                // Deleted already; `Drop` must not delete it again.
                list.buffer.clear();
                return Err(error);
            }
        }
        Ok(list)
    }

    fn ptr(&mut self) -> LPPROC_THREAD_ATTRIBUTE_LIST {
        self.buffer.as_mut_ptr().cast()
    }
}

impl Drop for AttributeList {
    fn drop(&mut self) {
        if !self.buffer.is_empty() {
            // SAFETY: a list initialized in `with_handles` and not deleted yet.
            unsafe { DeleteProcThreadAttributeList(self.ptr()) };
        }
    }
}

#[cfg(test)]
#[path = "daemon_spawn_windows_tests.rs"]
mod daemon_spawn_windows_tests;
