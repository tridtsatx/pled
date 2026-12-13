//! Adapted from OpenAI Codex windows-sandbox-rs/{process,proc_thread_attr,winutil}.rs
//! (Apache-2.0). Inherit only the three pipes and a read-only window station handle.

use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::io::{self, PipeReader, PipeWriter};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::os::windows::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus};
use std::ptr::{null, null_mut};

use pled_harness_sys::launcher;
use windows_sys::Win32::Foundation::{
    HANDLE_FLAG_INHERIT, SetHandleInformation, WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;
use windows_sys::Win32::System::Threading::{
    BELOW_NORMAL_PRIORITY_CLASS, CREATE_NEW_PROCESS_GROUP, CREATE_NO_WINDOW,
    CREATE_UNICODE_ENVIRONMENT, CreateProcessAsUserW, DeleteProcThreadAttributeList,
    EXTENDED_STARTUPINFO_PRESENT, GetExitCodeProcess, InitializeProcThreadAttributeList,
    LPPROC_THREAD_ATTRIBUTE_LIST, PROC_THREAD_ATTRIBUTE_HANDLE_LIST,
    PROC_THREAD_ATTRIBUTE_JOB_LIST, PROCESS_INFORMATION, STARTF_USESTDHANDLES, STARTUPINFOEXW,
    TerminateProcess, UpdateProcThreadAttribute, WaitForSingleObject,
};

use super::{Lease, RestrictedCommand};

pub struct Child {
    pub process: Process,
    pub stdin: Option<PipeWriter>,
    pub stdout: PipeReader,
    pub stderr: PipeReader,
    pub lease: Lease,
}

pub struct Process {
    handle: OwnedHandle,
    pub id: u32,
}

impl Process {
    /// A finite timeout is used by the self-test. Real tasks are timed out
    /// by the supervisor via the job, not by a second clock here.
    pub fn wait(&self, timeout_ms: u32) -> io::Result<ExitStatus> {
        let handle = self.handle.as_raw_handle();
        let mut code = 0;
        // SAFETY: the owned process handle stays open throughout the wait.
        unsafe {
            match WaitForSingleObject(handle, timeout_ms) {
                WAIT_OBJECT_0 if GetExitCodeProcess(handle, &mut code) != 0 => {
                    Ok(ExitStatus::from_raw(code))
                }
                WAIT_TIMEOUT => {
                    TerminateProcess(handle, 1);
                    Err(io::ErrorKind::TimedOut.into())
                }
                _ => Err(io::Error::last_os_error()),
            }
        }
    }
}

impl RestrictedCommand {
    pub fn spawn(mut self, job: &OwnedHandle, below_normal: bool) -> io::Result<Child> {
        let command = &self.command;
        let (path, env) = environment(command)?;
        let (program, mut line) = command_line(command, &path)?;
        let program = wide(program.as_os_str())?;
        let cwd = command
            .get_current_dir()
            .map(|dir| wide(command_path(dir)))
            .transpose()?;
        let (input, stdin) = io::pipe()?;
        let (stdout, output) = io::pipe()?;
        let (stderr, error) = io::pipe()?;
        let station = super::token::Station::open()?;
        let handles = [
            input.as_raw_handle(),
            output.as_raw_handle(),
            error.as_raw_handle(),
            station.0,
        ];
        let jobs = [job.as_raw_handle()];
        let mut attrs = Attributes::new()?;
        let mut si = STARTUPINFOEXW::default();
        si.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
        si.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
        si.StartupInfo.hStdInput = handles[0];
        si.StartupInfo.hStdOutput = handles[1];
        si.StartupInfo.hStdError = handles[2];
        si.StartupInfo.lpDesktop = self.lease.token.desktop.as_mut_ptr();
        si.lpAttributeList = attrs.ptr();
        let mut info = PROCESS_INFORMATION::default();
        let mut flags = CREATE_UNICODE_ENVIRONMENT
            | EXTENDED_STARTUPINFO_PRESENT
            | CREATE_NEW_PROCESS_GROUP
            | CREATE_NO_WINDOW;
        if below_normal {
            flags |= BELOW_NORMAL_PRIORITY_CLASS;
        }
        // SAFETY: all attribute values, pipe endpoints, token, startup desktop,
        // environment and NUL-terminated strings stay live through creation.
        // No child instruction can run before the job and token take effect.
        unsafe {
            for handle in handles {
                if SetHandleInformation(handle, HANDLE_FLAG_INHERIT, HANDLE_FLAG_INHERIT) == 0 {
                    return Err(io::Error::last_os_error());
                }
            }
            for (key, value) in [
                (PROC_THREAD_ATTRIBUTE_HANDLE_LIST, handles.as_slice()),
                (PROC_THREAD_ATTRIBUTE_JOB_LIST, jobs.as_slice()),
            ] {
                if UpdateProcThreadAttribute(
                    attrs.ptr(),
                    0,
                    key as usize,
                    value.as_ptr().cast(),
                    size_of_val(value),
                    null_mut(),
                    null(),
                ) == 0
                {
                    return Err(io::Error::last_os_error());
                }
            }
            if CreateProcessAsUserW(
                self.lease.token.handle.as_raw_handle(),
                program.as_ptr(),
                line.as_mut_ptr(),
                null(),
                null(),
                1,
                flags,
                env.as_ptr().cast(),
                cwd.as_ref().map_or(null(), |dir| dir.as_ptr()),
                &si.StartupInfo,
                &mut info,
            ) == 0
            {
                return Err(io::Error::last_os_error());
            }
            drop(OwnedHandle::from_raw_handle(info.hThread));
            Ok(Child {
                process: Process {
                    handle: OwnedHandle::from_raw_handle(info.hProcess),
                    id: info.dwProcessId,
                },
                stdin: Some(stdin),
                stdout,
                stderr,
                lease: self.lease,
            })
        }
    }
}

struct Attributes(Vec<usize>);

impl Attributes {
    fn new() -> io::Result<Self> {
        let mut bytes = 0;
        // SAFETY: query required size first, then initialize aligned storage.
        unsafe {
            InitializeProcThreadAttributeList(null_mut(), 2, 0, &mut bytes);
            if bytes == 0 {
                return Err(io::Error::last_os_error());
            }
            let mut list = vec![0usize; bytes.div_ceil(size_of::<usize>())];
            if InitializeProcThreadAttributeList(list.as_mut_ptr().cast(), 2, 0, &mut bytes) == 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(Self(list))
        }
    }

    fn ptr(&mut self) -> LPPROC_THREAD_ATTRIBUTE_LIST {
        self.0.as_mut_ptr().cast()
    }
}

impl Drop for Attributes {
    fn drop(&mut self) {
        // SAFETY: the list is initialized and still owns its backing buffer.
        unsafe { DeleteProcThreadAttributeList(self.ptr()) };
    }
}

pub(super) fn system_cmd() -> io::Result<PathBuf> {
    let mut path = [0u16; 261];
    // SAFETY: GetSystemDirectoryW takes the capacity in UTF-16 code units.
    let n = unsafe { GetSystemDirectoryW(path.as_mut_ptr(), path.len() as u32) } as usize;
    if n == 0 || n >= path.len() {
        return Err(io::Error::last_os_error());
    }
    Ok(PathBuf::from(OsString::from_wide(&path[..n])).join("cmd.exe"))
}

fn validate(value: &OsStr) -> io::Result<()> {
    if value.as_encoded_bytes().contains(&0) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "interior NUL"));
    }
    Ok(())
}

fn wide(value: &OsStr) -> io::Result<Vec<u16>> {
    validate(value)?;
    Ok(value.encode_wide().chain([0]).collect())
}

pub(super) fn command_path(dir: &Path) -> &OsStr {
    // cmd.exe treats a verbatim drive path as UNC; "$TMPDIR/file" also
    // needs ordinary Win32 slash handling, disabled by a verbatim prefix.
    // Keep the original canonical spelling for ACLs and true UNC paths.
    if let Some(std::path::Component::Prefix(prefix)) = dir.components().next()
        && matches!(prefix.kind(), std::path::Prefix::VerbatimDisk(_))
        && let Some(local) = dir.to_str().and_then(|s| s.strip_prefix(r"\\?\"))
    {
        return OsStr::new(local);
    }
    dir.as_os_str()
}

fn environment(command: &Command) -> io::Result<(PathBuf, Vec<u16>)> {
    // Windows keys are case-insensitive. Override the host's HTTP_PROXY even
    // if it used another spelling; preserve the original UTF-16 values.
    let key = |k: &OsStr| k.to_string_lossy().to_uppercase();
    let mut vars: BTreeMap<_, _> = std::env::vars_os()
        .map(|(k, v)| (key(&k), (k, v)))
        .collect();
    for (name, value) in command.get_envs() {
        validate(name)?;
        if name.is_empty() || name.as_encoded_bytes().contains(&b'=') {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid environment name",
            ));
        }
        if let Some(value) = value {
            validate(value)?;
            vars.insert(key(name), (name.to_owned(), value.to_owned()));
        } else {
            vars.remove(&key(name));
        }
    }
    // A non-null lpApplicationName does not search PATH or add an extension.
    let name = Path::new(command.get_program());
    validate(name.as_os_str())?;
    let program = if name.is_absolute() && name.extension().is_some() {
        name.to_owned()
    } else {
        let value = |key| vars.get(key).map(|(_, v)| v.as_os_str());
        launcher::resolve(name, value("PATH"), value("PATHEXT"))
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, name.display().to_string()))?
    };
    let mut block = Vec::new();
    for (k, v) in vars.values() {
        block.extend(k.encode_wide());
        block.push(b'=' as u16);
        block.extend(v.encode_wide());
        block.push(0);
    }
    block.push(0);
    Ok((program, block))
}

fn command_line(command: &Command, path: &Path) -> io::Result<(PathBuf, Vec<u16>)> {
    let batch = launcher::is_batch_file(path);
    let program = if batch {
        system_cmd()?
    } else {
        path.to_owned()
    };
    let mut line = Vec::new();
    if batch {
        line.extend("cmd.exe /d /v:off /s /c \"".encode_utf16());
    }
    for arg in std::iter::once(path.as_os_str()).chain(command.get_args()) {
        validate(arg)?;
        if batch
            && arg
                .as_encoded_bytes()
                .iter()
                .any(|c| matches!(c, b'\r' | b'\n' | b'%' | b'"'))
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "unsafe batch file argument",
            ));
        }
        // CRT quoting: double runs of backslashes only before a quote or the
        // closing delimiter. In particular preserve the worker's entire -c arg.
        let quote = arg.is_empty()
            || arg
                .as_encoded_bytes()
                .iter()
                .any(|c| matches!(c, b' ' | b'\t'))
            || batch;
        if quote {
            line.push(34);
        }
        let mut slashes = 0;
        for unit in arg.encode_wide() {
            if unit == 34 {
                line.extend(std::iter::repeat_n(92, slashes + 1));
            }
            slashes = if unit == 92 { slashes + 1 } else { 0 };
            line.push(unit);
        }
        if quote {
            line.extend(std::iter::repeat_n(92, slashes));
            line.push(34);
        }
        line.push(32);
    }
    line.pop();
    if batch {
        line.push(34);
    }
    line.push(0);
    Ok((program, line))
}
